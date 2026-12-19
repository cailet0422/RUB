"use strict";

// 64x48 red color source, yuv420p, 10 fps, encoded with FFmpeg's libvpx,
// libvpx-vp9 and libaom-av1. Each value is a complete IVF frame payload.
const samples = [
  ["vp8", "kAMAnQEqQAAwAABHCIWFiIWEiAICAnWqA/gD+gIHO3nizzMeXgD+/W7z/+OZNzDE/45t//FhPA4oyP/xUQA="],
  ["vp09.00.10.08", "gkmDQgAD8AL2ADgkHBhKAAAwYAAAE7//+HMQAAj////3FNv////+rHWAAA=="],
  ["av01.0.04M.08", "EgAKCgAAAAKv95//MAgyFBAAwAAAAoAAAAoFeVJuQ9k6RgIo"],
];
const delta = "0QEABRCsABgAGFgv9AAIjAAA";
const skipped = [];

function skipCodec(name) {
  skipped.push(name);
  statusLine("SKIP " + name + " unavailable");
}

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

// Generated with FFmpeg from a mono 440 Hz sine sampled at 48 kHz. Each
// entry is a complete packet, without the Ogg or ID3 container bytes.
const audioSamples = [
  [
    "opus",
    [
      "+LSvyqrltbCmHLGAnEbSmoCMi3geVQs/hVraAnjV5Ynnw+bB7Ugshb/56nRnv93uCeWQ1a5YNfJMDsIw0bYSAncMrM2YvhuG1AqsaKi6swXEfRi9Wb4BNDPTqGNbhBoVAKbUBaOb9e+dra9ryIDmxQ6a40ljUks+wYs6DHRsoLQjb4OkpAQRCOnG416RAwfrojjXihdHps/yg0UzByTEPIprx2zHR4id0NkJOTjRRH0fTmcKx/KizNHsCd/nrg07YNZCd2+dj/6BouG9gyb5snu4tgCUTJGwTwFggkEqlBstK7eb+0OCnP970YAAAAAAC2A1zAlk7yV2q/VSxkSGoo6nXOa1GeFrknd2BLZVn2+/jEJx66hyxRQxBdQ5a24ELTtzOGJ3Jt408i6yNnNT4gzM7iR9jLsGWuzFV7D2QRDn0F+QrIhz6HBdgN0e0o06qXAHeXqkSv7WsEOa/a+K/hy6ZTbB6UUrBhvaRHnGyFfw5ugnvV60ZjDWQtRMv1KltMTifnRB1JoxChH19t3y/QHgZV5fSMdXb+1Zr3sCSJOiSM68g6P6KVUDbB8+mJD54382zEeoV4nXsBeJFrB2phIHQARN1CVt",
      "+LFymmozjx0fk8urGu5fJC53TRPVxNZW9PnCLpllzH4OKE1MLmxv7JBWccuz7fEIlz5vhGfE+8JhsbNxPUbkMr/Bch8Ol++dtsFYp4ZDA3Zfksz0YKaDb5K2rRi4GZlJ0ofFcl0jS5Orkkzic8m8HyQOK4uP5o2lVBRBtYinHYP4pJfUWdamKTunbCF3knFjmcPWkJO8IyQjJaXP3nDozD9rcQp8Bas6O47RDO6ZUuGmlheBuCiV+kNUbFOipjSXqFYDD1HfZ+AzSrGRfhTRdf5QUyf3h5kUkQ1OZHKVGNusGMnQQsaSGLZzP5UTJToiO2gRkCNtIKhkmBTnf/IuNvT+CcqiY6qE6pPPpXp8wrWhVAk3rg==",
      "+LBNzyoEDmbxkpcbUL0FtMnizKNRVkqwq0iqeQ8koXwf2Dj//eejnEEq6C+Qz1nD5p152B0bIsX+EpJMvi4DVNDFNjurzMph4w3FjGy5GfMEiD5CIEFrJkWt8/xv15xeB/prBzvvjI87JVHi8mzvNho1QVXYdH6hWcKpTE0PrDjwO28qLn2GQLXVyv5XkO1WFJWEH7atls1DY+EUwTSsxAPOl8zctWABf2fwWxTSR47ADc4CsjmdqGRf9CBsFNbD/+jOALqgoHJXCnWQb8zNLUICSWNoVV/NqRN2e11GRG4zzGE1BfkUbIIjP9K1/sQ1VQu74lu3BGI6YtgmRCjVjS48oSx0IrE30mMqH0NN76b26b/s8dVD3nrCvbg5SnhzUtQf8p+u"
    ]
  ],
  [
    "mp4a.40.2",
    [
      "//FMQCW//N4CAExhdmM2MS4xOS4xMDEAAlytW6paEh6lx4r9PvxnXU1xULl1ciJUqOzwcBANfa1/hWaDP2xdjfSXV3BLJMzf4bW2yFZtkbknMWxdVZRvLfuys+5q+J9a656S2Tn7VOLdZ4bju9cDvWc5VjcVcbNvOda7lWU47OdCznQsTjtt2rec61nOrjYrDWp21ZzoWJx2NsVxs2g4rQbFjblibVidCsOOuNitNitM9ca1WaadtU7TRtarNatM9aZ6lrVZpo2rRtNG0z7HVWOqsdSv0bTRtWjas+0z6/VVtVVUKqUwymGUwylctVQqqFVQq5TDKbtTdrVy1VdKpRS1ctlkyyZZK5aVKKlLpS5bLJlkyyZcoqUVFFFFFFFFFFFFFFFFFFFFFFFFwA==",
      "//FMQCzf/AFimtmZPeLVRkjFXKrFEJuVmRF/+Pw60w9SaT7XfxqBdv+P30TWopn7daL4u5TAA/3FkPPPMzthSeEiUUKX9/J+CJYqH3lPMtCjXi9yTzGmWpxM6nblWYOZip2tRs2ZPTrZrHPqpTNGFC82GOGOE0hGR44M80jORkYSEhISEhN7NwkJCTi2ndwkJKhM2Tu/8vH8MOyUQbBbWARBgSGRh1IGZd9xzCkbsUjVjEijl3EysogyLW4SIxfrplL2d6p+b2rsbYNlV9HO04q41p6gcTPTraNflKpMlGFxM9Oto1UpVMmIwthnp2OjX5SqZMRjM7PNWzVspVKTSk0aFGFGFwx7scMcMZJpJmdiavUwMDAwMDFSonUwMDDpQZEiu3cGrwMEBIJUOWE/AecJWopE4iRA/te6tG7VidqxM9O7VicVO4rE2adxVhsU7PRs9ItmrZT4YY9uMmOFLtJGG5bd/A==",
      "//FMQBrf/AEO9q5wjRMHWKHRPHX5/t+t39+LvquK1c3epKh2qiVK03KvncFLfXsSzF8VPci2iPS+PgSkH1717i7i7FiQwfZvxUbUr3D9R+o/fe8c0uGBcxfcvz3a3F2FOKc4jxr2rxbo2mXC9TdmLY31LurNUWRxjpHYuxcw2y4TUtttttjY04aOTtfs+zuZr11lcL2uFwqqXc0drwfl4MUE7G2WNtpzR0aNrU4s1m9DVXU7xVU461zcWphkmJHVRkoCmNNGwSWTsespqWSx2+FxVTLNzw=="
    ]
  ],
  [
    "mp3",
    [
      "//t0xAAAB6AhQvTxgCLZtCLDPUAAACXfbJcEjEPLmxDcAuALAGAfirhsavZ378HwQBAEAQwfD+CAIawfflDkp7+j39Hv6Pf/DAPn6wIGOD/R7zE7NANivSwxJB0zZD5pMFccU1nPwzksJbMHkN42ohI0tTZJJnYQYcoWBhOhTBADGQcBDLANBNA5D8pH8DfSQMKeAz5xFFuBnUgBAsDGC1KfgYwiA8ABgwAGDDBfHbqbBuEGwofsFwwWhCbdv+GrQyKK8ILB8QxooH//EKjqFzCtiGi5RlSa//8c4c4okVIqUiLEWMSZ//2+XTIvF5ZdRUkbLRb/+//9LZSq0qSLIpJGX/2T3/9VCgAAYAAwC0CCMDvBXDBEQL0wc4HJMTyX",
      "//t0xAuCkHG7Bx3xAAHkt2DV/ZTQWzfd2NgymcV8MPrC0jBKwHswEsCvMEmBAzA0gM0wMQAXEgE2M1LX2msqPtS10p5rznu+/5LPREsRVp3fQ+r9LrZdrs1i9aNSZKbd3MjLvtTVVara61/z/U5b0S/3b3392bMYTWrNxbluDco+oUDAfAGswK0B2MEUAtTCFwZAxjwmzPN0MXDG2gYUwhcBQPaRDJnwxCBMpfDVDYujKhGtK6Fbkd90p0WshLMzezqiDP3dE3dc1D5H0dlS97bcvVV8q/10ktVZkXN8Vautenk7vcrGohHXyv7b37NSFt0d84k1cmoWO10wEkCMMAGA8zAJAbgwJcPtMIKXhjRIHfswlwQyMDxByTwvo6Bu",
      "//t0xBKD0Cm7BA/spoICOmCB/hTQO1LzmhoB9REnvYDjn6czt5t0ZPajnV1u7dnVCDCVWjMq7bUofTVS0WzXeTsXsrLaYzuzPq1JJU41U2a9FavNevz/oxUogh+jed7Xe5WpKLEdTszWDHrHExRIQoqMB7ASjAwgCcwUsAEBwoQY8KA2n7ngUBkJYCuYU4A9HNViZxWpiRSBVOjhHUSjoxU69iPnVHujO2qVZkZH/LWztREUzoZtk0ofRtBlSXfSzvlfRBiTSls6+1JCURJEfd5Mfq2ZOq9PZSSpRiMnVTebb3K3Cj1kd3oHybOiulhrKaEAAJAAMBiAjTAUwNowFgGDMCVDbDB0FJ0z7ZpAMHoDnzASQXIz2pNpGwGQnBhw"
    ]
  ]
];

