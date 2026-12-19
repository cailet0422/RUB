/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::reflect_dom_object;

use super::queue_event;
use super::sourcebuffer::SourceBuffer;
use crate::dom::bindings::codegen::Bindings::SourceBufferListBinding::SourceBufferListMethods;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::eventtarget::EventTarget;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct SourceBufferList {
    eventtarget: EventTarget,
    buffers: DomRefCell<Vec<Dom<SourceBuffer>>>,
}

impl SourceBufferList {
    pub(super) fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                buffers: Default::default(),
            }),
            window,
        )
    }

    pub(super) fn contains(&self, buffer: &SourceBuffer) -> bool {
        self.buffers.borrow().iter().any(|b| &**b == buffer)
    }

    pub(super) fn updating(&self) -> bool {
        use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::SourceBufferMethods;
        self.buffers.borrow().iter().any(|b| b.Updating())
    }

    pub(super) fn add(&self, buffer: &SourceBuffer) {
        self.buffers.borrow_mut().push(Dom::from_ref(buffer));
        queue_event(&self.eventtarget, "addsourcebuffer");
    }

    pub(super) fn remove(&self, buffer: &SourceBuffer) {
        if self.contains(buffer) {
            self.buffers.borrow_mut().retain(|b| &**b != buffer);
            queue_event(&self.eventtarget, "removesourcebuffer");
        }
    }

    pub(super) fn clear(&self, cancel: bool) {
        let mut buffers = self.buffers.borrow_mut();
        if buffers.is_empty() {
            return;
        }
        if cancel {
            for buffer in buffers.iter() {
                buffer.cancel();
            }
        }
        buffers.clear();
        queue_event(&self.eventtarget, "removesourcebuffer");
    }
}

impl SourceBufferListMethods<crate::DomTypeHolder> for SourceBufferList {
    fn Length(&self) -> u32 {
        self.buffers.borrow().len() as u32
    }
    fn IndexedGetter(&self, index: u32) -> Option<DomRoot<SourceBuffer>> {
        self.buffers
            .borrow()
            .get(index as usize)
            .map(|b| DomRoot::from_ref(&**b))
    }
    event_handler!(addsourcebuffer, GetOnaddsourcebuffer, SetOnaddsourcebuffer);
    event_handler!(
        removesourcebuffer,
        GetOnremovesourcebuffer,
        SetOnremovesourcebuffer
    );
}
