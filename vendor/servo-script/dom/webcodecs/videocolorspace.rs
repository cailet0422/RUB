/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::{Reflector, reflect_dom_object_with_proto};
use script_bindings::root::DomRoot;

use crate::dom::bindings::codegen::Bindings::WebCodecsBinding::{
    VideoColorPrimaries, VideoColorSpaceInit, VideoColorSpaceMethods, VideoMatrixCoefficients,
    VideoTransferCharacteristics,
};
use crate::dom::globalscope::GlobalScope;

#[dom_struct]
pub(crate) struct VideoColorSpace {
    reflector_: Reflector,
    primaries: Option<VideoColorPrimaries>,
    transfer: Option<VideoTransferCharacteristics>,
    matrix: Option<VideoMatrixCoefficients>,
    full_range: Option<bool>,
}

impl VideoColorSpace {
    pub(super) fn srgb() -> VideoColorSpaceInit {
        VideoColorSpaceInit {
            primaries: Some(VideoColorPrimaries::Bt709),
            transfer: Some(VideoTransferCharacteristics::Iec61966_2_1),
            matrix: Some(VideoMatrixCoefficients::Rgb),
            fullRange: Some(true),
        }
    }
}

impl VideoColorSpaceMethods<crate::DomTypeHolder> for VideoColorSpace {
    fn Constructor(
        cx: &mut JSContext,
        global: &GlobalScope,
        proto: Option<HandleObject>,
        init: &VideoColorSpaceInit,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                reflector_: Reflector::new(),
                primaries: init.primaries,
                transfer: init.transfer,
                matrix: init.matrix,
                full_range: init.fullRange,
            }),
            global,
            proto,
        )
    }
    fn GetPrimaries(&self) -> Option<VideoColorPrimaries> {
        self.primaries
    }
    fn GetTransfer(&self) -> Option<VideoTransferCharacteristics> {
        self.transfer
    }
    fn GetMatrix(&self) -> Option<VideoMatrixCoefficients> {
        self.matrix
    }
    fn GetFullRange(&self) -> Option<bool> {
        self.full_range
    }
    fn ToJSON(&self) -> VideoColorSpaceInit {
        VideoColorSpaceInit {
            primaries: self.primaries,
            transfer: self.transfer,
            matrix: self.matrix,
            fullRange: self.full_range,
        }
    }
}
