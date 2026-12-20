/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::rc::Rc;

use dom_struct::dom_struct;
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::DocumentBinding::DocumentMethods;
use script_bindings::error::{Error, Fallible};
use script_bindings::inheritance::Castable;
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_weak_referenceable_dom_object_with_proto;
use script_bindings::root::{Dom, DomRoot};
use script_bindings::str::DOMString;
use servo_arc::Arc;
use style::properties::{Importance, PropertyDeclarationBlock};

use crate::dom::NodeFlags;
use crate::dom::animationeffect::AnimationEffect;
use crate::dom::animationplaybackevent::{PlaybackKind, PlaybackRecord};
use crate::dom::bindings::codegen::Bindings::AnimationBinding::{
    AnimationMethods, AnimationPlayState, AnimationReplaceState,
};
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::element::Element;
use crate::dom::eventtarget::EventTarget;
use crate::dom::keyframeeffect::{ContainerSample, KeyframeEffect};
use crate::dom::node::{Node, NodeDamage};
use crate::dom::promise::{Promise, RootedPromise, TracedPromise};
use crate::dom::types::AnimationTimeline;
use crate::dom::window::Window;
use crate::realms::enter_auto_realm;
use crate::runtime::job_queue::MicrotaskRunnable;

pub(crate) enum SampleLayer {
    Constant(Arc<PropertyDeclarationBlock>),
    Container(ContainerSample),
}

/// The target keeps paused and filling effects alive, independently of JS
/// references. Layout can read the immutable result but never the DOM objects.
#[derive(Default, JSTraceable, MallocSizeOf)]
pub(crate) struct ScriptAnimations {
    pub(crate) entries: Vec<Dom<Animation>>,
    #[ignore_malloc_size_of = "shared with layout"]
    #[no_trace]
    pub(crate) rule: Option<Arc<PropertyDeclarationBlock>>,
    #[ignore_malloc_size_of = "shared immutable style input"]
    #[no_trace]
    pub(crate) layers: Option<Arc<Vec<SampleLayer>>>,
}

#[derive(Clone, Copy, PartialEq, JSTraceable, MallocSizeOf)]
enum PendingAction {
    Play,
    Pause,
}

/// <https://drafts.csswg.org/web-animations-1/#animation>
#[dom_struct]
pub(crate) struct Animation {
    event_target: EventTarget,
    composite_order: Cell<u64>,
    replace_state: Cell<AnimationReplaceState>,
    timeline: MutNullableDom<AnimationTimeline>,
    associated_effect: MutNullableDom<AnimationEffect>,
    id: DomRefCell<DOMString>,
    // The document timeline is expressed in seconds internally. The
    // animation API and all calculations below use milliseconds.
    start_time: Cell<Option<f64>>,
    hold_time: Cell<Option<f64>>,
    rate: Cell<f64>,
    pending: Cell<Option<PendingAction>>,
    ready: DomRefCell<Option<TracedPromise>>,
    finished: DomRefCell<Option<TracedPromise>>,
    finished_notified: Cell<bool>,
    deferred_finish: Cell<Option<u64>>,
    resolutions: DomRefCell<Vec<TracedPromise>>,
    scheduled_delivery: Cell<bool>,
    #[no_trace]
    #[ignore_malloc_size_of = "shared with the composited target rule"]
    sample: DomRefCell<Option<Arc<PropertyDeclarationBlock>>>,
    #[ignore_malloc_size_of = "shared with compiled keyframes"]
    #[no_trace]
    container_sample: DomRefCell<Option<ContainerSample>>,
}

// Order animation creation and deferred completion checks on the script
// thread. A seek from a canceled generation cannot settle a later playback.
pub(crate) fn next_serial() -> u64 {
    thread_local! {
        static NEXT: Cell<u64> = const { Cell::new(0) };
    }
    NEXT.with(|counter| counter.replace(counter.get().wrapping_add(1)))
}

#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
struct CheckFinished {
    animation: Dom<Animation>,
    serial: u64,
}

