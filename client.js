function downloadFile(name, bytes, type) {
    const link = document.createElement('a');
    link.download = name;
    link.href = URL.createObjectURL(new Blob([bytes], {type}));
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}

miniquad_add_plugin({
    name: 'indev',
    version: 1,
    on_init() {
        document.getElementById('status').hidden = true;
    },
    register_plugin(imports) {
        const socketFor = registerNetwork(imports);
        registerAudio(imports, socketFor);
        registerStorage(imports);
        const {env} = imports;
        const status = document.getElementById('status');
        const keys = ['indev.options', 'indev.servers'];
        const view = (ptr, size) => new Uint8Array(wasm_memory.buffer, ptr, size);
        env.indev_read_settings = (key, ptr, capacity) => {
            try {
                const text = localStorage.getItem(keys[key]) || '';
                const {read, written} = new TextEncoder().encodeInto(text, view(ptr, capacity));
                return read === text.length ? written : 0;
            } catch (error) {
                console.warn('Cannot read game settings', error);
                return 0;
            }
        };
        env.indev_write_settings = (key, ptr, size) => {
            try {
                localStorage.setItem(keys[key], new TextDecoder().decode(view(ptr, size)));
                return true;
            } catch (error) {
                console.warn('Cannot save game settings', error);
                return false;
            }
        };
        env.indev_download_map = (ptr, size) => downloadFile('mc_map.png', view(ptr, size), 'image/png');

        // Macroquad repeats the grab request every frame. Browsers require a
        // user gesture and release the lock themselves on Escape or tab changes.
        let playing = false;
        let lost = false;
        const locked = () => document.pointerLockElement === canvas;
        function requestLock() {
            // Without permission Miniquad still receives relative motion inside
            // the canvas. Let the player use that after one explicit click.
            canvas.requestPointerLock()?.catch(error => console.warn('Mouse capture:', error.message));
        }
        env.sapp_set_cursor_grab = enabled => {
            if (playing === !!enabled) return;
            playing = !!enabled;
            status.textContent = 'Click to play';
            status.hidden = !playing || locked();
            if (!playing && locked()) document.exitPointerLock();
            if (playing && !locked() && navigator.userActivation?.isActive) requestLock();
        };
        // Keep secondary-button events for inventory clicks and block placement.
        canvas.addEventListener('contextmenu', event => event.preventDefault());
        canvas.addEventListener('mousedown', event => {
            if (!playing || status.hidden) return;
            event.stopImmediatePropagation();
            status.hidden = true;
            requestLock();
        }, true);
        document.addEventListener('pointerlockchange', () => {
            if (locked()) {
                status.hidden = true;
                if (!playing) document.exitPointerLock();
            } else if (playing) {
                lost = true;
            }
        });
        env.indev_lost_lock = () => {
            const result = lost;
            lost = false;
            return result;
        };
    },
});
