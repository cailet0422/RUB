/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Hand a trusted, non-network hyperlink activation directly to the embedder.
//! No JavaScript bridge, filesystem path, network request or IPC serialization.

use std::sync::OnceLock;

use html5ever::local_name;
use net_traits::blob_url_store::UrlWithBlobClaim;
use servo_base::id::WebViewId;
use servo_url::ServoUrl;

use crate::dom::bindings::codegen::Bindings::DocumentBinding::DocumentMethods;
use crate::dom::bindings::codegen::Bindings::EventBinding::EventMethods;
use crate::dom::bindings::codegen::Bindings::MouseEventBinding::MouseEventMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::element::Element;
use crate::dom::event::Event;
use crate::dom::mouseevent::MouseEvent;
use crate::dom::node::NodeTraits;

const MAX_DATA_URL: usize = 16 * 1024 * 1024;
const MAX_PAGE_URL: usize = 16 * 1024;

pub struct LinkDownload {
    pub view: WebViewId,
    pub page: ServoUrl,
    pub name: String,
    pub source: Source,
}

pub enum Source {
    Data(Data),
    Blob(UrlWithBlobClaim),
    Rejected,
}

pub struct Data(ServoUrl);

impl Data {
    /// Decode on the file worker. Percent escapes and base64 only shrink the
    /// input. The data URL decoder excludes fragments in both encodings.
    pub fn decode(self) -> Option<Vec<u8>> {
        let raw = self.0.as_str();
        if raw.find(',')? > 4096 {
            return None;
        }
        let data = data_url::DataUrl::process(raw).ok()?;
        data.decode_to_vec().ok().map(|(bytes, _)| bytes)
    }
}

type Receiver = Box<dyn Fn(LinkDownload) + Send + Sync>;
static RECEIVE: OnceLock<Receiver> = OnceLock::new();

pub fn set_receiver(callback: impl Fn(LinkDownload) + Send + Sync + 'static) {
    assert!(
        RECEIVE.set(Box::new(callback)).is_ok(),
        "duplicate link download receiver"
    );
}

pub(crate) fn offer(element: &Element, event: &Event, url: &UrlWithBlobClaim) {
    let Some(receive) = RECEIVE.get() else { return };
    let Some(mouse) = event.downcast::<MouseEvent>() else {
        return;
    };
    if !event.IsTrusted()
        || event.DefaultPrevented()
        || event.type_() != atom!("click")
        || mouse.Button() != 0
        || mouse.CtrlKey()
        || mouse.MetaKey()
        || mouse.ShiftKey()
        || mouse.AltKey()
        || event.global() != element.owner_global()
    {
        return;
    }

    let document = element.owner_document();
    let window = document.window();
    let page = document.url();
    if !window.is_top_level()
        || !window.is_alive()
        || !window.has_transient_activation()
        || !document.is_fully_active()
        || document.Hidden()
        || !document.HasFocus()
        || !matches!(page.scheme(), "http" | "https")
        || page.as_str().len() > MAX_PAGE_URL
        || document.origin().immutable() != &page.origin()
    {
        return;
    }

    // Borrow the existing DOM attribute, bounding even the filename before
    // making a copy. Never truncate an arbitrary extension into another one.
    let Some(attribute) = element.get_attribute_string_ref(&local_name!("download")) else {
        return;
    };
    let attr = attribute.as_attr_ref();
    let value = attr.value();
    let name = if value.len() <= 1024 {
        value.to_string()
    } else {
        String::new()
    };
    let source = match url.scheme() {
        "data" if url.as_str().len() <= MAX_DATA_URL => Source::Data(Data(url.url())),
        "blob"
            if url.as_str().len() <= 2048
                && url.url().origin() == page.origin()
                && url
                    .token()
                    .is_some_and(|claim| claim.origin == page.origin()) =>
        {
            Source::Blob(url.clone())
        }
        _ => Source::Rejected,
    };
    window.consume_user_activation();
    receive(LinkDownload {
        view: window.webview_id(),
        page,
        name,
        source,
    });
}
