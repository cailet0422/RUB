/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! RGB video frames. Stride and offset describe a single packed plane. Check
//! the complete extent before touching user data or allocating frame storage.

use std::cell::RefCell;
use std::sync::Arc;

use dom_struct::dom_struct;
use euclid::default::Size2D;
use js::context::JSContext;
use js::realm::CurrentRealm;
use js::rust::HandleObject;
use pixels::{Snapshot, SnapshotAlphaMode, SnapshotPixelFormat};
use script_bindings::error::{Error, Fallible};
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use script_bindings::root::{Dom, DomRoot};

use crate::dom::bindings::codegen::Bindings::CanvasRenderingContext2DBinding::PredefinedColorSpace;
use crate::dom::bindings::codegen::Bindings::DOMRectReadOnlyBinding::DOMRectInit;
use crate::dom::bindings::codegen::Bindings::ImageBitmapBinding::ImageBitmapOptions;
use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    PlaneLayout, VideoColorPrimaries, VideoColorSpaceInit, VideoColorSpaceMethods,
    VideoDecoderConfig, VideoFrameBufferInit, VideoFrameCopyToOptions, VideoFrameMethods,
    VideoMatrixCoefficients, VideoPixelFormat as Format, VideoTransferCharacteristics,
};
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::domrectreadonly::DOMRectReadOnly;
use crate::dom::globalscope::GlobalScope;
use crate::dom::imagebitmap::ImageBitmap;
use crate::dom::promise::{Promise, RootedPromise};

use super::BufferSource;
use super::backend::{Frame, Storage, Timing, valid_size};
use super::videocolorspace::VideoColorSpace;

fn invalid() -> Error {
    Error::Type(c"Invalid video frame size, crop, or layout".to_owned())
}

#[derive(Clone, Copy, Default, JSTraceable, MallocSizeOf)]
pub(super) struct Metadata {
    aspect: Option<(u32, u32)>,
    primaries: Option<VideoColorPrimaries>,
    transfer: Option<VideoTransferCharacteristics>,
    matrix: Option<VideoMatrixCoefficients>,
    full_range: Option<bool>,
}
impl Metadata {
    pub(super) fn new(config: &VideoDecoderConfig) -> Self {
        let mut result = Self {
            aspect: config.displayAspectWidth.zip(config.displayAspectHeight),
            ..Default::default()
        };
        if let Some(c) = &config.colorSpace {
            result.primaries = c.primaries;
            result.transfer = c.transfer;
            result.matrix = c.matrix;
            result.full_range = c.fullRange;
        }
        result
    }
    fn color(self) -> VideoColorSpaceInit {
        let rgb = VideoColorSpace::srgb();
        VideoColorSpaceInit {
            primaries: self.primaries.or(rgb.primaries),
            transfer: self.transfer.or(rgb.transfer),
            matrix: self.matrix.or(rgb.matrix),
            fullRange: self.full_range.or(rgb.fullRange),
        }
    }

    // WebCodecs preserves the coded size and increases one display dimension
    // to meet the requested aspect ratio. Round only the adjusted dimension.
    fn display(self, coded: Rect) -> Fallible<Rect> {
        let Some((x, y)) = self.aspect else {
            return Ok(coded);
        };
        if x == 0 || y == 0 {
            return Err(invalid());
        }
        let (w, h) = (u64::from(coded.width), u64::from(coded.height));
        let (x, y) = (u64::from(x), u64::from(y));
        let (dw, dh) = if w * y < h * x {
            ((h * x + y / 2) / y, h)
        } else {
            (w, (w * y + x / 2) / x)
        };
        Rect::full(
            u32::try_from(dw).map_err(|_| invalid())?,
            u32::try_from(dh).map_err(|_| invalid())?,
        )
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}
impl Rect {
    fn full(width: u32, height: u32) -> Fallible<Self> {
        if !valid_size(width, height) {
            return Err(invalid());
        }
        Ok(Self {
            x: 0,
            y: 0,
            width,
            height,
        })
    }

    fn crop(self, rect: Option<&DOMRectInit>) -> Fallible<Self> {
        let Some(rect) = rect else {
            return Ok(self);
        };
        let values = [rect.x, rect.y, rect.width, rect.height];
        if values.iter().any(|x| !x.is_finite() || *x < 0.)
            || rect.x + rect.width > f64::from(self.width)
            || rect.y + rect.height > f64::from(self.height)
            || rect.width < 1.
            || rect.height < 1.
        {
            return Err(invalid());
        }
        Ok(Self {
            x: rect.x as u32,
            y: rect.y as u32,
            width: rect.width as u32,
            height: rect.height as u32,
        })
    }