impl MicrotaskRunnable for CheckFinished {
    fn handler(&self, cx: &mut JSContext) {
        if self.animation.deferred_finish.get() != Some(self.serial) {
            return;
        }
        let mut realm = enter_auto_realm(cx, &*self.animation);
        self.animation.deferred_finish.set(None);
        self.animation.update_finished(realm.no_gc());
        self.animation.deliver(&mut realm);
    }
}

impl Animation {
    pub(crate) fn new_inherited() -> Self {
        Self {
            event_target: EventTarget::new_inherited(),
            composite_order: Cell::new(next_serial()),
            replace_state: Cell::new(AnimationReplaceState::Active),
            timeline: Default::default(),
            associated_effect: Default::default(),
            id: Default::default(),
            start_time: Cell::new(None),
            hold_time: Cell::new(None),
            rate: Cell::new(1.0),
            pending: Cell::new(None),
            ready: Default::default(),
            finished: Default::default(),
            finished_notified: Cell::new(false),
            deferred_finish: Cell::new(None),
            resolutions: Default::default(),
            scheduled_delivery: Cell::new(false),
            sample: Default::default(),
            container_sample: Default::default(),
        }
    }

    pub(crate) fn initialize_css(
        &self,
        no_gc: &NoGC,
        window: &Window,
        effect: &KeyframeEffect,
        timing: &crate::dom::cssplayback::CssTiming,
    ) {
        let timeline = window.document_unrooted(no_gc).Timeline();
        self.timeline.set(Some(timeline.upcast()));
        self.set_associated_effect(no_gc, Some(effect.upcast()));
        self.sync_css_timing(no_gc, timing, None);
    }

    pub(crate) fn sync_css_timing(
        &self,
        no_gc: &NoGC,
        timing: &crate::dom::cssplayback::CssTiming,
        frames: Option<Vec<style::animation::WebKeyframe>>,
    ) {
        if let Some(effect) = self.GetEffect() {
            effect.set_css_timing(timing);
            if let Some(frames) = frames
                && let Some(keyframes) = effect.downcast::<KeyframeEffect>()
            {
                keyframes.set_css_frames(frames);
            }
        }
        self.start_time.set(timing.start);
        self.hold_time.set(if timing.finished {
            Some(self.end())
        } else {
            timing.hold
        });
        self.update_finished(no_gc);
    }

    // The first play after leaving the CSS list assigns the animation its
    // global order. Cancel/play on an already free animation keeps that order.
    pub(crate) fn reset_css_order(&self) {
        self.composite_order.set(u64::MAX);
    }

    pub(crate) fn play_state(&self) -> AnimationPlayState {
        let unstarted = self.start_time.get().is_none();
        let pending_play = self.pending.get() == Some(PendingAction::Play);
        match self.local_time() {
            None if unstarted && !self.Pending() => AnimationPlayState::Idle,
            _ if self.pending.get() == Some(PendingAction::Pause)
                || (unstarted && !pending_play) =>
            {
                AnimationPlayState::Paused
            }
            Some(time) if self.finished_at(time) => AnimationPlayState::Finished,
            _ => AnimationPlayState::Running,
        }
    }

    pub(crate) fn css_relevant(&self) -> bool {
        self.GetEffect().is_some_and(|effect| {
            self.effect_current(self.local_time()) || effect.progress().is_some()
        })
    }

