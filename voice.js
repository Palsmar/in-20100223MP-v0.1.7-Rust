function registerVoice(env, socketFor, audioContext, soundEnabled) {
    const voices = new Map();
    const encoder = new TextEncoder();
    const memory = (ptr, len) => new Uint8Array(wasm_memory.buffer, ptr, len);
    let devices = [];
    let devicesChanged = false;
    let worklet;
    let mic;
    let failure;

    function stopVoice(id) {
        const voice = voices.get(id);
        if (!voice) return;
        voices.delete(id);
        for (const source of voice.sources) {
            source.onended = null;
            source.stop();
        }
        voice.panner?.disconnect();
    }

    // Each speaker has an independent playback clock. Network packets arrive
    // in render-sized batches; allow one slow frame plus jitter, not an
    // unbounded backlog after a stall. Loopback doesn't wait for rendering.
    function play(id, pcm, x, y, z, volume, frameTime = 0) {
        const context = audioContext();
        if (!soundEnabled() || context?.state !== 'running') return;
        let voice = voices.get(id);
        if (!voice) {
            if (voices.size >= 32) return;
            voice = {sources: new Set(), next: 0};
            if (id !== null) {
                const panner = voice.panner = context.createPanner();
                panner.distanceModel = 'linear';
                panner.refDistance = 0;
                panner.maxDistance = 32;
                panner.connect(context.destination);
            }
            voices.set(id, voice);
        }
        const now = context.currentTime;
        const maxAhead = Math.min(1.25, Math.max(0.192, frameTime + 0.12));
        if (voice.next > now + maxAhead) return;
        if (voice.panner) {
            voice.panner.positionX.value = x;
            voice.panner.positionY.value = y;
            voice.panner.positionZ.value = z;
        }
        const buffer = context.createBuffer(1, 512, 16000);
        const samples = buffer.getChannelData(0);
        for (let i = 0; i < samples.length; i++) {
            samples[i] = pcm.getInt16(i * 2, true) * volume / 32768;
        }
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.connect(voice.panner || context.destination);
        voice.sources.add(source);
        source.onended = () => {
            voice.sources.delete(source);
            if (!voice.sources.size) stopVoice(id);
        };
        if (voice.next <= now) voice.next = now + 0.048;
        source.start(voice.next);
        voice.next += buffer.duration;
    }

    env.indev_voice_play = (id, ptr, x, y, z, volume, frameTime) => {
        play(id, new DataView(wasm_memory.buffer, ptr, 1024), x, y, z, volume, frameTime);
    };

    function stop(reason) {
        failure = reason;
        if (!mic) return;
        const old = mic;
        mic = null;
        old.socket?.removeEventListener('close', old.closed);
        old.input?.disconnect();
        old.gain?.disconnect();
        if (old.node) {
            old.node.port.onmessage = null;
            old.node.port.postMessage('stop');
            old.node.disconnect();
        }
        old.stream?.getTracks().forEach(track => track.stop());
        stopVoice(null);
    }

    // Device labels are normally hidden until the first permission grant.
    async function listInputs(session) {
        try {
            const list = await navigator.mediaDevices.enumerateDevices();
            if (mic !== session) return;
            const inputs = list.filter(d => d.kind === 'audioinput' && d.deviceId && d.deviceId !== 'default');
            if (session.device && inputs[session.device - 1]?.deviceId !== session.deviceId) {
                stop('Inputs changed. Select a microphone again.');
            }
            devices = inputs;
            devicesChanged = true;
        } catch (error) {
            console.warn('Cannot list microphones', error);
        }
    }
    env.indev_mic_devices = () => {
        if (!devicesChanged) return -1;
        devicesChanged = false;
        return devices.length;
    };
    env.indev_mic_label = (index, ptr, len) => {
        const label = devices[index].label || `Microphone ${index + 1}`;
        return encoder.encodeInto(label, memory(ptr, len)).written;
    };

    async function start(session, packet) {
        const context = audioContext();
        if (!isSecureContext) return stop('Microphone requires HTTPS or localhost.');
        if (!navigator.mediaDevices?.getUserMedia || !context?.audioWorklet) {
            return stop('Microphone unavailable in this browser.');
        }
        if (session.device && !session.deviceId) return stop('Microphone not found.');
        const audio = {channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: false};
        if (session.device) audio.deviceId = {exact: session.deviceId};
        try {
            const stream = await navigator.mediaDevices.getUserMedia({audio});
            // A permission prompt can outlive a toggle, server, or device change.
            if (mic !== session) {
                stream.getTracks().forEach(track => track.stop());
                return;
            }
            session.stream = stream;
            stream.getAudioTracks()[0].onended = () => {
                if (mic === session) stop('Microphone disconnected.');
            };
            listInputs(session);
            worklet ??= context.audioWorklet.addModule('voice-worklet.js').catch(error => {
                worklet = null;
                throw error;
            });
            await worklet;
            if (mic !== session) return;
            const node = session.node = new AudioWorkletNode(context, 'indev-voice', {
                channelCount: 1, channelCountMode: 'explicit', numberOfOutputs: 0,
            });
            node.onprocessorerror = () => {
                if (mic === session) stop('Microphone processing failed.');
            };
            const pcm = packet.subarray(packet.length - 1024);
            node.port.onmessage = ({data}) => {
                if (mic !== session || session.socket.readyState !== WebSocket.OPEN) return;
                if (session.loopback) play(null, data, 0, 0, 0, 1);
                // Don't let delayed voice block reliable gameplay packets.
                if (session.socket.bufferedAmount > 8192) return;
                pcm.set(new Uint8Array(data.buffer));
                session.socket.send(packet);
            };
            session.input = context.createMediaStreamSource(stream);
            session.gain = context.createGain();
            session.gain.gain.value = session.level;
            const filter = context.createBiquadFilter();
            filter.type = 'lowpass';
            filter.frequency.value = 7200;
            session.input.connect(filter).connect(session.gain).connect(node);
        } catch (error) {
            if (mic !== session) return;
            if (error.name === 'NotAllowedError') stop('Microphone blocked. Check site permissions.');
            else if (['NotFoundError', 'OverconstrainedError'].includes(error.name)) stop('Microphone not found.');
            else {
                console.warn('Microphone failed', error);
                stop('Cannot open microphone.');
            }
        }
    }

    env.indev_mic_start = (id, device, ptr, len) => {
        failure = null;
        const socket = socketFor(id);
        if (socket?.readyState !== WebSocket.OPEN) return stop('Not connected.');
        if (document.hidden) return stop('Switch to the game to use the mic.');
        const session = mic = {socket, device, deviceId: devices[device - 1]?.deviceId};
        session.closed = () => stop('Server disconnected.');
        socket.addEventListener('close', session.closed);
        start(session, memory(ptr, len).slice());
    };
    env.indev_mic_stop = () => stop();
    env.indev_mic_update = (level, loopback, ptr, capacity) => {
        if (failure) return encoder.encodeInto(failure, memory(ptr, capacity)).written;
        if (mic.loopback && !loopback) stopVoice(null);
        mic.loopback = loopback;
        if (mic.gain && mic.level !== level) mic.gain.gain.value = level;
        mic.level = level;
        return mic.node ? 0 : -1;
    };
    navigator.mediaDevices?.addEventListener('devicechange', () => {
        if (mic?.stream) listInputs(mic);
    });
    document.addEventListener('visibilitychange', () => {
        if (document.hidden && mic) stop('Microphone off: tab hidden.');
    });
    window.addEventListener('pagehide', () => stop('Microphone off.'));
    env.indev_voice_clear = () => {
        for (const id of voices.keys()) stopVoice(id);
    };
}
