// The generated wasm-bindgen glue is included before this worker.
self.onmessage = async ({ data: { wasm, buffer, request } }) => {
    try {
        await wasm_bindgen({ module_or_path: wasm });
        const result = wasm_bindgen.load_ttf(new Uint8Array(buffer), request);
        self.postMessage({ result: JSON.parse(result) });
    } catch (error) {
        self.postMessage({ error: String(error) });
    }
};