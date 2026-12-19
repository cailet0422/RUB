/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::sync::Arc;

use malloc_size_of::MallocSizeOf;
use malloc_size_of_derive::MallocSizeOf;

#[derive(Clone, MallocSizeOf)]
pub enum VideoFrameData {
    Raw(#[conditional_malloc_size_of] Arc<Vec<u8>>),
    Texture(u32),
    OESTexture(u32),
}

pub trait Buffer: Send + Sync + MallocSizeOf {
    fn to_vec(&self) -> Option<VideoFrameData>;
}

#[derive(Clone, MallocSizeOf)]
pub struct VideoFrame {
    width: i32,
    height: i32,
    data: VideoFrameData,
    #[ignore_malloc_size_of = "Difficult"]
    _texture_owner: Option<Arc<dyn Buffer>>,
}

impl VideoFrame {
    pub fn new(width: i32, height: i32, buffer: Arc<dyn Buffer>) -> Option<Self> {
        let data = buffer.to_vec()?;
        // Raw bytes already own their storage. Return the mapped decoder
        // surface to its pool now, even if the page keeps the frame paused.
        // Texture IDs are valid only while their owner is alive.
        let texture_owner = match &data {
            VideoFrameData::Raw(_) => None,
            VideoFrameData::Texture(_) | VideoFrameData::OESTexture(_) => Some(buffer),
        };
        Some(VideoFrame {
            width,
            height,
            data,
            _texture_owner: texture_owner,
        })
    }

    pub fn get_width(&self) -> i32 {
        self.width
    }

    pub fn get_height(&self) -> i32 {
        self.height
    }

    pub fn get_data(&self) -> Arc<Vec<u8>> {
        match self.data {
            VideoFrameData::Raw(ref data) => data.clone(),
            _ => unreachable!("invalid raw data request for texture frame"),
        }
    }

    pub fn get_texture_id(&self) -> u32 {
        match self.data {
            VideoFrameData::Texture(data) | VideoFrameData::OESTexture(data) => data,
            _ => unreachable!("invalid texture id request for raw data frame"),
        }
    }

    pub fn is_gl_texture(&self) -> bool {
        matches!(
            self.data,
            VideoFrameData::Texture(_) | VideoFrameData::OESTexture(_)
        )
    }

    pub fn is_external_oes(&self) -> bool {
        matches!(self.data, VideoFrameData::OESTexture(_))
    }
}

pub trait VideoFrameRenderer: Send + MallocSizeOf + 'static {
    fn render(&mut self, frame: VideoFrame);
}

#[cfg(test)]
mod frame_ownership {
    use super::*;

    #[derive(MallocSizeOf)]
    struct Sample(VideoFrameData);

    impl Buffer for Sample {
        fn to_vec(&self) -> Option<VideoFrameData> {
            Some(self.0.clone())
        }
    }

    #[test]
    fn copied_pixels_outlive_the_source_surface() {
        let source = Arc::new(Sample(VideoFrameData::Raw(Arc::new(vec![1, 2, 3, 255]))));
        let observer = Arc::downgrade(&source);
        let frame = VideoFrame::new(1, 1, source).unwrap();
        assert!(observer.upgrade().is_none());
        assert_eq!(frame.get_data().as_slice(), &[1, 2, 3, 255]);
    }

    #[test]
    fn textures_pin_their_source_until_the_last_reader_leaves() {
        for data in [VideoFrameData::Texture(9), VideoFrameData::OESTexture(9)] {
            let source = Arc::new(Sample(data));
            let observer = Arc::downgrade(&source);
            let frame = VideoFrame::new(1, 1, source).unwrap();
            let reader = frame.clone();
            drop(frame);
            assert!(observer.upgrade().is_some());
            assert_eq!(reader.get_texture_id(), 9);
            drop(reader);
            assert!(observer.upgrade().is_none());
        }
    }
}
