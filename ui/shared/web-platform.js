// Shared by the diagnostic page and loopback integration tests. Checking
// navigator.gpu alone cannot tell us whether a device can execute commands.
(() => {
  async function compute() {
    if (!navigator.gpu) return {status: "unavailable"};
    const adapter = await navigator.gpu.requestAdapter();
    if (!adapter) return {status: "no_adapter"};
    const device = await adapter.requestDevice();
    let map, result;
    try {
      const shader = device.createShaderModule({code: [
        "@group(0) @binding(0) var<storage, read_write> output: array<u32>;",
        "@compute @workgroup_size(4)",
        "fn main(@builtin(global_invocation_id) id: vec3u) {",
        "  output[id.x] = (id.x + 1u) * 7u;",
        "}"
      ].join("\n")});
      const pipeline = device.createComputePipeline({
        layout: "auto", compute: {module: shader, entryPoint: "main"}
      });
      const storage = device.createBuffer({size: 16, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC});
      map = device.createBuffer({size: 16, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ});
      const group = device.createBindGroup({
        layout: pipeline.getBindGroupLayout(0), entries: [{binding: 0, resource: {buffer: storage}}]
      });
      const encoder = device.createCommandEncoder();
      const pass = encoder.beginComputePass();
      pass.setPipeline(pipeline);
      pass.setBindGroup(0, group);
      pass.dispatchWorkgroups(1);
      pass.end();
      encoder.copyBufferToBuffer(storage, 0, map, 0, 16);
      device.queue.submit([encoder.finish()]);
      await map.mapAsync(GPUMapMode.READ);
      result = Array.from(new Uint32Array(map.getMappedRange()));
      map.unmap();
      storage.destroy();
      const info = adapter.info;
      return {
        status: result.join(",") === "7,14,21,28" ? "pass" : "failed",
        result,
        fallback: info?.isFallbackAdapter ?? adapter.isFallbackAdapter ?? null,
        adapter: [info?.vendor, info?.architecture, info?.description].filter(Boolean).join(" ")
      };
    } finally {
      map?.destroy();
      device.destroy();
    }
  }

  async function gpu(timeoutMs = 15000) {
    let timer;
    try {
      return await Promise.race([
        compute(),
        new Promise(resolve => { timer = setTimeout(() => resolve({status: "timeout"}), timeoutMs); })
      ]);
    } catch (err) {
      return {status: "failed", reason: String(err).slice(0, 150)};
    } finally {
      clearTimeout(timer);
    }
  }

  function gl() {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    try {
      const gl = canvas.getContext("webgl2", {antialias: false});
      if (!gl) return false;
      gl.clearColor(1, 0, 0, 1);
      gl.clear(gl.COLOR_BUFFER_BIT);
      const pixel = new Uint8Array(4);
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
      return pixel.join(",") === "255,0,0,255";
    } catch { return false; }
  }

  function features() {
    const g = globalThis;
    return {
      "WebGL 2": gl(),
      "WebAssembly": !!g.WebAssembly?.validate(Uint8Array.of(0,97,115,109,1,0,0,0)),
      "Web Crypto": !!g.crypto?.subtle,
      "Web Audio": !!g.AudioContext,
      "Web Workers": !!g.Worker,
      "IndexedDB": !!g.indexedDB,
      "Shared Workers": !!g.SharedWorker,
      "OffscreenCanvas": !!g.OffscreenCanvas,
      "WebSocket": !!g.WebSocket,
      "WebRTC": !!g.RTCPeerConnection,
      "Media Source Extensions": !!g.MediaSource,
      "WebCodecs": !!g.VideoDecoder,
      "MediaCapabilities": !!navigator.mediaCapabilities,
      "Service Workers": !!navigator.serviceWorker,
      "WebTransport": !!g.WebTransport,
      "WebXR": !!navigator.xr
    };
  }

  globalThis.RubPlatform = Object.freeze({gpu, features});
})();
