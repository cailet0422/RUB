/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! CSS Animations / Transitions and their lazy Web Animations representation.
//! Layout owns style values. Only the script thread retains DOM objects.

use std::cell::Cell;

use crate::dom::bindings::root::MutNullableDom;
use js::context::{JSContext, NoGC};
use rustc_hash::FxHashMap;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::AnimationBinding::{
    AnimationMethods, AnimationPlayState,
};
use script_bindings::codegen::GenericBindings::AnimationEffectBinding::{
    FillMode, PlaybackDirection,
};
use script_bindings::dom::UnrootedDom;
use script_bindings::inheritance::Castable;
use script_bindings::root::{Dom, DomRoot};
use script_bindings::weakref::WeakRef;
use style::animation::{
    Animation as StyleAnimation, AnimationSetKey, AnimationState, DocumentAnimationSet,
    KeyframesIterationState, Transition, WebAnimation, WebKeyframe,
};
use style::properties::longhands::animation_direction::computed_value::single_value::T as Direction;
use style::properties::longhands::animation_fill_mode::computed_value::single_value::T as Fill;
use style::selector_parser::PseudoElement;
use style_traits::ToCss;

use crate::dom::animation::{Animation, next_serial};
use crate::dom::cssanimation::CSSAnimation;
use crate::dom::csstransition::CSSTransition;
use crate::dom::element::Element;
use crate::dom::keyframeeffect::KeyframeEffect;
use crate::dom::node::{Node, NodeDamage};

// Servo's weak references are leaf-typed. Never downgrade a CSSAnimation
// or CSSTransition through an upcast reference to Animation.
#[derive(Eq, Hash, JSTraceable, MallocSizeOf, PartialEq)]
pub(crate) enum WeakAnimation {
    Script(WeakRef<Animation>),
    Css(WeakRef<CSSAnimation>),
    Transition(WeakRef<CSSTransition>),
}

impl WeakAnimation {
    pub(crate) fn new(value: &Animation) -> Self {
        if let Some(css) = value.downcast::<CSSAnimation>() {
            Self::Css(WeakRef::new(css))
        } else if let Some(transition) = value.downcast::<CSSTransition>() {
            Self::Transition(WeakRef::new(transition))
        } else {
            Self::Script(WeakRef::new(value))
        }
    }

    pub(crate) fn root(&self) -> Option<DomRoot<Animation>> {
        match self {
            Self::Script(a) => a.root(),
            Self::Css(a) => Some(DomRoot::upcast(a.root()?)),
            Self::Transition(a) => Some(DomRoot::upcast(a.root()?)),
        }
    }

    pub(crate) fn unrooted<'a>(&self, no_gc: &'a NoGC) -> Option<UnrootedDom<'a, Animation>> {
        match self {
            Self::Script(a) => a.unrooted(no_gc),
            Self::Css(a) => Some(UnrootedDom::upcast(a.unrooted(no_gc)?)),
            Self::Transition(a) => Some(UnrootedDom::upcast(a.unrooted(no_gc)?)),
        }
    }

    pub(crate) fn is_alive(&self) -> bool {
        match self {
            Self::Script(a) => a.is_alive(),
            Self::Css(a) => a.is_alive(),
            Self::Transition(a) => a.is_alive(),
        }
    }
}

#[derive(JSTraceable, MallocSizeOf)]
pub(crate) struct CssPlayback {
    id: u64,
    owner: MutNullableDom<Element>,
    #[no_trace]
    #[ignore_malloc_size_of = "inline pseudo-element"]
    pseudo: Option<PseudoElement>,
    controlled: Cell<bool>,
}

pub(crate) struct CssTiming {
    pub(crate) delay: f64,
    pub(crate) duration: f64,
    pub(crate) fill: FillMode,
    pub(crate) direction: PlaybackDirection,
    pub(crate) iterations: f64,
    pub(crate) start: Option<f64>,
    pub(crate) hold: Option<f64>,
    pub(crate) finished: bool,
}

