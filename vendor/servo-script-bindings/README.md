# Servo Script Bindings 0.9.0

This directory contains the normalized source distribution of
[servo-script-bindings 0.9.0](https://crates.io/crates/servo-script-bindings/0.9.0),
from [Servo components/script_bindings](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/script_bindings)
under the [Mozilla Public License 2.0](LICENSE). The crate archive has SHA-256
`09ad82fec7474c9eb617084276fa3e85ea10bbe33cd50e76b7c57f11b37eb423`.
The unpublished manifest, build cache marker and nested lockfile are excluded.
Third-party sources and WebIDL files retain their original license notices.
Servo generates both its DOM interface map and Rust bindings from this crate.
RUB uses it together with the corresponding local `servo-script` source.

## Local changes

- `SVGElement` exposes its owner SVG and nearest SVG viewport.
  `SVGSVGElement` supports subtree ID lookup and point, rectangle and
  matrix factories. The bindings use Servo's existing DOM geometry
  objects. `getCTM()` and `getScreenCTM()` can return null if there is
  no connected viewport or its geometry cannot be resolved.
- SVG `getBBox()` measures local geometry, including transformed descendants
  and same-document `use` references. Curved paths use transformed cubic
  extrema. Queries have a shared budget for subtree visits, path data,
  expanded segments and nesting depth. Basic stroke bounds are supported
  for straight segments and simple shapes. Complex strokes, markers,
  clipping, text shaping, intrinsic image sizing, complex nested viewports
  and CSS geometry overrides are outside this subset.
- Rectangles, circles, ellipses, lines, images, `use` and `svg` expose live
  `SVGAnimatedLength` properties. The base value writes the attribute and
  the animation value is read-only. `createSVGLength()` creates a detached
  value. Unit conversion supports physical units, pixels and percentages
  in explicitly sized SVG viewports. Font-relative conversion and CSS
  expression evaluation are unavailable.
- `SVGGeometryElement.getTotalLength()` and `getPointAtLength()` expose
  the local geometry implementation and its DOM exceptions.
- Native SVG animated-number and URL wrappers, component transfer functions,
  filter element bindings and inherited geometry attributes. These reflect
  base values and do not implement a SMIL timeline.
- Image decoding hints and candidate-list reflection on `img`, `source` and
  `link` elements.
- HTMLVideoElement.getVideoPlaybackQuality and the Window-exposed
  VideoPlaybackQuality interface with three read-only snapshot fields.
  The deprecated corruptedVideoFrames counter is unavailable.

- Anchor and area elements reflect the `download` attribute for generated files.
- WebCodecs audio and video interfaces, WebIDL generation settings and CanvasImageSource
  support for VideoFrame.
- MediaCapabilities.decodingInfo and the Navigator and WorkerNavigator getters.

The optional `mse` feature adds the three MediaSource, SourceBuffer and
SourceBufferList interfaces, a URL.createObjectURL overload and a MediaSource
option for HTMLMediaElement.srcObject. Their WebIDL and DOM implementations
are excluded together when the feature is disabled.

RUB adds WebIDL for Typed OM values, style maps, content visibility,
HTMLAllCollection and related legacy attributes. The named property traps
distinguish collections, forms and DOMStringMap. Dispatch includes data
descriptors, indexed writes and changes to the prototype-visible names.
See [the DOM regression tests](../../tests/compat/legacy_dom/).
