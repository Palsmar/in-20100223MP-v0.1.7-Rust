function registerNetwork({env}) {
    const sockets = new Map();
    const decoder = new TextDecoder();
    let next = 1;
    const memory = (ptr, len) => new Uint8Array(wasm_memory.buffer, ptr, len);
    env.indev_clock_ms = () => performance.now();

    function endpoint(address) {
        // Explicit URLs keep their path and normal ws/wss default ports. A
        // bare game host uses protocol 8's port, including bracketed IPv6.
        if (/^wss?:\/\//i.test(address)) return new URL(address);
        if (/\s|\/\/|[?#@]/.test(address)) throw new Error('Expected host:port or ws(s):// URL');
        const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
        const host = address.split('/')[0];
        const port = /:\d+$/.test(host) ? '' : ':25565';
        return new URL(`${scheme}//${host}${port}${address.slice(host.length)}`);
    }

    env.indev_ws_open = (ptr, len) => {
        const id = next++;
        const state = {queue: [], offset: 0, bytes: 0};
        sockets.set(id, state);
        function fail(reason) {
            state.error ??= reason;
            state.socket?.close();
        }
        try {
            const url = endpoint(decoder.decode(memory(ptr, len)).trim());
            if (url.username || url.password || url.hash) throw new Error('Invalid WebSocket address');
            if (location.protocol === 'https:' && url.protocol === 'ws:') {
                throw new Error('Use wss:// from an HTTPS page');
            }
            const socket = state.socket = new WebSocket(url);
            socket.binaryType = 'arraybuffer';
            socket.onmessage = ({data}) => {
                if (state.error) return;
                if (!(data instanceof ArrayBuffer)) return fail('Expected binary game data');
                if (!data.byteLength) return;
                if (state.bytes + data.byteLength > 32 * 1024 * 1024 || state.queue.length >= 16384) {
                    return fail('WebSocket receive queue full');
                }
                state.queue.push(new Uint8Array(data));
                state.bytes += data.byteLength;
            };
            socket.onerror = () => fail('WebSocket failed. Check the server address, port and allowed browser origins.');
            socket.onclose = ({reason}) => { state.error ??= reason || 'Server closed the connection'; };
        } catch (error) {
            fail(error instanceof SyntaxError ? 'Invalid WebSocket address' : error.message);
        }
        return id;
    };
    env.indev_ws_status = id => {
        const state = sockets.get(id);
        if (state.error) return -1;
        return state.socket.readyState === WebSocket.OPEN ? 1 : 0;
    };
    env.indev_ws_error = (id, ptr, len) => new TextEncoder().encodeInto(sockets.get(id).error, memory(ptr, len)).written;
    env.indev_ws_read = (id, ptr, len) => {
        const state = sockets.get(id);
        // Deliver any final protocol Disconnect before reporting socket close.
        if (!state.bytes) return state.error ? -1 : 0;
        const dst = memory(ptr, len);
        let written = 0, consumed = 0;
        while (written < len && consumed < state.queue.length) {
            const chunk = state.queue[consumed];
            const count = Math.min(len - written, chunk.length - state.offset);
            dst.set(chunk.subarray(state.offset, state.offset + count), written);
            written += count;
            state.offset += count;
            if (state.offset === chunk.length) {
                consumed++;
                state.offset = 0;
            }
        }
        state.queue.splice(0, consumed);
        state.bytes -= written;
        return written;
    };
    env.indev_ws_send = (id, ptr, len) => {
        const state = sockets.get(id);
        const socket = state.socket;
        if (state.error || socket.readyState !== WebSocket.OPEN) return;
        if (socket.bufferedAmount + len > 1024 * 1024) {
            state.error = 'WebSocket send queue full';
            socket.close();
            return;
        }
        socket.send(memory(ptr, len));
    };
    env.indev_ws_close = id => {
        const {socket} = sockets.get(id);
        sockets.delete(id);
        if (socket) {
            socket.onmessage = socket.onerror = socket.onclose = null;
            socket.close(1000);
        }
    };
    return id => sockets.get(id)?.socket;
}
