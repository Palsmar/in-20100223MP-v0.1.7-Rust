function registerStorage(imports) {
    const encode = new TextEncoder();
    const decode = new TextDecoder();
    const view = (ptr, len) => new Uint8Array(wasm_memory.buffer, ptr, len);
    const names = keys => encode.encode(JSON.stringify(keys));

    function openDatabase() {
        return new Promise((resolve, reject) => {
            const request = indexedDB.open("indev", 1);
            request.onupgradeneeded = () => request.result.createObjectStore("worlds");
            request.onerror = () => reject(request.error);
            request.onsuccess = () => resolve(request.result);
            request.onblocked = () => {
                // An open request can't be cancelled, even after we reject.
                request.onsuccess = () => request.result.close();
                reject(new Error("Close other game tabs and try again"));
            };
        });
    }

    async function transaction(mode, action) {
        const db = await openDatabase();
        try {
            return await new Promise((resolve, reject) => {
                const tx = db.transaction("worlds", mode);
                // A successful put can still be rolled back, e.g. on quota failure.
                tx.onabort = () => reject(tx.error || new Error("Storage request aborted"));
                const request = action(tx.objectStore("worlds"));
                tx.oncomplete = () => resolve(request.result);
            });
        } finally {
            db.close();
        }
    }

    // The menu can be dismissed before an operation finishes. Each callback
    // writes only to its own request, not the next menu's pending result.
    let current;
    async function start(action) {
        const request = current = {};
        try {
            request.data = await action(request);
        } catch (error) {
            request.failed = true;
            request.data = encode.encode(error.message || String(error));
        }
    }

    imports.env.indev_world_result = () => {
        if (!current.data) return 0;
        return (current.data.length + 1) * (current.failed ? -1 : 1);
    };
    imports.env.indev_world_copy = ptr => {
        view(ptr, current.data.length).set(current.data);
        current.data = null;
    };
    imports.env.indev_world_list = () => start(async () => {
        const keys = await transaction("readonly", store => store.getAllKeys());
        return names(keys);
    });
    imports.env.indev_world_pick = maxSize => start(async request => {
        const input = document.createElement("input");
        input.type = "file";
        input.accept = ".mclevel";
        const file = await new Promise(resolve => {
            input.onchange = () => resolve(input.files[0]);
            input.oncancel = () => resolve(null);
            input.click();
        });
        if (!file) return names([]);
        if (file.size > maxSize) throw new Error("Compressed save is too large");
        request.file = file;
        return names(["/" + file.name]);
    });
    imports.env.indev_world_load = (ptr, len) => {
        const file = current?.file;
        start(async () => {
            const name = decode.decode(view(ptr, len));
            if (name.startsWith("/")) return new Uint8Array(await file.arrayBuffer());
            const data = await transaction("readonly", store => store.get(name));
            if (!data) throw new Error("Level not found");
            return data;
        });
    };
    imports.env.indev_world_save = (ptr, len, data, size) => start(async () => {
        const name = decode.decode(view(ptr, len));
        const bytes = view(data, size);
        if (name.startsWith("/")) {
            downloadFile(name.slice(1), bytes, "application/octet-stream");
        } else {
            // The Wasm allocation is released when the import returns. Slice
            // only the compressed save, not the whole Wasm memory buffer.
            const snapshot = bytes.slice();
            await transaction("readwrite", store => store.put(snapshot, name));
        }
        return new Uint8Array(0);
    });
}