async function audioTests(target) {
  const format = {format:"s16", numberOfFrames:3, numberOfChannels:2, sampleRate:48000, timestamp:-17};
  const source = new Int16Array([1,2,-32768,16384,0,-16384]);
  const audio = new AudioData({...format, data:source, transfer:[source.buffer]});
  check(source.byteLength === 0 && audio.numberOfChannels === 2, "audio transfer");
  const opts = {format:"f32-planar",planeIndex:1,frameOffset:1};
  const channel = new Float32Array(audio.allocationSize(opts) / 4);
  audio.copyTo(channel, opts);
  check(channel[0] === 0.5 && channel[1] === -0.5, "audio conversion");
  await rejects("RangeError", () => audio.allocationSize({planeIndex:1}));
  audio.close();
  await rejects("InvalidStateError", () => audio.clone());

  const invalid = {codec:"opus", numberOfChannels:1, sampleRate:0};
  await rejects("TypeError", () => AudioDecoder.isConfigSupported(invalid));
  check(!(await AudioDecoder.isConfigSupported({...invalid, sampleRate:48000,
    description:new Uint8Array(19)})).supported, "invalid OpusHead");
  check(!(await AudioDecoder.isConfigSupported({codec:"mp4a.40.2", sampleRate:48000,
    numberOfChannels:1, description:new Uint8Array([0x12, 0x10])})).supported,
    "mismatched AAC frequency or channel count");

  for (const [codec, packets] of target ? audioSamples : audioSamples.slice(0,1)) {
    const cfg = {codec, sampleRate:48000, numberOfChannels:1};
    const support = await AudioDecoder.isConfigSupported(cfg);
    if (!support.supported && codec !== "opus") {
      skipCodec(codec);
      continue;
    }
    check(support.supported && support.config.sampleRate === 48000, codec);
    const frames = [], errors = [];
    const decoder = new AudioDecoder({output:a => frames.push(a), error:e => errors.push(e)});
    decoder.configure(cfg);
    packets.forEach((payload,index) => {
      const data = Uint8Array.from(atob(payload), x => x.charCodeAt(0));
      const packet = new EncodedAudioChunk({type:"key",timestamp:20000*index-71,data});
      const copy = new Uint8Array(packet.byteLength);
      packet.copyTo(copy);
      check(copy.every((n,i) => n===data[i]), "audio bytes");
      decoder.decode(packet);
    });
    await decoder.flush();
    check(frames.length === packets.length && !errors.length && !decoder.decodeQueueSize,
      "audio frame count " + codec);
    let peak = 0;
    for (const [i,frame] of frames.entries()) {
      check(frame.sampleRate === 48000 && frame.numberOfChannels === 1 &&
        frame.timestamp === 20000*i-71 && frame.duration > 0, "audio timing " + codec);
      const data = frame.clone();
      frame.close();
      const samples = new Float32Array(data.numberOfFrames);
      data.copyTo(samples, {format:"f32-planar",planeIndex:0});
      for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
      data.close();
    }
    check(peak > 0.05 && peak < 0.5, "decoded audio peak " + peak);
    if (codec === "mp4a.40.2") {
      // The same 48 kHz, mono AAC-LC packets without their 7-byte ADTS
      // headers. The AudioSpecificConfig is passed as a view and copied.
      const description = new Uint8Array([0, 0x11, 0x88, 0]).subarray(1, 3);
      const raw = await AudioDecoder.isConfigSupported({...cfg, description});
      description.fill(0);
      check(raw.supported && new Uint8Array(raw.config.description).join() === "17,136",
        "AAC configuration ownership");
      decoder.configure(raw.config);
      frames.length = 0;
      packets.forEach((payload, index) => {
        const data = Uint8Array.from(atob(payload), x => x.charCodeAt(0)).subarray(7);
        decoder.decode(new EncodedAudioChunk({type:"key",timestamp:21333*index,data}));
      });
      await decoder.flush();
      check(frames.length === 3 && frames[1].numberOfFrames === 1024, "raw AAC frame count");
      const samples = new Float32Array(1024);
      frames[1].copyTo(samples, {planeIndex:0});
      check(Math.max(...samples) > 0.08, "raw AAC samples");
      frames.forEach(frame => frame.close());
    }
    decoder.close();
    if (target) statusLine(codec + " audio OK");
  }
}

