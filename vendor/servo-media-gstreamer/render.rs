/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::sync::{Arc, Mutex};

use crate::frame_cache::FrameCache;

use glib::prelude::*;
use gstreamer_video::prelude::*;
use malloc_size_of_derive::MallocSizeOf;
use servo_media_gstreamer_render::Render;
use servo_media_player::PlayerError;
use servo_media_player::context::PlayerGLContext;
use servo_media_player::video::{Buffer, VideoFrame, VideoFrameData};

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod platform {
    extern crate servo_media_gstreamer_render_unix;
    pub use self::servo_media_gstreamer_render_unix::RenderUnix as Render;
    use super::*;

    pub fn create_render(gl_context: Box<dyn PlayerGLContext>) -> Option<Render> {
        Render::new(gl_context)
    }
}

#[cfg(target_os = "android")]
mod platform {
    extern crate servo_media_gstreamer_render_android;
    pub use self::servo_media_gstreamer_render_android::RenderAndroid as Render;
    use super::*;

    pub fn create_render(gl_context: Box<dyn PlayerGLContext>) -> Option<Render> {
        Render::new(gl_context)
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "android",
)))]
mod platform {
    use servo_media_gstreamer_render::Render as RenderTrait;
    use servo_media_player::PlayerError;
    use servo_media_player::context::PlayerGLContext;
    use servo_media_player::video::VideoFrame;

    pub struct RenderDummy();
    pub type Render = RenderDummy;

    pub fn create_render(_: Box<dyn PlayerGLContext>) -> Option<RenderDummy> {
        None
    }

    impl RenderTrait for RenderDummy {
        fn is_gl(&self) -> bool {
            false
        }

        fn build_frame(&self, _: gstreamer::Sample) -> Option<VideoFrame> {
            None
        }

        fn build_video_sink(
            &self,
            _: &gstreamer::Element,
            _: &gstreamer::Element,
        ) -> Result<(), PlayerError> {
            Err(PlayerError::Backend(
                "Not available videosink decorator".to_owned(),
            ))
        }
    }
}

#[derive(MallocSizeOf)]
struct GStreamerBuffer {
    #[ignore_malloc_size_of = "Shared with the player"]
    cache: Arc<Mutex<FrameCache>>,
    #[ignore_malloc_size_of = "External Type"]
    frame: gstreamer_video::VideoFrame<gstreamer_video::video_frame::Readable>,
}

impl Buffer for GStreamerBuffer {
    fn to_vec(&self) -> Option<VideoFrameData> {
        use gstreamer_video::VideoFormat;
        match self.frame.format() {
            VideoFormat::I420 | VideoFormat::Nv12 | VideoFormat::I42010le | VideoFormat::P01010le => {
                let recycled = self.cache.lock().unwrap().take();
                let bytes = Arc::new(crate::color::to_bgra(&self.frame, recycled)?);
                self.cache.lock().unwrap().remember(&bytes);
                return Some(VideoFrameData::Raw(bytes));
            },
            VideoFormat::Bgra => self.cache.lock().unwrap().clear(),
            _ => return None,
        }
        // Mapped VideoMeta may align rows more than the caps (e.g. VideoToolbox).
        let row_bytes = (self.frame.width() as usize).checked_mul(4)?;
        let height = self.frame.height() as usize;
        let stride = usize::try_from(*self.frame.plane_stride().first()?).ok()?;
        if row_bytes == 0 || stride < row_bytes {
            return None;
        }
        let data = self.frame.plane_data(0).ok()?.get(..stride.checked_mul(height)?)?;
        if stride == row_bytes {
            return Some(VideoFrameData::Raw(Arc::new(data.to_vec())));
        }
        let mut packed = Vec::with_capacity(row_bytes * height);
        for row in data.chunks_exact(stride) {
            packed.extend_from_slice(&row[..row_bytes]);
        }
        Some(VideoFrameData::Raw(Arc::new(packed)))
    }
}

#[derive(MallocSizeOf)]
pub struct GStreamerRender {
    #[ignore_malloc_size_of = "External Type"]
    render: Option<platform::Render>,
}

impl GStreamerRender {
    pub fn new(gl_context: Box<dyn PlayerGLContext>) -> Self {
        GStreamerRender {
            render: platform::create_render(gl_context),
        }
    }

    pub fn is_gl(&self) -> bool {
        if let Some(render) = self.render.as_ref() {
            render.is_gl()
        } else {
            false
        }
    }

