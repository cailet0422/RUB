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
  boolean optimizeForLatency;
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