    fn layout(&self, layout: Option<&[PlaneLayout]>) -> Fallible<Plane> {
        let row = self.width * 4;
        let (offset, stride) = match layout {
            None => (0, row),
            Some([plane]) if plane.stride >= row => (plane.offset, plane.stride),
            _ => return Err(invalid()),
        };
        let size = stride
            .checked_mul(self.height)
            .and_then(|n| offset.checked_add(n))
            .ok_or_else(invalid)?;
        Ok(Plane {
            offset,
            stride,
            size,
        })
    }
}

struct Plane {
    offset: u32,
    stride: u32,
    size: u32,
}

#[derive(Clone)]
struct Picture {
    coded: Rect,
    visible: Rect,
    display: Rect,
    format: Format,
    data: Arc<Storage>,
}

fn is_bgr(format: Format) -> bool {
    matches!(format, Format::BGRX | Format::BGRA)
}
fn opaque(format: Format) -> bool {
    matches!(format, Format::RGBX | Format::BGRX)
}

impl Picture {
    fn plan(&self, options: &VideoFrameCopyToOptions) -> Fallible<(Rect, Plane, Format)> {
        if options
            .colorSpace
            .is_some_and(|c| c != PredefinedColorSpace::Srgb)
        {
            return Err(Error::NotSupported(None));
        }
        let rect = if options.rect.is_some() {
            self.coded.crop(options.rect.as_ref())?
        } else {
            self.visible
        };
        let layout = rect.layout(options.layout.as_deref())?;
        Ok((rect, layout, options.format.unwrap_or(self.format)))
    }

    fn copy(&self, dst: &mut [u8], rect: Rect, plane: &Plane, format: Format) {
        let src = self.data.as_ref().as_ref();
        let row = rect.width as usize * 4;
        let swap = is_bgr(format) != is_bgr(self.format);
        let force_alpha = opaque(format) || opaque(self.format);
        for y in 0..rect.height {
            let start = ((rect.y + y) * self.coded.width + rect.x) as usize * 4;
            let offset = (plane.offset + y * plane.stride) as usize;
            let output = &mut dst[offset..offset + row];
            output.copy_from_slice(&src[start..start + row]);
            if swap || force_alpha {
                for px in output.chunks_exact_mut(4) {
                    if swap {
                        px.swap(0, 2);
                    }
                    if force_alpha {
                        px[3] = 255;
                    }
                }
            }
        }
    }

    fn snapshot(&self) -> Fallible<Snapshot> {
        let plane = self.visible.layout(None)?;
        let mut bytes = vec![0; plane.size as usize];
        self.copy(&mut bytes, self.visible, &plane, Format::RGBA);
        let alpha_mode = if opaque(self.format) {
            SnapshotAlphaMode::Opaque
        } else {
            SnapshotAlphaMode::Transparent {
                premultiplied: false,
            }
        };
        let size = Size2D::new(self.visible.width, self.visible.height);
        let snapshot = Snapshot::from_vec(size, SnapshotPixelFormat::RGBA, alpha_mode, bytes);
        if size == Size2D::new(self.display.width, self.display.height) {
            return Ok(snapshot);
        }
        let options = ImageBitmapOptions {
            resizeWidth: Some(self.display.width),
            resizeHeight: Some(self.display.height),
            ..Default::default()
        };
        ImageBitmap::crop_and_transform_bitmap_data(snapshot, 0, 0, None, None, &options)
            .ok_or(Error::InvalidState(None))
    }
}

#[dom_struct]
pub(crate) struct VideoFrame {
    reflector_: Reflector,
    #[no_trace]
    #[ignore_malloc_size_of = "Shared storage is charged once by the codec backend"]
    picture: RefCell<Option<Picture>>,
    timestamp: i64,
    duration: Option<u64>,
    color_space: Dom<VideoColorSpace>,
}

impl VideoFrame {
    fn with_picture(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        picture: Picture,
        timing: Timing,
        color_space: &VideoColorSpace,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                picture: RefCell::new(Some(picture)),
                timestamp: timing.timestamp,
                duration: timing.duration,
                color_space: Dom::from_ref(color_space),
            }),
            global,
            proto,
        )
    }

    pub(super) fn decoded(
        cx: &mut JSContext,
        global: &GlobalScope,
        frame: Frame,
        metadata: Metadata,
    ) -> Fallible<DomRoot<Self>> {
        let coded = Rect::full(frame.width, frame.height)?;
        let color_space = VideoColorSpace::Constructor(cx, global, None, &metadata.color());
        let picture = Picture {
            coded,
            visible: coded,
            display: metadata.display(coded)?,
            format: Format::RGBA,
            data: frame.data,
        };
        Ok(Self::with_picture(
            cx,
            global,
            None,
            picture,
            frame.timing,
            &color_space,
        ))
    }

    fn picture(&self) -> Fallible<Picture> {
        self.picture
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))
    }

    pub(crate) fn snapshot(&self) -> Fallible<Snapshot> {
        self.picture()?.snapshot()
    }

    fn rect(&self, cx: &mut JSContext, rect: Rect) -> DomRoot<DOMRectReadOnly> {
        DOMRectReadOnly::new(
            cx,
            &self.global(),
            None,
            f64::from(rect.x),
            f64::from(rect.y),
            f64::from(rect.width),
            f64::from(rect.height),
        )
    }
}

