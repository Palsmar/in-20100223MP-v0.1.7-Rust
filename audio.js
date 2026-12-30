function registerAudio(imports, socketFor) {
    const effects = new Map();
    const tracks = [];
    const playing = new Set();
    const decoder = new TextDecoder();
    let context;
    let sound = false;
    let music = false;
    let song = null;
    registerVoice(imports.env, socketFor, () => context, () => sound);

    function activate() {
        if (!context) {
            try {
                context = new AudioContext();
            } catch (error) {
                console.warn("Audio unavailable", error);
                return;
            }
        }
        if (context.state !== "running") {
            context.resume().catch(error => console.warn("Cannot resume audio", error));
        }
        if (music && !song) startMusic();
    }
    // Capture before the canvas consumes input. Further gestures can resume
    // playback after the browser interrupts audio (e.g. on mobile).
    for (const event of ["pointerdown", "pointerup", "touchend", "keydown"]) {
        window.addEventListener(event, activate, { capture: true, passive: true });
    }

    function key(ptr, len) {
        return decoder.decode(new Uint8Array(wasm_memory.buffer, ptr, len));
    }

    imports.env.indev_audio_register = (ptr, len, data, size) => {
        const sample = { data, size };
        if (!len) {
            tracks.push(sample);
            return;
        }
        const name = key(ptr, len);
        if (!effects.has(name)) effects.set(name, { variants: [], pending: null });
        effects.get(name).variants.push(sample);
    };

    function decode({ data, size }) {
        // Memory growth invalidates views and decodeAudioData detaches its
        // argument. Copy just this sample from the current WASM memory.
        return context.decodeAudioData(wasm_memory.buffer.slice(data, data + size));
    }

    function choose(items) {
        return items[Math.floor(Math.random() * items.length)];
    }

    async function startMusic() {
        if (!context || !music || song || !tracks.length) return;
        // Keep only the current track decoded. Identity also cancels a
        // pending decode when music is switched off and back on.
        const source = song = context.createBufferSource();
        const track = choose(tracks);
        try {
            const buffer = await decode(track);
            if (song !== source) return;
            source.buffer = buffer;
            source.connect(context.destination);
            source.onended = () => {
                if (song !== source) return;
                song = null;
                startMusic();
            };
            source.start();
        } catch (error) {
            if (song !== source) return;
            console.warn("Cannot play bundled music", error);
            tracks.splice(tracks.indexOf(track), 1);
            song = null;
            startMusic();
        }
    }

    imports.env.indev_audio_listener = (x, y, z, fx, fy, fz, ux, uy, uz, enableSound, enableMusic) => {
        if (sound && !enableSound) {
            imports.env.indev_voice_clear();
            for (const source of playing) source.stop();
            playing.clear();
            for (const pool of effects.values()) pool.pending = null;
        }
        sound = enableSound;
        if (music !== enableMusic) {
            music = enableMusic;
            if (music) startMusic();
            else if (song) {
                if (song.buffer) song.stop();
                song = null;
            }
        }
        if (!context) return false;
        const listener = context.listener;
        if (!listener.positionX) {
            listener.setPosition(x, y, z);
            listener.setOrientation(fx, fy, fz, ux, uy, uz);
            return true;
        }
        listener.positionX.value = x;
        listener.positionY.value = y;
        listener.positionZ.value = z;
        listener.forwardX.value = fx;
        listener.forwardY.value = fy;
        listener.forwardZ.value = fz;
        listener.upX.value = ux;
        listener.upY.value = uy;
        listener.upZ.value = uz;
        return true;
    };

    imports.env.indev_audio_play = async (ptr, len, positional, x, y, z, volume, pitch) => {
        if (!sound || !context) return;
        const pool = effects.get(key(ptr, len));
        if (!pool || !pool.variants.length) return;
        const sample = choose(pool.variants);
        if (!sample.buffer) {
            // Coalesce repeated footsteps during first decode instead of
            // replaying a burst. Muting invalidates all pending requests.
            const pending = pool.pending = { time: performance.now() };
            if (!sample.loading) sample.loading = decode(sample);
            try {
                sample.buffer = await sample.loading;
            } catch (error) {
                const index = pool.variants.indexOf(sample);
                if (index !== -1) {
                    pool.variants.splice(index, 1);
                    console.warn("Cannot decode bundled effect", error);
                }
                return;
            }
            if (pool.pending !== pending || performance.now() - pending.time >= 2000) return;
        }
        pool.pending = null;
        if (playing.size >= 28) {
            const oldest = playing.values().next().value;
            oldest.stop();
            playing.delete(oldest);
        }
        const source = context.createBufferSource();
        source.buffer = sample.buffer;
        const gain = context.createGain();
        gain.gain.value = positional ? Math.min(volume, 1) : 0.25;
        gain.connect(context.destination);
        if (positional) {
            source.playbackRate.value = Math.max(0.5, Math.min(2, pitch));
            const panner = context.createPanner();
            panner.distanceModel = "linear";
            panner.refDistance = 0;
            panner.maxDistance = 16 * Math.max(volume, 1);
            panner.positionX.value = x;
            panner.positionY.value = y;
            panner.positionZ.value = z;
            source.connect(panner).connect(gain);
        } else {
            source.connect(gain);
        }
        playing.add(source);
        source.onended = () => playing.delete(source);
        source.start();
    };
}