async function capabilityTests() {
  const api = navigator.mediaCapabilities;
  check(api && api === navigator.mediaCapabilities, "MediaCapabilities instance");
  const video = {contentType:'video/webm; codecs="vp8"',width:64,height:48,framerate:10,bitrate:50000};
  const audio = {contentType:'audio/webm; codecs="opus"',samplerate:48000,channels:"1"};
  const info = await api.decodingInfo({type:"file",video,audio});
  check(typeof info.supported === "boolean" && !info.smooth && !info.powerEfficient && info.keySystemAccess===null,
    "file capability " + JSON.stringify(info));
  if (typeof document !== "undefined") {
    // Some minimal runtimes decode elementary streams but lack WebM demux.
    const element = document.createElement("video");
    const file = [video,audio].every(c => element.canPlayType(c.contentType) === "probably");
    check(info.supported === file, "file type mismatch");
    if (!file) skipCodec("WebM playback");
  }
  const unknown = await api.decodingInfo({type:"file",video:{...video,contentType:'video/webm; codecs="unknown"'}});
  check(!unknown.supported, "unknown codec support");
  await rejects("TypeError", () => api.decodingInfo({type:"file"}));
  await rejects("TypeError", () => api.decodingInfo({type:"file",video:{...video,framerate:0}}));
  const source = await api.decodingInfo({type:"media-source",video});
  check(typeof source.supported === "boolean", "media-source capability");
  // A worker can query the playback backend even when construction of the
  // MediaSource itself is restricted to a window.
  if (typeof document !== "undefined") {
    const canPlay = typeof MediaSource !== "undefined" && MediaSource.isTypeSupported(video.contentType);
    check(source.supported === canPlay, "media-source type mismatch");
  }
}