impl VideoFrameMethods<crate::DomTypeHolder> for VideoFrame {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        data: BufferSource,
        init: &VideoFrameBufferInit,
    ) -> Fallible<DomRoot<Self>> {
        let coded = Rect::full(init.codedWidth, init.codedHeight)?;
        let visible = coded.crop(init.visibleRect.as_ref())?;
        let display = match (init.displayWidth, init.displayHeight) {
            (Some(w), Some(h)) => Rect::full(w, h)?,
            (None, None) => visible,
            _ => return Err(invalid()),
        };
        let layout = coded.layout(init.layout.as_deref())?;
        let bytes = super::read(&data, cx.no_gc())?;
        if bytes.len() < layout.size as usize {
            return Err(invalid());
        }
        let row = coded.width as usize * 4;
        let mut storage = Storage::zeroed(row * coded.height as usize).ok_or_else(super::quota)?;
        for (i, dst) in storage.bytes_mut().chunks_exact_mut(row).enumerate() {
            let start = layout.offset as usize + i * layout.stride as usize;
            dst.copy_from_slice(&bytes[start..start + row]);
        }
        super::transfer(cx, &init.transfer)?;
        let defaults = VideoColorSpace::srgb();
        let color_space = VideoColorSpace::Constructor(
            cx,
            global,
            None,
            init.colorSpace.as_ref().unwrap_or(&defaults),
        );
        let picture = Picture {
            coded,
            visible,
            display,
            format: init.format,
            data: Arc::new(storage),
        };
        let timing = Timing {
            timestamp: init.timestamp,
            duration: init.duration,
        };
        Ok(Self::with_picture(
            cx,
            global,
            proto,
            picture,
            timing,
            &color_space,
        ))
    }

    fn GetFormat(&self) -> Option<Format> {
        self.picture.borrow().as_ref().map(|p| p.format)
    }
    fn CodedWidth(&self) -> u32 {
        self.picture.borrow().as_ref().map_or(0, |p| p.coded.width)
    }
    fn CodedHeight(&self) -> u32 {
        self.picture.borrow().as_ref().map_or(0, |p| p.coded.height)
    }
    fn GetCodedRect(&self, cx: &mut JSContext) -> Option<DomRoot<DOMRectReadOnly>> {
        Some(self.rect(cx, self.picture().ok()?.coded))
    }
    fn GetVisibleRect(&self, cx: &mut JSContext) -> Option<DomRoot<DOMRectReadOnly>> {
        Some(self.rect(cx, self.picture().ok()?.visible))
    }
    fn DisplayWidth(&self) -> u32 {
        self.picture
            .borrow()
            .as_ref()
            .map_or(0, |p| p.display.width)
    }
    fn DisplayHeight(&self) -> u32 {
        self.picture
            .borrow()
            .as_ref()
            .map_or(0, |p| p.display.height)
    }
    fn GetDuration(&self) -> Option<u64> {
        self.duration
    }
    fn Timestamp(&self) -> i64 {
        self.timestamp
    }
    fn ColorSpace(&self, cx: &mut JSContext) -> DomRoot<VideoColorSpace> {
        if self.picture.borrow().is_none() {
            return VideoColorSpace::Constructor(cx, &self.global(), None, &Default::default());
        }
        DomRoot::from_ref(&self.color_space)
    }
    fn AllocationSize(&self, options: &VideoFrameCopyToOptions) -> Fallible<u32> {
        Ok(self.picture()?.plan(options)?.1.size)
    }
    fn CopyTo(
        &self,
        realm: &mut CurrentRealm,
        mut destination: BufferSource,
        options: &VideoFrameCopyToOptions,
    ) -> RootedPromise {
        let promise = Promise::new_in_realm(realm);
        let result = (|| {
            let picture = self.picture()?;
            let (rect, plane, format) = picture.plan(options)?;
            let dst = super::write(&mut destination, realm.no_gc(), plane.size as usize)?;
            picture.copy(dst, rect, &plane, format);
            Ok(vec![PlaneLayout {
                offset: plane.offset,
                stride: plane.stride,
            }])
        })();
        match result {
            Ok(layout) => promise.resolve_native(realm, &layout),
            Err(error) => promise.reject_error(realm, error),
        }
        promise
    }
    fn Clone(&self, cx: &mut JSContext) -> Fallible<DomRoot<Self>> {
        let timing = Timing {
            timestamp: self.timestamp,
            duration: self.duration,
        };
        Ok(Self::with_picture(
            cx,
            &self.global(),
            None,
            self.picture()?,
            timing,
            &self.color_space,
        ))
    }
    fn Close(&self) {
        self.picture.take();
    }
}