impl CssTiming {
    fn animation(a: &StyleAnimation) -> Self {
        let (iteration, iterations) = match a.iteration_state {
            KeyframesIterationState::Finite(n, total) => (n, total),
            KeyframesIterationState::Infinite(n) => (n, f64::INFINITY),
        };
        let start = a.started_at - a.delay - iteration * a.duration;
        let (start, hold) = match a.state {
            AnimationState::Paused(p) => (
                None,
                Some(((iteration + p) * a.duration + a.delay) * 1000.0),
            ),
            _ => (Some(start * 1000.0), None),
        };
        Self {
            start,
            hold,
            iterations,
            finished: a.state == AnimationState::Finished,
            delay: a.delay * 1000.0,
            duration: a.duration * 1000.0,
            fill: match a.fill_mode {
                Fill::None => FillMode::None,
                Fill::Backwards => FillMode::Backwards,
                Fill::Forwards => FillMode::Forwards,
                Fill::Both => FillMode::Both,
            },
            direction: match a.direction {
                Direction::Normal => PlaybackDirection::Normal,
                Direction::Reverse => PlaybackDirection::Reverse,
                Direction::Alternate => PlaybackDirection::Alternate,
                Direction::AlternateReverse => PlaybackDirection::Alternate_reverse,
            },
        }
    }

    fn transition(t: &Transition) -> Self {
        Self {
            delay: t.delay * 1000.0,
            duration: t.property_animation.duration * 1000.0,
            fill: FillMode::Backwards,
            direction: PlaybackDirection::Normal,
            iterations: 1.0,
            start: Some((t.start_time - t.delay) * 1000.0),
            hold: None,
            finished: t.state == AnimationState::Finished,
        }
    }
}

impl Animation {
    pub(crate) fn css_playback(&self) -> Option<&CssPlayback> {
        self.downcast::<CSSAnimation>()
            .map(|a| a.playback())
            .or_else(|| self.downcast::<CSSTransition>().map(|a| a.playback()))
    }
}

impl CssPlayback {
    /// A CSS declaration can synchronously detach this object. Flush on a
    /// script read, never while ticking or while holding the registry lock.
    pub(crate) fn flush(&self, cx: &mut JSContext) {
        let Some(owner) = self.owner.get() else {
            return;
        };
        let doc = owner.upcast::<Node>().owner_doc();
        doc.window()
            .reflow_for_non_flushing_update_the_rendering_queries(cx);
        let manager = doc.animation_manager();
        manager.css.sync(cx, &manager.sets());
    }

    // Called only by Web Animations operations. CSS-driven playback never
    // builds duplicate samples or adds a second ticking clock.
    pub(crate) fn apply(
        &self,
        no_gc: &NoGC,
        effect: Option<&KeyframeEffect>,
        progress: Option<f64>,
    ) -> bool {
        let Some(owner) = self.owner.get() else {
            return false;
        };
        let node = owner.upcast::<Node>();
        let key = AnimationSetKey::new(node.to_opaque(), self.pseudo);
        let sets = node.owner_doc_unrooted(no_gc).animation_manager().sets();
        let mut sets = sets.sets.write();
        let Some(set) = sets.get_mut(&key) else {
            return false;
        };
        let Some((web, state)) = set
            .animations
            .iter_mut()
            .filter_map(|a| Some((a.web.as_mut()?, &mut a.state)))
            .chain(
                set.transitions
                    .iter_mut()
                    .filter_map(|t| Some((t.web.as_mut()?, &mut t.state))),
            )
            .find(|(web, _)| web.id == self.id)
        else {
            return false;
        };
        if *state == AnimationState::Canceled {
            return false;
        }
        let target_matches = effect.is_none_or(|e| e.target().as_deref() == Some(&*owner));
        let values = web.sample.get_or_insert_with(Vec::new);
        if let Some(effect) = effect.filter(|_| target_matches) {
            effect.sample_css(progress, values);
        } else {
            values.clear();
        }
        self.controlled.set(true);
        *state = AnimationState::Paused(0.0);
        set.dirty = true;
        drop(sets);
        node.dirty(no_gc, NodeDamage::Style);
        target_matches
    }
}

