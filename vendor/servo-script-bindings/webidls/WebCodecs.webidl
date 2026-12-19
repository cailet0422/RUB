/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// skip-unless CARGO_FEATURE_WEBCODECS

// https://w3c.github.io/webcodecs/#videodecoder-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface VideoDecoder : EventTarget {
  [Throws] constructor(VideoDecoderInit init);
  readonly attribute CodecState state;
  readonly attribute unsigned long decodeQueueSize;
  attribute EventHandler ondequeue;
  [Throws] undefined configure(VideoDecoderConfig config);
  [Throws] undefined decode(EncodedVideoChunk chunk);
  Promise<undefined> flush();
  [Throws] undefined reset();
  [Throws] undefined close();
  static Promise<VideoDecoderSupport> isConfigSupported(VideoDecoderConfig config);
};

enum CodecState { "unconfigured", "configured", "closed" };
enum HardwareAcceleration { "no-preference", "prefer-hardware", "prefer-software" };
callback VideoFrameOutputCallback = undefined (VideoFrame output);
callback WebCodecsErrorCallback = undefined (DOMException error);

dictionary VideoDecoderInit {
  required VideoFrameOutputCallback output;
  required WebCodecsErrorCallback error;
};

dictionary VideoDecoderConfig {
  required DOMString codec;
  BufferSource description;
  [EnforceRange] unsigned long codedWidth;
  [EnforceRange] unsigned long codedHeight;
  [EnforceRange] unsigned long displayAspectWidth;
  [EnforceRange] unsigned long displayAspectHeight;
  VideoColorSpaceInit colorSpace;
  HardwareAcceleration hardwareAcceleration = "no-preference";
  boolean optimizeForLatency = false;
};

dictionary VideoDecoderSupport {
  boolean supported;
  VideoDecoderConfig config;
};

// https://w3c.github.io/webcodecs/#encodedvideochunk-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface EncodedVideoChunk {
  [Throws] constructor(EncodedVideoChunkInit init);
  readonly attribute EncodedVideoChunkType type;
  readonly attribute long long timestamp;
  readonly attribute unsigned long long? duration;
  readonly attribute unsigned long byteLength;
  [Throws] undefined copyTo(BufferSource destination);
};

enum EncodedVideoChunkType { "key", "delta" };
dictionary EncodedVideoChunkInit {
  required EncodedVideoChunkType type;
  required [EnforceRange] long long timestamp;
  [EnforceRange] unsigned long long duration;
  required BufferSource data;
  sequence<object> transfer = [];
};

// https://w3c.github.io/webcodecs/#videoframe-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface VideoFrame {
  [Throws] constructor(BufferSource data, VideoFrameBufferInit init);
  readonly attribute VideoPixelFormat? format;
  readonly attribute unsigned long codedWidth;
  readonly attribute unsigned long codedHeight;
  readonly attribute DOMRectReadOnly? codedRect;
  readonly attribute DOMRectReadOnly? visibleRect;
  readonly attribute unsigned long displayWidth;
  readonly attribute unsigned long displayHeight;
  readonly attribute unsigned long long? duration;
  readonly attribute long long timestamp;
  readonly attribute VideoColorSpace colorSpace;
  [Throws] unsigned long allocationSize(optional VideoFrameCopyToOptions options = {});
  Promise<sequence<PlaneLayout>> copyTo(BufferSource destination,
                                        optional VideoFrameCopyToOptions options = {});
  [Throws] VideoFrame clone();
  undefined close();
};

enum VideoPixelFormat { "RGBA", "RGBX", "BGRA", "BGRX" };
dictionary PlaneLayout {
  required [EnforceRange] unsigned long offset;
  required [EnforceRange] unsigned long stride;
};
dictionary VideoFrameBufferInit {
  required VideoPixelFormat format;
  required [EnforceRange] unsigned long codedWidth;
  required [EnforceRange] unsigned long codedHeight;
  required [EnforceRange] long long timestamp;
  [EnforceRange] unsigned long long duration;
  sequence<PlaneLayout> layout;
  DOMRectInit visibleRect;
  [EnforceRange] unsigned long displayWidth;
  [EnforceRange] unsigned long displayHeight;
  VideoColorSpaceInit colorSpace;
  sequence<object> transfer = [];
};
dictionary VideoFrameCopyToOptions {
  DOMRectInit rect;
  sequence<PlaneLayout> layout;
  VideoPixelFormat format;
  PredefinedColorSpace colorSpace;
};