    pub(super) fn get_frame_from_sample(
        &self,
        sample: gstreamer::Sample,
        cache: &Arc<Mutex<FrameCache>>,
    ) -> Option<VideoFrame> {
        if let Some(render) = self.render.as_ref() {
            render.build_frame(sample)
        } else {
            let buffer = sample.buffer_owned()?;
            let caps = sample.caps()?;
            let info = gstreamer_video::VideoInfo::from_caps(caps).ok()?;
            let frame = gstreamer_video::VideoFrame::from_buffer_readable(buffer, &info).ok()?;
            VideoFrame::new(
                info.width() as i32,
                info.height() as i32,
                Arc::new(GStreamerBuffer { frame, cache: cache.clone() }),
            )
        }
    }

    pub fn setup_video_sink(
        &self,
        pipeline: &gstreamer::Element,
    ) -> Result<gstreamer_app::AppSink, PlayerError> {
        let appsink = gstreamer::ElementFactory::make("appsink")
            .build()
            .map_err(|error| PlayerError::Backend(format!("appsink creation failed: {error:?}")))?
            .downcast::<gstreamer_app::AppSink>()
            .unwrap();

        // The consumer pulls synchronously in each sample callback. Frame
        // readback and redraw use Servo's current frame, never BaseSink's
        // last-sample property. Bound the sink and let GStreamer discard
        // outdated frames before a full BGRA copy and WebRender upload.
        appsink.set_enable_last_sample(false);
        appsink.set_max_buffers(2);
        appsink.set_qos(true);
        appsink.set_max_lateness(50_000_000); // nanoseconds

        if let Some(render) = self.render.as_ref() {
            render.build_video_sink(appsink.upcast_ref::<gstreamer::Element>(), pipeline)?
        } else {
            let caps = gstreamer::Caps::builder("video/x-raw")
                .field("format", gstreamer::List::new(["BGRA", "I420", "NV12", "I420_10LE", "P010_10LE"]))
                .field("pixel-aspect-ratio", gstreamer::Fraction::from((1, 1)))
                .build();

            appsink.set_caps(Some(&caps));
            pipeline.set_property("video-sink", &appsink);
        };

        Ok(appsink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(width: u32, height: u32, stride: usize) -> gstreamer::Sample {
        let row_bytes = width as usize * 4; // BGRA => 4
        let mut data = vec![0xEE_u8; stride * height as usize];
        for (y, row) in data.chunks_exact_mut(stride).enumerate() {
            row[..row_bytes].fill(y as u8 + 1);
        }
        let mut buffer = gstreamer::Buffer::from_mut_slice(data);
        gstreamer_video::VideoMeta::add_full(
            buffer.get_mut().unwrap(),
            gstreamer_video::VideoFrameFlags::empty(),
            gstreamer_video::VideoFormat::Bgra,
            width,
            height,
            &[0],
            &[stride as i32],
        )
        .unwrap();
        let caps =
            gstreamer_video::VideoInfo::builder(gstreamer_video::VideoFormat::Bgra, width, height)
                .build()
                .unwrap()
                .to_caps()
                .unwrap();
        gstreamer::Sample::builder()
            .buffer(&buffer)
            .caps(&caps)
            .build()
    }

    fn frame_data(width: u32, height: u32, stride: usize) -> Arc<Vec<u8>> {
        gstreamer::init().unwrap();
        let render = GStreamerRender { render: None };
        render
            .get_frame_from_sample(sample(width, height, stride), &Default::default())
            .unwrap()
            .get_data()
    }

    #[test]
    fn video_sink_bounds_late_work_and_preserves_the_playback_clock() {
        gstreamer::init().unwrap();
        let pipeline = gstreamer::ElementFactory::make("playbin3").build().unwrap();
        let render = GStreamerRender { render: None };
        let sink = render.setup_video_sink(&pipeline).unwrap();
        assert!(!sink.enables_last_sample());
        assert!(sink.is_qos());
        assert!(sink.is_sync());
        assert_eq!(sink.max_buffers(), 2);
        assert_eq!(sink.max_lateness(), 50_000_000);
    }

    // VideoToolbox aligns rows to 32 bytes, so 854 BGRA pixels end up as 3424 bytes instead of 3416.
    #[test]
    fn padded_rows_are_packed() {
        let data = frame_data(854, 4, 3424);
        assert_eq!(data.len(), 3416 * 4);
        for (y, row) in data.chunks_exact(3416).enumerate() {
            assert!(row.iter().all(|byte| *byte == y as u8 + 1), "row {y}");
        }
    }

    // Normal case with no padding, ensure it does not break.
    #[test]
    fn packed_rows_are_unchanged() {
        let data = frame_data(854, 4, 3416);
        assert_eq!(data.len(), 3416 * 4);
        for (y, row) in data.chunks_exact(3416).enumerate() {
            assert!(row.iter().all(|byte| *byte == y as u8 + 1), "row {y}");
        }
    }
}
