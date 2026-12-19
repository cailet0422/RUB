"use strict";

// 64x48 red color source, yuv420p, 10 fps, encoded with FFmpeg's libvpx,
// libvpx-vp9 and libaom-av1. Each value is a complete IVF frame payload.
const samples = [
  ["vp8", "kAMAnQEqQAAwAABHCIWFiIWEiAICAnWqA/gD+gIHO3nizzMeXgD+/W7z/+OZNzDE/45t//FhPA4oyP/xUQA="],
  ["vp09.00.10.08", "gkmDQgAD8AL2ADgkHBhKAAAwYAAAE7//+HMQAAj////3FNv////+rHWAAA=="],
  ["av01.0.04M.08", "EgAKCgAAAAKv95//MAgyFBAAwAAAAoAAAAoFeVJuQ9k6RgIo"],
];
const delta = "0QEABRCsABgAGFgv9AAIjAAA";

function check(condition, message) {
  if (!condition) throw Error(message);
}

async function rejects(name, operation) {
  try { await operation(); }
  catch (e) {
    check(e.name === name, "expected " + name + ", received " + e);
    return;
  }
  throw Error("expected " + name);
}

function chunk(payload, type, timestamp) {
  const bytes = Uint8Array.from(atob(payload), x => x.charCodeAt(0));
  const owner = new Uint8Array(bytes.length + 6);
  const data = owner.subarray(2, 2 + bytes.length);
  data.set(bytes);
  const encoded = new EncodedVideoChunk({
    data, type, timestamp, duration: 100000, transfer: [owner.buffer],
  });
  check(owner.byteLength === 0, "transfer");
  const copy = new Uint8Array(bytes.length + 3);
  encoded.copyTo(copy.subarray(1));
  check(encoded.byteLength === bytes.length && encoded.type === type &&
    encoded.timestamp === timestamp && encoded.duration === 100000 &&
    bytes.every((b, i) => copy[i + 1] === b) && !copy[0], "chunk bytes");
  return encoded;
}

function red(p, i = 0) {
  return p[i] > 220 && p[i+1] < 24 && p[i+2] < 24 && p[i+3] === 255;
}

async function verify(frame, timestamp, target) {
  check(frame instanceof VideoFrame && frame.timestamp === timestamp &&
    frame.duration === 100000 && frame.codedWidth === 64 && frame.codedHeight === 48 &&
    frame.visibleRect.width === 64 && frame.displayHeight === 48, "frame dimensions or timing");
  const clone = frame.clone();
  frame.close();
  await rejects("InvalidStateError", () => frame.allocationSize());
  check(frame.format === null && frame.codedWidth === 0, "closed frame");
  const options = {format:"RGBA", rect:{x:2,y:1,width:3,height:2}, layout:[{offset:3, stride:17}]};
  const bytes = new Uint8Array(clone.allocationSize(options) + 2).fill(47);
  const [plane] = await clone.copyTo(bytes.subarray(1), options);
  check(plane.offset === 3 && plane.stride === 17 && red(bytes,4) && red(bytes,21) &&
    bytes[0] === 47 && bytes[20] === 47, "strided RGBA readback");
  await rejects("TypeError", () => clone.copyTo(new Uint8Array(1)));
  await rejects("TypeError", () => clone.allocationSize({rect:{x:63,width:3,height:2}}));
  if (target) {
    target.drawImage(clone, 0, 0);
    const bitmap = await createImageBitmap(clone);
    target.drawImage(bitmap, 64, 0);
    bitmap.close();
    check(red(target.getImageData(24, 24, 1, 1).data) &&
      red(target.getImageData(96, 24, 1, 1).data), "canvas and bitmap colors");
  }
  clone.close();
}

async function videoTests(target) {
  check(isSecureContext && typeof VideoDecoder === "function", "decoder missing");
  check(!(await VideoDecoder.isConfigSupported({codec:"foo/x-bogus"})).supported, "unknown codec");
  await rejects("TypeError", () => VideoDecoder.isConfigSupported({codec:"vp8", codedWidth:1}));
  const data = new Uint8Array([1,2,3,4,5,6,7,8]);
  const init = {format:"RGBA", codedWidth:2, codedHeight:1, timestamp:0};
  await rejects("DataCloneError", () => new VideoFrame(data, {
    ...init, transfer:[data.buffer, data.buffer],
  }));
  check(data.byteLength === 8, "partially detached an invalid transfer list");
  await rejects("TypeError", () => new VideoFrame(data, {
    ...init, layout:[{offset:0xffffffff,stride:8}],
  }));
  const raw = new VideoFrame(data, {...init, visibleRect:{x:1,width:1,height:1}});
  data.fill(0);
  const bytes = new Uint8Array(4);
  await raw.copyTo(bytes.buffer, {format:"BGRA"});
  check(bytes.join() === "7,6,5,8" && raw.codedWidth === 2 && raw.displayWidth === 1,
    "frame crop and channel conversion");
  raw.close();
  const configs = target ? samples : samples.slice(0,1);
  for (const [codec, data] of configs) {
    const cfg = {codec, hardwareAcceleration:"prefer-software", codedWidth:64, codedHeight:48};
    const support = await VideoDecoder.isConfigSupported(cfg);
    if (codec !== "vp8" && !support.supported) continue;
    check(support.supported && support.config.codec === codec, "missing " + codec);
    const frames = [], errors = [];
    const decoder = new VideoDecoder({output:frame => frames.push(frame), error:e => errors.push(e)});
    check(decoder.state === "unconfigured", "initial state");
    const key = chunk(data, "key", -1337);
    const next = chunk(delta, "delta", 98663);
    await rejects("InvalidStateError", () => decoder.decode(key));
    decoder.configure(cfg);
    await rejects("DataError", () => decoder.decode(next));
    decoder.decode(key);
    const pending = decoder.flush();
    decoder.reset();
    await rejects("AbortError", () => pending);
    check(!frames.length && !decoder.decodeQueueSize, "reset leaked output");
    decoder.configure(cfg);
    let dequeued = 0;
    decoder.ondequeue = () => ++dequeued;
    decoder.decode(key);
    if (codec === "vp8") decoder.decode(next);
    check(decoder.decodeQueueSize > 0, "missing queued frames");
    await decoder.flush();
    check(!errors.length && dequeued && !decoder.decodeQueueSize &&
      frames.length === (codec === "vp8" ? 2 : 1), "flush or dequeue " + codec);
    await rejects("DataError", () => decoder.decode(next));
    for (const [index, frame] of frames.entries()) {
      await verify(frame, 100000 * index - 1337, target);
    }
    decoder.close();
    await rejects("InvalidStateError", () => decoder.flush());
    if (target) statusLine(codec + " OK");
  }
  const failure = await new Promise(resolve => {
    const decoder = new VideoDecoder({output:() => resolve(null), error:resolve});
    decoder.configure({codec:"foo/x-bogus"});
  });
  check(failure instanceof DOMException && failure.name === "NotSupportedError", "error callback");
}

if (typeof document === "undefined") {
  videoTests(null).then(() => postMessage("OK"), e => postMessage(e + " " + e.stack));
}