    pub(crate) fn for_pseudo(
        cx: &mut JSContext,
        root: &Node,
        subtree: bool,
        pseudo: style::selector_parser::PseudoElement,
    ) -> Vec<DomRoot<Self>> {
        let doc = root.owner_doc();
        if root.is_connected_with_browsing_context(cx.no_gc()) {
            doc.window()
                .reflow_for_non_flushing_update_the_rendering_queries(cx);
        }
        doc.animation_manager()
            .css
            .collect(cx, root, subtree, Some(pseudo))
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animatable-getanimations>
    /// The common single-element query needs just the target's existing
    /// stack. Subtree queries merge these stacks in global composite order.
    pub(crate) fn for_target(cx: &mut JSContext, root: &Node, subtree: bool) -> Vec<DomRoot<Self>> {
        let doc = root.owner_doc();
        if root.is_connected_with_browsing_context(cx.no_gc()) {
            doc.window()
                .reflow_for_non_flushing_update_the_rendering_queries(cx);
        }
        let mut result = doc.animation_manager().css.collect(cx, root, subtree, None);
        if subtree {
            let start = result.len();
            doc.animation_manager()
                .collect_targeted_effects(root, &mut result);
            result[start..].sort_unstable_by_key(|animation| animation.composite_order.get());
        } else if let Some(element) = root.downcast::<Element>() {
            let rare = element.rare_data();
            if let Some(stack) = rare.as_ref().and_then(|r| r.script_animations.as_ref()) {
                result.extend(stack.entries.iter().map(|a| DomRoot::from_ref(&**a)));
            }
        }
        result
    }

    pub(crate) fn target_element(&self) -> Option<DomRoot<Element>> {
        self.GetEffect()?.downcast::<KeyframeEffect>()?.target()
    }

    /// Accept functional pseudo-elements with identifier arguments, even
    /// when their effect type is not implemented by the style backend.
    pub(crate) fn valid_functional_pseudo(selector: &str) -> bool {
        use cssparser::Parser;
        let Some(function) = selector.strip_prefix("::") else {
            return false;
        };
        let mut parser = Parser::new(function);
        let Ok(name) = parser.expect_function().cloned() else {
            return false;
        };
        let part = name.eq_ignore_ascii_case("part");
        let transition = [
            "view-transition-group",
            "view-transition-image-pair",
            "view-transition-old",
            "view-transition-new",
        ]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s));
        if !part && !transition && !name.eq_ignore_ascii_case("highlight") {
            return false;
        }
        let args: Result<_, cssparser::ParseError<()>> = parser.parse_nested_block(|args| {
            if transition && args.try_parse(|p| p.expect_delim('*')).is_ok() {
                return Ok(());
            }
            args.expect_ident()?;
            if part {
                while !args.is_exhausted() {
                    args.expect_ident()?;
                }
            }
            Ok(())
        });
        args.is_ok() && parser.is_exhausted()
    }

    fn now(&self) -> Option<f64> {
        self.timeline.get().map(|t| t.current_time_ms())
    }

    pub(crate) fn local_time(&self) -> Option<f64> {
        self.hold_time.get().or_else(|| {
            let time = (self.now()? - self.start_time.get()?) * self.rate.get();
            time.is_finite().then_some(time)
        })
    }

    pub(crate) fn backwards(&self) -> bool {
        self.rate.get() < 0.0
    }

    fn end(&self) -> f64 {
        self.GetEffect().map_or(0.0, |effect| effect.end_time())
    }

    /// <https://drafts.csswg.org/web-animations-1/#current>
    /// A pending play or pause alone cannot make an effect current. At a
    /// zero rate only an in-effect sample keeps it relevant to its target.
    fn effect_current(&self, time: Option<f64>) -> bool {
        time.is_some_and(|t| self.rate.get() != 0.0 && !self.finished_at(t))
    }

    fn finished_at(&self, time: f64) -> bool {
        (self.rate.get() > 0.0 && time >= self.end()) || (self.backwards() && time <= 0.0)
    }

    fn boundary(&self) -> Fallible<f64> {
        if self.backwards() {
            let end = self.end();
            if !end.is_finite() {
                return Err(Error::InvalidState(None));
            }
            Ok(end)
        } else {
            Ok(0.0)
        }
    }

    fn seek(&self, time: f64, running: bool) {
        if running && let Some(now) = self.now() {
            if self.rate.get() != 0.0 {
                let start = now - time / self.rate.get();
                if start.is_finite() {
                    self.start_time.set(Some(start));
                    self.hold_time.set(None);
                    return;
                }
            } else {
                self.start_time.set(Some(now));
                self.hold_time.set(Some(time));
                return;
            }
        }
        self.start_time.set(None);
        self.hold_time.set(Some(time));
    }

    fn update_stack(&self, no_gc: &NoGC, target: &Element, remove: bool) {
        let node = target.upcast::<Node>();
        let mut data = target.ensure_rare_data(no_gc);
        let stack = data.script_animations.get_or_insert_with(Default::default);
        let register = |animation: &Animation, active| {
            node.owner_doc_unrooted(no_gc)
                .animation_manager()
                .set_targeted_effect(animation, active);
        };
        let remove = remove || self.ReplaceState() == AnimationReplaceState::Removed;
        match stack
            .entries
            .binary_search_by_key(&self.composite_order.get(), |entry| {
                entry.composite_order.get()
            }) {
            Ok(index) if remove => {
                stack.entries.remove(index);
                register(self, false);
            }
            Err(index) if !remove => {
                stack.entries.insert(index, Dom::from_ref(self));
                register(self, true);
            }
            _ => (),
        }
        if !remove
            && stack.entries.len() > 1
            && !self.Pending()
            && self.play_state() == AnimationPlayState::Finished
        {
            let doc = node.owner_doc_unrooted(no_gc);
            doc.animation_manager()
                .queue_replacement(doc.window(), target);
        }
        Self::compose_stack(no_gc, node, data);
    }

    /// <https://drafts.csswg.org/web-animations-1/#removing-replaced-animations>
    /// Walk in descending composite order after *all* timelines have advanced.
    /// Several newer effects can together replace the properties of one older
    /// effect. A persisted effect covers lower layers but is never removed.
    pub(crate) fn remove_replaced(no_gc: &NoGC, target: &Element) {
        let mut data = target.ensure_rare_data(no_gc);
        let Some(stack) = data.script_animations.as_mut() else {
            return;
        };
        if stack.entries.len() < 2 {
            return;
        }
        let mut covered = style::properties::PropertyDeclarationIdSet::default();
        let mut changed = false;
        for entry in stack.entries.iter().rev() {
            if entry.Pending()
                || entry.play_state() != AnimationPlayState::Finished
                || entry.timeline.get().is_none()
            {
                continue;
            }
            let sample = entry.sample.borrow();
            let Some(sample) = sample.as_ref() else {
                continue;
            };
            if entry.ReplaceState() == AnimationReplaceState::Active
                && sample
                    .declarations()
                    .iter()
                    .all(|decl| covered.contains(decl.id()))
            {
                changed = true;
                target
                    .upcast::<Node>()
                    .owner_doc_unrooted(no_gc)
                    .animation_manager()
                    .set_targeted_effect(entry, false);
                entry.replace_state.set(AnimationReplaceState::Removed);
                entry.queue_playback(no_gc, PlaybackKind::Remove);
            } else {
                for decl in sample.declarations() {
                    covered.insert(decl.id());
                }
            }
        }
        if changed {
            stack
                .entries
                .retain(|entry| entry.ReplaceState() != AnimationReplaceState::Removed);
            Self::compose_stack(no_gc, target.upcast(), data);
        }
    }

    fn compose_stack(
        no_gc: &NoGC,
        node: &Node,
        mut data: script_bindings::cell::RefMut<'_, Box<crate::dom::raredata::ElementRareData>>,
    ) {
        let Some(stack) = data.script_animations.as_mut() else {
            return;
        };
        // The common single-effect case shares the sample without copying
        // every property into a second declaration block on every frame.
        let next = match stack.entries.as_slice() {
            [] => None,
            [entry] => entry.sample.borrow().clone(),
            entries => {
                let mut block = PropertyDeclarationBlock::default();
                for entry in entries {
                    if let Some(sample) = entry.sample.borrow().as_ref() {
                        for decl in sample.declarations() {
                            block.push(decl.clone(), Importance::Normal);
                        }
                    }
                }
                (!block.is_empty()).then(|| Arc::new(block))
            }
        };
        // Preserve composite order if a container-dependent effect is
        // covered by a later static effect on the same element.
        let had_layers = stack.layers.is_some();
        stack.layers = stack
            .entries
            .iter()
            .any(|entry| entry.container_sample.borrow().is_some())
            .then(|| {
                Arc::new(
                    stack
                        .entries
                        .iter()
                        .filter_map(|entry| {
                            if let Some(sample) = entry.container_sample.borrow().as_ref() {
                                return Some(SampleLayer::Container(sample.clone()));
                            }
                            entry.sample.borrow().clone().map(SampleLayer::Constant)
                        })
                        .collect(),
                )
            });
        let changed = had_layers || stack.layers.is_some() || stack.rule != next;
        if changed {
            stack.rule = next;
        }
        if stack.entries.is_empty() {
            data.script_animations = None;
        }
        drop(data);
        if changed {
            node.set_flag(NodeFlags::HAS_EVER_ANIMATED, true);
            node.dirty(no_gc, NodeDamage::Style);
        }
    }

    pub(crate) fn remove_sample(&self, no_gc: &NoGC) {
        if let Some(playback) = self.css_playback() {
            playback.apply(no_gc, None, None);
        }
        if let Some(effect) = self.GetEffect()
            && let Some(keyframes) = effect.downcast::<KeyframeEffect>()
            && let Some(target) = keyframes.target()
        {
            self.update_stack(no_gc, &target, true);
        }
        self.sample.borrow_mut().take();
        self.container_sample.borrow_mut().take();
    }

    /// Run on the script thread before the frame's style update. No
    /// layout flush or JavaScript callback is needed when sampling a frame.
    pub(crate) fn tick(&self, no_gc: &NoGC) -> bool {
        if let Some(action) = self.pending.get() {
            if self.now().is_none() {
                return false;
            }
            self.seek(
                self.local_time().unwrap_or(0.0),
                action == PendingAction::Play,
            );
            self.complete_pending();
        }
        self.sample_effect(no_gc, true)
    }

    fn schedule(&self, action: PendingAction, hold: f64) {
        if self.composite_order.get() == u64::MAX {
            self.composite_order.set(next_serial());
        }
        // The hold value is immediately visible. Resolve the start time
        // only against the first frame ready to display the new effect.
        self.seek(hold, false);
        // Replacing an outstanding play/pause reuses the pending ready
        // promise. Once completed, a new play gets its own promise even
        // if the previous notification task has not run yet.
        if !self.Pending() {
            self.ready.borrow_mut().take();
        }
        self.pending.set(Some(action));
    }

    fn complete_pending(&self) {
        if self.pending.take().is_some()
            && let Some(ready) = self.ready.borrow().as_ref()
        {
            self.queue_resolution(ready);
        }
    }

    fn queue_resolution(&self, promise: &TracedPromise) {
        // Capture the exact promise at completion. A script may replay or
        // cancel the animation before this task runs, replacing both slots.
        self.resolutions.borrow_mut().push(promise.clone());
    }

    pub(crate) fn has_resolutions(&self) -> bool {
        !self.resolutions.borrow().is_empty()
    }

    pub(crate) fn deliver(&self, cx: &mut JSContext) {
        // Resolving to a thenable can run author script. Root the entire
        // batch and release all DOM and manager borrows before doing so.
        let batch: Vec<_> = self
            .resolutions
            .borrow_mut()
            .drain(..)
            .map(|p| p.root(cx))
            .collect();
        for promise in batch {
            if promise.is_pending() {
                promise.resolve_native(cx, self);
            }
        }
    }

    fn sample_effect(&self, no_gc: &NoGC, from_frame: bool) -> bool {
        // Lengthening a previously finished effect makes it active again.
        if self.start_time.get().is_some()
            && self.rate.get() != 0.0
            && let Some(held) = self.hold_time.get()
            && !self.finished_at(held)
        {
            self.seek(held, true);
        }
        let time = self.local_time();
        let running = self.start_time.get().is_some() && self.hold_time.get().is_none();
        let done = running && time.is_some_and(|t| self.finished_at(t));
        if done {
            // Only natural playback overshoot is clamped. A seek or a
            // timing edit preserves the previously requested position.
            self.hold_time.set(if from_frame {
                Some(if self.backwards() { 0.0 } else { self.end() })
            } else {
                time
            });
        }
        if let Some(effect) = self.GetEffect()
            && let Some(keyframes) = effect.downcast::<KeyframeEffect>()
            && let Some(target) = keyframes.target()
        {
            let progress = effect.progress().map(|(_, progress)| progress);
            if let Some(playback) = self.css_playback()
                && playback.apply(no_gc, Some(keyframes), progress)
            {
                self.update_finished(no_gc);
                return running && !done && time.is_some();
            }
            *self.container_sample.borrow_mut() =
                progress.and_then(|p| keyframes.container_sample(p));
            *self.sample.borrow_mut() = progress.and_then(|p| keyframes.sample(p)).map(Arc::new);
            // Delayed effects remain discoverable while current. Pending
            // effects beyond the clipped end leave the target immediately.
            self.update_stack(
                no_gc,
                &target,
                progress.is_none() && !self.effect_current(time),
            );
        }
        self.update_finished(no_gc);
        running && !done && time.is_some()
    }

    fn update_finished(&self, no_gc: &NoGC) {
        if !self.Pending() && self.play_state() == AnimationPlayState::Finished {
            if self.deferred_finish.get().is_none() && !self.finished_notified.replace(true) {
                if let Some(promise) = self.finished.borrow().as_ref() {
                    self.queue_resolution(promise);
                }
                self.queue_playback(no_gc, PlaybackKind::Finish);
            }
        } else {
            self.deferred_finish.set(None);
            if self.finished_notified.replace(false) {
                self.finished.borrow_mut().take();
            }
        }
    }

    fn queue_playback(&self, no_gc: &NoGC, kind: PlaybackKind) {
        // Avoid retaining detached animations that nobody observes until a
        // render opportunity, especially in a throttled or hidden tab.
        if !self.upcast::<EventTarget>().has_handlers() {
            return;
        }
        let global = self.global();
        let window = global.as_window();
        let record = PlaybackRecord {
            kind,
            current_time: if kind == PlaybackKind::Cancel {
                None
            } else {
                self.GetCurrentTime()
            },
            timeline_time: self.now().and_then(Finite::new),
        };
        window
            .document_unrooted(no_gc)
            .animation_manager()
            .queue_playback_event(window, self, record);
    }

    pub(crate) fn refresh(&self, no_gc: &NoGC) {
        self.resample(no_gc);
        // Frame ticks and JSContext callers settle their promises after dropping
        // all manager borrows. Only a no-GC setter needs a delivery task.
        if self.has_resolutions() && !self.scheduled_delivery.replace(true) {
            let trusted = Trusted::new(self);
            self.global()
                .task_manager()
                .dom_manipulation_task_source()
                .queue(task!(notify_web_animation: move |cx| {
                    let animation = trusted.root();
                    animation.scheduled_delivery.set(false);
                    animation.deliver(cx);
                }));
        }
    }

    fn resample(&self, no_gc: &NoGC) {
        let global = self.global();
        let window = global.as_window();
        let running = self.sample_effect(no_gc, false) || (self.Pending() && self.now().is_some());
        window
            .document_unrooted(no_gc)
            .animation_manager()
            .set_script_animation(window, self, running);
    }

    fn set_associated_effect(&self, no_gc: &NoGC, effect: Option<&AnimationEffect>) {
        if let Some(previous) = self.GetEffect() {
            self.remove_sample(no_gc);
            previous.animation().set(None);
        }
        if let Some(effect) = effect {
            if let Some(other) = effect.animation().get() {
                other.SetEffect(no_gc, None);
            }
            effect.animation().set(Some(self));
        }
        self.associated_effect.set(effect);
    }
}