// https://w3c.github.io/webcodecs/#videocolorspace-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface VideoColorSpace {
  constructor(optional VideoColorSpaceInit init = {});
  readonly attribute VideoColorPrimaries? primaries;
  readonly attribute VideoTransferCharacteristics? transfer;
  readonly attribute VideoMatrixCoefficients? matrix;
  readonly attribute boolean? fullRange;
  VideoColorSpaceInit toJSON();
};
enum VideoColorPrimaries { "bt709", "bt470bg", "smpte170m", "bt2020", "smpte432" };
enum VideoTransferCharacteristics { "bt709", "smpte170m", "iec61966-2-1", "linear", "pq", "hlg" };
enum VideoMatrixCoefficients { "rgb", "bt709", "bt470bg", "smpte170m", "bt2020-ncl" };
dictionary VideoColorSpaceInit {
  VideoColorPrimaries primaries;
  VideoTransferCharacteristics transfer;
  VideoMatrixCoefficients matrix;
  boolean fullRange;
};

// https://w3c.github.io/webcodecs/#audiodecoder-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface AudioDecoder : EventTarget {
  [Throws] constructor(AudioDecoderInit init);
  readonly attribute CodecState state;
  readonly attribute unsigned long decodeQueueSize;
  attribute EventHandler ondequeue;
  [Throws] undefined configure(AudioDecoderConfig config);
  [Throws] undefined decode(EncodedAudioChunk chunk);
  Promise<undefined> flush();
  [Throws] undefined reset();
  [Throws] undefined close();
  static Promise<AudioDecoderSupport> isConfigSupported(AudioDecoderConfig config);
};

callback AudioDataOutputCallback = undefined (AudioData output);
dictionary AudioDecoderInit {
  required AudioDataOutputCallback output;
  required WebCodecsErrorCallback error;
};
dictionary AudioDecoderConfig {
  required DOMString codec;
  required [EnforceRange] unsigned long sampleRate;
  required [EnforceRange] unsigned long numberOfChannels;
  BufferSource description;
};
dictionary AudioDecoderSupport {
  boolean supported;
  AudioDecoderConfig config;
};

// https://w3c.github.io/webcodecs/#encodedaudiochunk-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface EncodedAudioChunk {
  [Throws] constructor(EncodedAudioChunkInit init);
  readonly attribute EncodedAudioChunkType type;
  readonly attribute long long timestamp;
  readonly attribute unsigned long long? duration;
  readonly attribute unsigned long byteLength;
  [Throws] undefined copyTo(BufferSource destination);
};
enum EncodedAudioChunkType { "key", "delta" };
dictionary EncodedAudioChunkInit {
  required EncodedAudioChunkType type;
  required [EnforceRange] long long timestamp;
  [EnforceRange] unsigned long long duration;
  required BufferSource data;
  sequence<object> transfer = [];
};

// https://w3c.github.io/webcodecs/#audiodata-interface
[SecureContext, Exposed=(Window,DedicatedWorker)]
interface AudioData {
  [Throws] constructor(AudioDataInit init);
  readonly attribute AudioSampleFormat? format;
  readonly attribute float sampleRate;
  readonly attribute unsigned long numberOfFrames;
  readonly attribute unsigned long numberOfChannels;
  readonly attribute unsigned long long duration;
  readonly attribute long long timestamp;
  [Throws] unsigned long allocationSize(AudioDataCopyToOptions options);
  [Throws] undefined copyTo(BufferSource destination, AudioDataCopyToOptions options);
  [Throws] AudioData clone();
  undefined close();
};
enum AudioSampleFormat {
  "u8", "s16", "s32", "f32", "u8-planar", "s16-planar", "s32-planar", "f32-planar"
};
dictionary AudioDataInit {
  required AudioSampleFormat format;
  required float sampleRate;
  required [EnforceRange] unsigned long numberOfFrames;
  required [EnforceRange] unsigned long numberOfChannels;
  required [EnforceRange] long long timestamp;
  required BufferSource data;
  sequence<object> transfer = [];
};
dictionary AudioDataCopyToOptions {
  required [EnforceRange] unsigned long planeIndex;
  [EnforceRange] unsigned long frameOffset = 0;
  [EnforceRange] unsigned long frameCount;
  AudioSampleFormat format;
};
