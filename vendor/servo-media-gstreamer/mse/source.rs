/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! URI handler used only by the native player. The fixed URI has no data or
//! user token in it. The player binds its own session during source-setup.

use super::Error;
use gst::{glib, prelude::*, subclass::prelude::*};
use gstreamer as gst;
use gstreamer_app as gst_app;
use std::sync::LazyLock;
mod imp {
    use super::*;
    #[derive(Default)]
    pub struct Source {
        pub(super) last_seek: std::sync::Mutex<Option<gst::Seqnum>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Source {
        const NAME: &'static str = "RubMseSrc";
        type Type = super::Source;
        type ParentType = gst::Bin;
        type Interfaces = (gst::URIHandler,);
    }
    impl ObjectImpl for Source {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_element_flags(gst::ElementFlags::SOURCE);
        }
    }
    impl GstObjectImpl for Source {}
    impl BinImpl for Source {}
    impl ElementImpl for Source {
        fn send_event(&self, event: gst::Event) -> bool {
            if event.type_() == gst::EventType::Seek {
                return self.obj().forward_seek(event);
            }
            self.parent_send_event(event)
        }
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static M: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "Media Source",
                    "Source/Bin",
                    "Read coded media frames",
                    "RUB",
                )
            });
            Some(&M)
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static P: LazyLock<[gst::PadTemplate; 1]> = LazyLock::new(|| {
                [gst::PadTemplate::new(
                    "src_%u",
                    gst::PadDirection::Src,
                    gst::PadPresence::Sometimes,
                    &gst::Caps::new_any(),
                )
                .unwrap()]
            });
            P.as_slice()
        }
    }
    impl URIHandlerImpl for Source {
        const URI_TYPE: gst::URIType = gst::URIType::Src;
        fn protocols() -> &'static [&'static str] {
            &["rubmse"]
        }
        fn uri(&self) -> Option<String> {
            Some("rubmse://stream".into())
        }
        fn set_uri(&self, uri: &str) -> Result<(), glib::Error> {
            if uri == "rubmse://stream" {
                Ok(())
            } else {
                Err(glib::Error::new(
                    gst::URIError::BadUri,
                    "Invalid media source URI",
                ))
            }
        }
    }
}
glib::wrapper! {
 pub struct Source(ObjectSubclass<imp::Source>) @extends gst::Bin, gst::Element, gst::Object, @implements gst::URIHandler;
}
pub(super) fn register() -> Result<(), Error> {
    static REGISTERED: LazyLock<bool> = LazyLock::new(|| {
        gst::Element::register(None, "rubmsesrc", gst::Rank::NONE, Source::static_type()).is_ok()
    });
    if *REGISTERED {
        Ok(())
    } else {
        Err(Error::NotSupported)
    }
}
impl Source {
    // Playbin may send an upstream seek on just one stream. Forward it
    // exactly once to each elementary stream to preserve A/V synchrony.
    fn forward_seek(&self, event: gst::Event) -> bool {
        if self.imp().last_seek.lock().unwrap().replace(event.seqnum()) == Some(event.seqnum()) {
            return true;
        }
        let mut result = true;
        for child in self.children() {
            result &= child.send_event(event.clone());
        }
        result
    }
    pub fn add_track(
        &self,
        n: usize,
        app: &gst_app::AppSrc,
        group: gst::GroupId,
    ) -> Result<(), Error> {
        self.add(app).map_err(|_| Error::Decode)?;
        let target = app.static_pad("src").ok_or(Error::Decode)?;
        target.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(event) = info.event_mut()
                && event.type_() == gst::EventType::StreamStart
                && let gst::EventViewMut::StreamStart(start) = event.make_mut().view_mut()
            {
                start.set_group_id(group);
            }
            gst::PadProbeReturn::Ok
        });
        let pad = gst::GhostPad::builder_with_target(&target)
            .map_err(|_| Error::Decode)?
            .name(format!("src_{n}"))
            .event_function(|pad, parent, event| {
                if event.type_() == gst::EventType::Seek {
                    return parent
                        .and_then(|p| p.downcast_ref::<Source>())
                        .is_some_and(|s| s.forward_seek(event));
                }
                gst::Pad::event_default(pad, parent, event)
            })
            .build();
        pad.set_active(true).map_err(|_| Error::Decode)?;
        self.add_pad(&pad).map_err(|_| Error::Decode)?;
        Ok(())
    }
}