async function reconfigureTests() {
  const frames = [], errors = [];
  const decoder = new VideoDecoder({output:f => frames.push(f), error:e => errors.push(e)});
  const cfg = {codec:"vp8", hardwareAcceleration:"prefer-software"};
  const key = chunk(samples.find(([name]) => name === cfg.codec)[1], "key", 0);
  decoder.configure(cfg);
  decoder.decode(key);
  decoder.configure({...cfg, displayAspectWidth:2, displayAspectHeight:1, colorSpace:{transfer:"linear"}});
  decoder.decode(key);
  await decoder.flush();
  check(frames.length === 2 && frames[0].displayWidth === 64 &&
    frames[1].displayWidth === 96 && frames[1].colorSpace.transfer === "linear",
    "configuration leaked into earlier frames");
  frames.forEach(f => f.close());
  frames.length = 0;
  // This synchronous burst cannot be drained by the script event loop.
  let exceeded = false;
  for (let i = 0; i < 130; ++i) {
    try { decoder.decode(key); }
    catch (e) {
      if (e.name !== "QuotaExceededError") throw e;
      exceeded = true;
      break;
    }
  }
  check(exceeded && decoder.decodeQueueSize > 0, "decoder queue bound");
  decoder.reset();
  decoder.configure(cfg);
  await decoder.flush();
  check(!errors.length && !frames.length && !decoder.decodeQueueSize, "stale frame after reset");
  decoder.close();
}

async function videoTests(target) {
  await capabilityTests();
  await audioTests(target);
  check(isSecureContext && typeof VideoDecoder === "function", "decoder missing");
  check(!(await VideoDecoder.isConfigSupported({codec:"foo/x-bogus"})).supported, "unknown codec");
  check(!(await VideoDecoder.isConfigSupported({codec:"avc1.64000a",
    description:new Uint8Array([1,0,1,0,255,255,0,1])})).supported, "malformed avcC");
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
    if (codec !== "vp8" && !support.supported) {
      skipCodec(codec);
      continue;
    }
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
  if (target) await reconfigureTests();
  let onError;
  const failed = new Promise(resolve => { onError = resolve; });
  const unsupported = new VideoDecoder({output:() => onError(null), error:onError});
  unsupported.configure({codec:"foo/x-bogus"});
  await rejects("NotSupportedError", () => unsupported.flush());
  const failure = await failed;
  check(unsupported.state === "closed" && failure instanceof DOMException &&
    failure.name === "NotSupportedError", "error callback");
}

if (typeof document === "undefined") {
  videoTests(null).then(() => postMessage("OK"), e => postMessage(e + " " + e.stack));
}