impl AnimationMethods<crate::DomTypeHolder> for Animation {
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        effect: Option<&AnimationEffect>,
        timeline: Option<Option<&AnimationTimeline>>,
    ) -> DomRoot<Self> {
        let animation = reflect_weak_referenceable_dom_object_with_proto(
            cx,
            Rc::new(Self::new_inherited()),
            window,
            proto,
        );
        if let Some(timeline) = timeline {
            animation.timeline.set(timeline);
        } else {
            let timeline = window.document_unrooted(cx.no_gc()).Timeline();
            animation.timeline.set(Some(timeline.upcast()));
        }
        animation.set_associated_effect(cx.no_gc(), effect);
        animation
    }

    event_handler!(finish, GetOnfinish, SetOnfinish);
    event_handler!(cancel, GetOncancel, SetOncancel);
    event_handler!(remove, GetOnremove, SetOnremove);

    fn ReplaceState(&self) -> AnimationReplaceState {
        self.replace_state.get()
    }

    fn Persist(&self, no_gc: &NoGC) {
        if self.replace_state.replace(AnimationReplaceState::Persisted)
            == AnimationReplaceState::Removed
        {
            self.refresh(no_gc);
        }
    }

    fn Id(&self) -> DOMString {
        self.id.borrow().clone()
    }

    fn SetId(&self, id: DOMString) {
        *self.id.borrow_mut() = id;
    }

    fn GetEffect(&self) -> Option<DomRoot<AnimationEffect>> {
        self.associated_effect.get()
    }

    fn SetEffect(&self, no_gc: &NoGC, effect: Option<&AnimationEffect>) {
        self.set_associated_effect(no_gc, effect);
        self.refresh(no_gc);
    }

    fn GetTimeline(&self) -> Option<DomRoot<AnimationTimeline>> {
        self.timeline.get()
    }

    fn SetTimeline(&self, no_gc: &NoGC, timeline: Option<&AnimationTimeline>) {
        if self.timeline.get().as_deref() != timeline {
            self.timeline.set(timeline);
            self.refresh(no_gc);
        }
    }

    fn GetStartTime(&self) -> Option<Finite<f64>> {
        self.start_time.get().and_then(Finite::new)
    }

    fn SetStartTime(&self, no_gc: &NoGC, start: Option<Finite<f64>>) {
        let previous = self.local_time();
        self.complete_pending();
        self.start_time.set(start.map(|t| *t));
        if start.is_none() {
            self.hold_time.set(previous);
        } else if self.rate.get() != 0.0 {
            self.hold_time.set(None);
        }
        self.refresh(no_gc);
    }

    fn GetCurrentTime(&self) -> Option<Finite<f64>> {
        self.local_time().and_then(Finite::new)
    }

    fn SetCurrentTime(&self, cx: &mut JSContext, time: Option<Finite<f64>>) -> Fallible<()> {
        let Some(time) = time else {
            if self.local_time().is_some() {
                return Err(Error::Type(
                    c"Cannot clear a resolved animation time".to_owned(),
                ));
            }
            return Ok(());
        };
        if self.pending.get() == Some(PendingAction::Pause) {
            self.complete_pending();
        }
        self.seek(*time, self.start_time.get().is_some());
        // An explicit seek can be reversed in the same turn. The finish()
        // method synchronously supersedes this pending check.
        if !self.Pending()
            && self.play_state() == AnimationPlayState::Finished
            && !self.finished_notified.get()
            && self.deferred_finish.get().is_none()
        {
            let serial = next_serial();
            self.deferred_finish.set(Some(serial));
            self.global().enqueue_microtask(
                cx,
                Box::new(CheckFinished {
                    animation: Dom::from_ref(self),
                    serial,
                }),
            );
        }
        self.resample(cx.no_gc());
        self.deliver(cx);
        Ok(())
    }

    fn PlaybackRate(&self) -> Finite<f64> {
        Finite::wrap(self.rate.get())
    }

    fn SetPlaybackRate(&self, no_gc: &NoGC, rate: Finite<f64>) {
        let time = self.local_time();
        self.rate.set(*rate);
        if let Some(time) = time {
            self.seek(time, self.start_time.get().is_some());
        }
        self.refresh(no_gc);
    }

    fn UpdatePlaybackRate(&self, no_gc: &NoGC, rate: Finite<f64>) {
        self.SetPlaybackRate(no_gc, rate);
    }

    /// <https://drafts.csswg.org/web-animations-2/#the-overall-progress-of-an-animation>
    fn GetOverallProgress(&self) -> Option<Finite<f64>> {
        let end = self.GetEffect()?.end_time();
        let time = self.local_time()?;
        if end == 0.0 {
            return Finite::new(if time < 0.0 { 0.0 } else { 1.0 });
        }
        Finite::new((time / end).clamp(0.0, 1.0))
    }

    fn Pending(&self) -> bool {
        self.pending.get().is_some()
    }

    /// <https://drafts.csswg.org/web-animations-1/#play-states>
    fn PlayState(&self, cx: &mut JSContext) -> AnimationPlayState {
        if let Some(css) = self.css_playback() {
            css.flush(cx);
        }
        self.play_state()
    }

    fn Play(&self, no_gc: &NoGC) -> Fallible<()> {
        if self.play_state() == AnimationPlayState::Running {
            return Ok(());
        }
        let mut time = self.local_time();
        if self.rate.get() > 0.0 && time.is_some_and(|t| t < 0.0 || t >= self.end())
            || self.backwards() && time.is_some_and(|t| t <= 0.0 || t > self.end())
        {
            time = None;
        }
        let time = match time {
            Some(t) => t,
            None => self.boundary()?,
        };
        self.schedule(PendingAction::Play, time);
        self.refresh(no_gc);
        Ok(())
    }

    fn Pause(&self, no_gc: &NoGC) -> Fallible<()> {
        let time = match self.local_time() {
            Some(t) => t,
            None => self.boundary()?,
        };
        if self.play_state() != AnimationPlayState::Paused {
            self.schedule(PendingAction::Pause, time);
            self.refresh(no_gc);
        }
        Ok(())
    }

    fn Reverse(&self, no_gc: &NoGC) -> Fallible<()> {
        if self.now().is_none() {
            return Err(Error::InvalidState(None));
        }
        let old_rate = self.rate.get();
        let time = self.local_time();
        self.rate.set(-old_rate);
        if let Some(time) = time {
            self.seek(time, false);
        }
        if let Err(err) = self.Play(no_gc) {
            self.rate.set(old_rate);
            return Err(err);
        }
        Ok(())
    }

    fn Ready(&self, cx: &mut JSContext) -> RootedPromise {
        if let Some(promise) = self.ready.borrow().as_ref() {
            return promise.root(cx);
        }
        let promise = Promise::new(cx, &self.global());
        *self.ready.safe_borrow_mut(cx.no_gc()) = Some(promise.to_traced());
        if !self.Pending() {
            promise.resolve_native(cx, self);
        }
        promise
    }

    fn Finished(&self, cx: &mut JSContext) -> RootedPromise {
        if let Some(promise) = self.finished.borrow().as_ref() {
            return promise.root(cx);
        }
        let promise = Promise::new(cx, &self.global());
        *self.finished.safe_borrow_mut(cx.no_gc()) = Some(promise.to_traced());
        if !self.Pending()
            && self.play_state() == AnimationPlayState::Finished
            && self.deferred_finish.get().is_none()
        {
            self.finished_notified.set(true);
            promise.resolve_native(cx, self);
        }
        promise
    }

    fn Finish(&self, cx: &mut JSContext) -> Fallible<()> {
        let end = if self.backwards() { 0.0 } else { self.end() };
        if self.rate.get() == 0.0 || !end.is_finite() {
            return Err(Error::InvalidState(None));
        }
        self.complete_pending();
        self.deferred_finish.set(None);
        self.seek(end, true);
        self.hold_time.set(Some(end));
        self.resample(cx.no_gc());
        self.deliver(cx);
        Ok(())
    }

    fn Cancel(&self, cx: &mut JSContext) {
        let promise = if self.play_state() == AnimationPlayState::Idle {
            None
        } else {
            self.queue_playback(cx.no_gc(), PlaybackKind::Cancel);
            if self.finished_notified.replace(false) {
                self.finished.borrow_mut().take();
                None
            } else {
                self.finished.borrow_mut().take().map(|p| p.root(cx))
            }
        };
        let ready = if self.pending.take().is_some() {
            self.ready.borrow_mut().take().map(|p| p.root(cx))
        } else {
            None
        };
        self.start_time.set(None);
        self.hold_time.set(None);
        self.refresh(cx.no_gc());
        if let Some(ready) = ready
            && ready.is_pending()
        {
            ready.set_promise_is_handled(cx);
            ready.reject_error(cx, Error::Abort(None));
        }
        if let Some(promise) = promise
            && promise.is_pending()
        {
            promise.set_promise_is_handled(cx);
            promise.reject_error(cx, Error::Abort(None));
        }
    }
}
