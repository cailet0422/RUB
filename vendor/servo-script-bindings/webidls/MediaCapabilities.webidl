/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// https://w3c.github.io/media-capabilities/
[Exposed=(Window,Worker)]
interface MediaCapabilities {
  Promise<MediaCapabilitiesDecodingInfo> decodingInfo(MediaDecodingConfiguration configuration);
};

enum MediaDecodingType { "file", "media-source", "webrtc" };

dictionary MediaDecodingConfiguration {
  required MediaDecodingType type;
  VideoConfiguration video;
  AudioConfiguration audio;
  object keySystemConfiguration;
};
dictionary VideoConfiguration {
  required DOMString contentType;
  required [EnforceRange] unsigned long width;
  required [EnforceRange] unsigned long height;
  required [EnforceRange] unsigned long long bitrate;
  required double framerate;
};
dictionary AudioConfiguration {
  required DOMString contentType;
  DOMString channels;
  [EnforceRange] unsigned long long bitrate;
  [EnforceRange] unsigned long samplerate;
};
dictionary MediaCapabilitiesDecodingInfo {
  boolean supported;
  boolean smooth;
  boolean powerEfficient;
  object? keySystemAccess = null;
};