#[derive(Default, JSTraceable, MallocSizeOf)]
pub(crate) struct CssRegistry {
    objects: DomRefCell<FxHashMap<u64, Dom<Animation>>>,
    dirty: Cell<bool>,
}

struct Snapshot {
    id: u64,
    timing: CssTiming,
    name: String,
    frames: Vec<WebKeyframe>,
    transition: bool,
    generation: u64,
}

struct Target {
    owner: DomRoot<Element>,
    pseudo: Option<PseudoElement>,
    priority: u8,
    animations: Vec<Snapshot>,
}

fn new_web() -> Box<WebAnimation> {
    Box::new(WebAnimation {
        id: next_serial(),
        changed: false,
        sample: None,
    })
}

impl CssRegistry {
    pub(crate) fn clear(&self) {
        self.objects.borrow_mut().clear();
        self.dirty.set(false);
    }

    pub(crate) fn mark_dirty(&self) {
        if !self.objects.borrow().is_empty() {
            self.dirty.set(true);
        }
    }

    /// Synchronize objects previously obtained by script. Never reflect a DOM
    /// object or run promise callbacks under a style lock or registry borrow.
    pub(crate) fn sync(&self, cx: &mut JSContext, sets: &DocumentAnimationSet) {
        if !self.dirty.replace(false) || self.objects.borrow().is_empty() {
            return;
        }
        let mut canceled = Vec::new();
        let mut changed = Vec::new();
        {
            let mut objects = self.objects.safe_borrow_mut(cx.no_gc());
            let mut sets = sets.sets.write();
            objects.retain(|id, animation| {
                let Some(playback) = animation.css_playback() else {
                    return false;
                };
                let Some(owner) = playback.owner.get() else {
                    return false;
                };
                let key = AnimationSetKey::new(owner.upcast::<Node>().to_opaque(), playback.pseudo);
                if let Some(set) = sets.get_mut(&key) {
                    for a in &mut set.animations {
                        let Some(web) = a.web.as_mut() else { continue };
                        if web.id != *id || a.state == AnimationState::Canceled {
                            continue;
                        }
                        let update = std::mem::take(&mut web.changed);
                        if !playback.controlled.get()
                            && (update || a.state == AnimationState::Finished)
                        {
                            changed.push((
                                animation.as_rooted(),
                                CssTiming::animation(a),
                                update.then(|| a.web_keyframes()),
                            ));
                        }
                        return true;
                    }
                    for t in &set.transitions {
                        if t.web.as_ref().is_none_or(|w| w.id != *id)
                            || t.state == AnimationState::Canceled
                        {
                            continue;
                        }
                        if !playback.controlled.get() && t.state == AnimationState::Finished {
                            changed.push((animation.as_rooted(), CssTiming::transition(t), None));
                        }
                        return true;
                    }
                }
                playback.owner.set(None);
                animation.reset_css_order();
                canceled.push(animation.as_rooted());
                false
            });
            if objects.capacity() > 128 && objects.len() < objects.capacity() / 4 {
                objects.shrink_to_fit();
            }
        }
        for (animation, timing, frames) in changed {
            animation.sync_css_timing(cx.no_gc(), &timing, frames);
            if animation.has_resolutions() {
                animation.deliver(cx);
            }
        }
        for animation in canceled {
            if animation.play_state() != AnimationPlayState::Finished {
                animation.Cancel(cx);
            }
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animatable-getanimations>
    pub(crate) fn collect(
        &self,
        cx: &mut JSContext,
        root: &Node,
        subtree: bool,
        pseudo: Option<PseudoElement>,
    ) -> Vec<DomRoot<Animation>> {
        let doc = root.owner_doc();
        let manager = doc.animation_manager();
        let sets = manager.sets();
        self.sync(cx, &sets);
        let mut targets = Vec::new();
        {
            let mut sets = sets.sets.write();
            if sets.is_empty() {
                return Vec::new();
            }
            let objects = self.objects.borrow();
            let mut visit =
                |key: &AnimationSetKey, set: &mut style::animation::ElementAnimationSet| {
                    let Some(node) = manager.animation_node(key.node) else {
                        return;
                    };
                    if subtree && !root.is_inclusive_ancestor_of(&node) {
                        return;
                    }
                    let Some(owner) = DomRoot::downcast::<Element>(node) else {
                        return;
                    };
                    let mut animations = Vec::new();
                    for t in &mut set.transitions {
                        if matches!(t.state, AnimationState::Canceled | AnimationState::Finished) {
                            continue;
                        }
                        let id = t.web.get_or_insert_with(new_web).id;
                        animations.push(Snapshot {
                            id,
                            name: t.property_animation.property_id().to_css_string(),
                            timing: CssTiming::transition(t),
                            transition: true,
                            generation: t.generation,
                            frames: if objects.contains_key(&id) {
                                Vec::new()
                            } else {
                                t.web_keyframes()
                            },
                        });
                    }
                    animations.sort_unstable_by(|a, b| {
                        a.generation
                            .cmp(&b.generation)
                            .then_with(|| a.name.cmp(&b.name))
                    });
                    for a in &mut set.animations {
                        if a.state == AnimationState::Canceled
                            || (a.state == AnimationState::Finished
                                && !matches!(a.fill_mode, Fill::Both | Fill::Forwards))
                        {
                            continue;
                        }
                        let id = a.web.get_or_insert_with(new_web).id;
                        animations.push(Snapshot {
                            id,
                            name: a.name.to_string(),
                            timing: CssTiming::animation(a),
                            transition: false,
                            generation: 0,
                            frames: if objects.contains_key(&id) {
                                Vec::new()
                            } else {
                                a.web_keyframes()
                            },
                        });
                    }
                    if !animations.is_empty() {
                        let priority = match key.pseudo_element {
                            None => 0,
                            Some(PseudoElement::Marker) => 1,
                            Some(PseudoElement::Before) => 2,
                            Some(PseudoElement::After) => 3,
                            _ => 4,
                        };
                        targets.push(Target {
                            owner,
                            pseudo: key.pseudo_element,
                            priority,
                            animations,
                        });
                    }
                };
            if subtree {
                for (key, set) in sets.iter_mut() {
                    if pseudo.is_none() || pseudo == key.pseudo_element {
                        visit(key, set);
                    }
                }
            } else {
                let key = AnimationSetKey::new(root.to_opaque(), pseudo);
                if let Some(set) = sets.get_mut(&key) {
                    visit(&key, set);
                }
            }
        }

        // Composite order is independent of hash map iteration order.
        targets.sort_by(|a, b| {
            let x = a.owner.upcast::<Node>();
            let y = b.owner.upcast::<Node>();
            if x == y {
                a.priority.cmp(&b.priority)
            } else if x.is_before(cx.no_gc(), y) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            }
        });
        let mut transitions = Vec::new();
        let mut animations = Vec::new();
        for target in targets {
            for item in target.animations {
                let cached = self.objects.borrow().get(&item.id).map(Dom::as_rooted);
                let animation = if let Some(animation) = cached {
                    animation
                } else {
                    let playback = CssPlayback {
                        id: item.id,
                        owner: MutNullableDom::new(Some(&target.owner)),
                        pseudo: target.pseudo,
                        controlled: Cell::new(false),
                    };
                    let window = doc.window();
                    let animation: DomRoot<Animation> = if item.transition {
                        DomRoot::upcast(CSSTransition::new(cx, window, playback, item.name))
                    } else {
                        DomRoot::upcast(CSSAnimation::new(cx, window, playback, item.name))
                    };
                    let effect = KeyframeEffect::new(cx, window);
                    effect.initialize_css(&target.owner, target.pseudo, item.frames);
                    animation.initialize_css(cx.no_gc(), window, &effect, &item.timing);
                    self.objects
                        .borrow_mut()
                        .insert(item.id, Dom::from_ref(&*animation));
                    animation
                };
                if animation.css_relevant() {
                    if item.transition {
                        transitions.push(animation);
                    } else {
                        animations.push(animation);
                    }
                }
            }
        }
        transitions.extend(animations);
        transitions
    }
}
