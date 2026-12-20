/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::borrow::Cow;
use std::cell::Cell;
use std::ffi::CString;
use std::ops::ControlFlow;
use std::ptr::NonNull;
use std::sync::LazyLock;

use crate::dom::node::{Node, NodeTraits};
use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::JSContext;
use js::conversions::{
    ConversionResult, FromJSValConvertible, ToJSValConvertible, jsstr_to_string,
};
use js::gc::{HandleValue, RootedVec};
use js::jsapi::{Heap, JS_GetPropertyById, JSITER_OWNONLY, JSObject};
use js::jsval::{ObjectValue, UndefinedValue};
use js::rust::{
    ForOfIterationFailure, HandleObject, IdVector, IntoHandle, IntoMutableHandle, for_of,
};
use rustc_hash::FxHashMap;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::AnimationEffectBinding::OptionalEffectTiming;
use script_bindings::codegen::GenericBindings::KeyframeEffectBinding::{
    BaseKeyframe, BasePropertyIndexedKeyframe, CompositeOperation, CompositeOperationOrAuto,
};
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::codegen::GenericUnionTypes::UnrestrictedDoubleOrKeyframeEffectOptions;
use script_bindings::codegen::GenericUnionTypes::{
    CompositeOperationOrAutoOrCompositeOperationOrAutoSequence as CompositeList,
    DoubleOrDoubleOrNullSequence, StringOrStringSequence, UnrestrictedDoubleOrString,
};
use script_bindings::conversions::StringificationBehavior;
use script_bindings::error::{Error, Fallible};
use script_bindings::inheritance::Castable;
use script_bindings::js::{
    GetPropertyKeys, JS_DefineProperty, JS_IdToValue, JS_NewObject, PropertyFlags,
};
use script_bindings::num::Finite;
use script_bindings::reflector::reflect_dom_object_with_proto;
use script_bindings::root::DomRoot;
use script_bindings::str::DOMString;
use servo_arc::Arc;
use style::computed_value_flags::ComputedValueFlags;
use style::context::{SharedStyleContext, TreeCountingCaches};
use style::dom::TElement;
use style::dom::{AttributeTracker, DummyElementContext};
use style::parser::ParserContext;
use style::properties::ComputedValues;
use style::properties::animated_properties::AnimationValue;
use style::properties::generated::PropertyDeclaration;
use style::properties::{
    Importance, LonghandId, NonCustomPropertyId, PropertyDeclarationBlock, PropertyId,
    SourcePropertyDeclaration,
};
use style::properties::{PropertyDeclarationId, StyleBuilder};
use style::rule_cache::RuleCacheConditions;
use style::stylesheets::CssRuleType;
use style::stylesheets::container_rule::ContainerSizeQuery;
use style::values::animated::{Animate, Procedure};
use style::values::computed::{Context, TimingFunction};
use style::values::generics::easing::{BeforeFlag, TimingKeyword};
use style_traits::{CssWriter, ParsingMode, ToCss};

use crate::css::css::parser_context_for_document;
use crate::dom::Document;
use crate::dom::animationeffect::AnimationEffect;
use crate::dom::bindings::codegen::Bindings::KeyframeEffectBinding::{
    BaseComputedKeyframe, KeyframeEffectMethods,
};
use crate::dom::bindings::root::MutNullableDom;
use crate::dom::element::Element;
use crate::dom::window::Window;

/// <https://drafts.csswg.org/web-animations-1/#keyframeeffect>
#[dom_struct]
pub(crate) struct KeyframeEffect {
    animationeffect: AnimationEffect,

    /// <https://drafts.csswg.org/web-animations-1/#effect-target-target-element>
    target_element: MutNullableDom<Element>,
    pseudo_element: DomRefCell<Option<DOMString>>,

    /// <https://drafts.csswg.org/web-animations-1/#keyframe>
    keyframes: DomRefCell<Vec<Keyframe>>,
    composite: Cell<CompositeOperation>,
    #[no_trace]
    #[ignore_malloc_size_of = "compiled Stylo animation values"]
    tracks: DomRefCell<Option<Arc<CompiledTracks>>>,
}

impl KeyframeEffect {
    pub(crate) fn new_inherited(window: &Window) -> Self {
        Self {
            animationeffect: AnimationEffect::new_inherited(window),
            target_element: Default::default(),
            pseudo_element: Default::default(),
            keyframes: Default::default(),
            composite: Cell::new(CompositeOperation::Replace),
            tracks: Default::default(),
        }
    }

    fn new_with_proto(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        reflect_dom_object_with_proto(cx, Box::new(Self::new_inherited(window)), window, proto)
    }

    pub(crate) fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        Self::new_with_proto(cx, window, None)
    }
}

/// Each track contains values for one physical longhand, including any
/// synthetic neutral endpoints. Resolve CSS and shorthand expansion once
/// when keyframes are supplied, not for each animation frame.
struct TrackPoint {
    offset: f64,
    easing: TimingFunction,
    value: AnimationValue,
    container_input: Option<Box<(PropertyDeclaration, Option<Procedure>)>>,
}

#[derive(Default)]
struct CompiledTracks {
    tracks: Vec<Track>,
    container_style: Option<Arc<ComputedValues>>,
}

/// An immutable layout input. This never retains or reads a DOM object.
#[derive(Clone)]
pub(crate) struct ContainerSample {
    compiled: Arc<CompiledTracks>,
    progress: f64,
}

impl ContainerSample {
    /// Resolve just the two active endpoints during styling. The lookup
    /// walks containment ancestors lazily, including across shadow trees.
    pub(crate) fn append<E: TElement>(
        &self,
        target: E,
        shared: &SharedStyleContext,
        result: &mut PropertyDeclarationBlock,
    ) {
        let Some(style) = self.compiled.container_style.as_deref() else {
            return;
        };
        let stylist = shared.stylist;
        let device = stylist.device();
        let initial = device.default_computed_values();
        let builder = StyleBuilder::for_derived_style(device, Some(stylist), style, None);
        let mut conditions = RuleCacheConditions::default();
        let mut caches = TreeCountingCaches::default();
        let mut context = Context::new_for_animation(
            builder,
            false,
            stylist.quirks_mode(),
            &mut conditions,
            ContainerSizeQuery::for_element(target, None, false),
            &DummyElementContext,
            &mut caches,
        );
        let mut tracker = AttributeTracker::new_dummy();
        for track in &self.compiled.tracks {
            let value = track.sample(self.progress, |point| {
                let Some((decl, procedure)) = point.container_input.as_deref() else {
                    return Cow::Borrowed(&point.value);
                };
                let Some(mut value) = AnimationValue::from_declaration(
                    decl,
                    &mut context,
                    style,
                    initial,
                    &mut tracker,
                ) else {
                    return Cow::Borrowed(&point.value);
                };
                if let Some(procedure) = procedure
                    && let Some(underlying) =
                        AnimationValue::from_computed_values(value.id(), style)
                    && let Ok(combined) = underlying.animate(&value, *procedure)
                {
                    value = combined;
                }
                Cow::Owned(value)
            });
            if let Some(value) = value {
                result.push(value.uncompute(), Importance::Normal);
            }
        }
    }
}

struct Track {
    points: Vec<TrackPoint>,
}

impl Track {
    fn sample<'a>(
        &'a self,
        progress: f64,
        mut resolve: impl FnMut(&'a TrackPoint) -> Cow<'a, AnimationValue>,
    ) -> Option<AnimationValue> {
        let count = self.points.len();
        if count < 2 {
            return self.points.first().map(|p| resolve(p).into_owned());
        }
        let i = self
            .points
            .partition_point(|p| p.offset <= progress)
            .clamp(1, count - 1);
        let start = &self.points[i - 1];
        let end = &self.points[i];
        if end.offset == start.offset {
            return Some(resolve(if progress < start.offset { start } else { end }).into_owned());
        }
        let p = (progress - start.offset) / (end.offset - start.offset);
        let p = start.easing.calculate_output(p, BeforeFlag::Unset, 1e-7);
        if !p.is_finite() {
            return None;
        }
        // Match the fallback used for dissimilar values by Stylo's CSS
        // animation path, including properties with discrete animation.
        let start = resolve(start);
        let end = resolve(end);
        let value = start
            .animate(&end, Procedure::Interpolate { progress: p })
            .unwrap_or_else(|()| {
                if p < 0.5 {
                    start.into_owned()
                } else {
                    end.into_owned()
                }
            });
        Some(value)
    }
}

impl KeyframeEffect {
    pub(crate) fn target(&self) -> Option<DomRoot<Element>> {
        self.target_element.get()
    }

    pub(crate) fn initialize_css(
        &self,
        target: &Element,
        pseudo: Option<style::selector_parser::PseudoElement>,
        frames: Vec<style::animation::WebKeyframe>,
    ) {
        self.target_element.set(Some(target));
        *self.pseudo_element.borrow_mut() = pseudo.map(|p| DOMString::from(cssparser::ToCss::to_css_string(&p)));
        self.set_css_frames(frames);
    }

    // CSS has already resolved units, logical properties and the cascade.
    // Build both the DOM representation and interpolation tracks directly,
    // avoiding any string round-trip or style flush under the layout lock.
    pub(crate) fn set_css_frames(&self, frames: Vec<style::animation::WebKeyframe>) {
        let mut tracks = FxHashMap::default();
        let mut keyframes = Vec::with_capacity(frames.len());
        for frame in frames {
            let mut declarations = Vec::with_capacity(frame.values.len());
            for value in frame.values {
                let property_id = match value.id() {
                    PropertyDeclarationId::Longhand(id) => PropertyId::NonCustom(id.into()),
                    PropertyDeclarationId::Custom(name) => PropertyId::Custom(name.clone()),
                };
                let mut block = PropertyDeclarationBlock::default();
                block.push(value.uncompute(), Importance::Normal);
                declarations.push(KeyframePropertyDeclaration { property_id, block });
                let track = tracks
                    .entry(value.id().to_owned())
                    .or_insert_with(|| Track { points: Vec::new() });
                track.points.push(TrackPoint {
                    offset: frame.offset,
                    easing: frame.easing.clone(),
                    value,
                    container_input: None,
                });
            }
            keyframes.push(Keyframe {
                computed_offset: frame.offset,
                offset: Finite::new(frame.offset),
                easing_function: frame.easing,
                composite: CompositeOperationOrAuto::Auto,
                declarations,
            });
        }
        *self.keyframes.borrow_mut() = keyframes;
        *self.tracks.borrow_mut() = Some(Arc::new(CompiledTracks {
            tracks: tracks.into_values().collect(),
            container_style: None,
        }));
    }

    pub(crate) fn sample_css(&self, progress: Option<f64>, values: &mut Vec<AnimationValue>) {
        values.clear();
        if let Some(progress) = progress
            && let Some(tracks) = self.tracks.borrow().as_ref()
        {
            values.extend(
                tracks.tracks.iter().filter_map(|track| {
                    track.sample(progress, |point| Cow::Borrowed(&point.value))
                }),
            );
        }
    }

    pub(crate) fn sample(&self, progress: f64) -> Option<PropertyDeclarationBlock> {
        let mut block = PropertyDeclarationBlock::default();
        let tracks = self.tracks.borrow();
        for track in &tracks.as_ref()?.tracks {
            if let Some(value) = track.sample(progress, |point| Cow::Borrowed(&point.value)) {
                block.push(value.uncompute(), Importance::Normal);
            }
        }
        (!block.declarations().is_empty()).then_some(block)
    }

    pub(crate) fn container_sample(&self, progress: f64) -> Option<ContainerSample> {
        let compiled = self.tracks.borrow();
        let tracks = compiled.as_ref()?;
        tracks.container_style.as_ref()?;
        Some(ContainerSample {
            compiled: tracks.clone(),
            progress,
        })
    }

    /// Rebuild against the new underlying style, excluding this effect's
    /// previous sample. Keep the animation's clocks and promise identities.
    fn rebind(&self, cx: &mut JSContext, target: Option<&Element>, composite: CompositeOperation) {
        if let Some(animation) = self.animationeffect.animation().get() {
            animation.remove_sample(cx.no_gc());
        }
        self.target_element.set(target);
        self.composite.set(composite);
        let tracks = self.compile(cx);
        *self.tracks.safe_borrow_mut(cx.no_gc()) = Some(Arc::new(tracks));
        if let Some(animation) = self.animationeffect.animation().get() {
            animation.refresh(cx.no_gc());
        }
    }

    fn compile(&self, cx: &mut JSContext) -> CompiledTracks {
        let Some(target) = self.target() else {
            return CompiledTracks::default();
        };
        if self.keyframes.borrow().is_empty() {
            return CompiledTracks::default();
        }
        let window = target.owner_window();
        let doc = target.owner_document();
        let target_style = target.style(cx);
        // Resolve `inherit` against the flat-tree parent. The effect's
        // own style remains the basis for relative units, custom properties
        // and neutral keyframes. Reuse the style query just completed.
        let parent = target
            .upcast::<Node>()
            .parent_in_flat_tree(cx.no_gc())
            .into_parent()
            .and_then(|node| node.downcast::<Element>()?.style_without_reflow());
        let mut layout = window.layout_mut();
        let stylist = layout.stylist_mut();
        let device = stylist.device();
        let initial = device.default_computed_values();
        let style = target_style.as_deref().unwrap_or(initial);
        let builder =
            StyleBuilder::for_derived_style(device, Some(stylist), style, parent.as_deref());
        let mut conditions = RuleCacheConditions::default();
        let mut caches = TreeCountingCaches::default();
        let mut context = Context::new_for_animation(
            builder,
            false,
            doc.quirks_mode(),
            &mut conditions,
            ContainerSizeQuery::Evaluated(Default::default()),
            &DummyElementContext,
            &mut caches,
        );
        let mut tracker = AttributeTracker::new_dummy();
        let mut tracks = FxHashMap::<LonghandId, Track>::default();
        for frame in self.keyframes.borrow().iter() {
            for property in &frame.declarations {
                for decl in property.block.normal_declaration_iter() {
                    let Some(mut value) = AnimationValue::from_declaration(
                        decl,
                        &mut context,
                        style,
                        initial,
                        &mut tracker,
                    ) else {
                        continue;
                    };
                    let PropertyDeclarationId::Longhand(id) = value.id() else {
                        continue;
                    };
                    let composite = match frame.composite {
                        CompositeOperationOrAuto::Auto => self.composite.get(),
                        CompositeOperationOrAuto::Replace => CompositeOperation::Replace,
                        CompositeOperationOrAuto::Add => CompositeOperation::Add,
                        CompositeOperationOrAuto::Accumulate => CompositeOperation::Accumulate,
                    };
                    let procedure = match composite {
                        CompositeOperation::Replace => None,
                        CompositeOperation::Add => Some(Procedure::Add),
                        CompositeOperation::Accumulate => Some(Procedure::Accumulate { count: 1 }),
                    };
                    if let Some(procedure) = procedure
                        && let Some(underlying) =
                            AnimationValue::from_computed_values(value.id(), style)
                        && let Ok(combined) = underlying.animate(&value, procedure)
                    {
                        value = combined;
                    }
                    let track = tracks
                        .entry(id)
                        .or_insert_with(|| Track { points: Vec::new() });
                    track.points.push(TrackPoint {
                        offset: frame.computed_offset,
                        easing: frame.easing_function.clone(),
                        value,
                        container_input: context
                            .style()
                            .flags()
                            .contains(ComputedValueFlags::USES_CONTAINER_UNITS)
                            .then(|| Box::new((decl.clone(), procedure))),
                    });
                }
            }
        }
        for (id, track) in &mut tracks {
            let Some(value) =
                AnimationValue::from_computed_values(PropertyDeclarationId::Longhand(*id), style)
            else {
                continue;
            };
            let neutral = |offset| TrackPoint {
                offset,
                easing: TimingFunction::Keyword(TimingKeyword::Linear),
                value: value.clone(),
                container_input: None,
            };
            if track.points.first().is_some_and(|p| p.offset > 0.0) {
                track.points.insert(0, neutral(0.0));
            }
            if track.points.last().is_some_and(|p| p.offset < 1.0) {
                track.points.push(neutral(1.0));
            }
        }
        let uses_container = context
            .style()
            .flags()
            .contains(ComputedValueFlags::USES_CONTAINER_UNITS);
        CompiledTracks {
            tracks: tracks.into_values().collect(),
            container_style: if uses_container {
                target_style.clone()
            } else {
                None
            },
        }
    }
}

/// <https://drafts.csswg.org/web-animations-1/#compute-missing-keyframe-offsets>
fn compute_offsets(frames: &mut [Keyframe]) -> Fallible<()> {
    if frames.is_empty() {
        return Ok(());
    }
    let mut previous = 0.0;
    for frame in frames.iter_mut() {
        if let Some(offset) = frame.offset {
            if *offset < previous || *offset > 1.0 {
                return Err(Error::Type(
                    c"Keyframe offsets must increase from 0 to 1".to_owned(),
                ));
            }
            frame.computed_offset = *offset;
            previous = *offset;
        }
    }
    let last = frames.len() - 1;
    if frames[last].offset.is_none() {
        frames[last].computed_offset = 1.0;
    }
    let mut left = 0;
    for right in 1..frames.len() {
        if right != last && frames[right].offset.is_none() {
            continue;
        }
        let start = frames[left].computed_offset;
        let distance = frames[right].computed_offset - start;
        for index in left + 1..right {
            frames[index].computed_offset =
                start + distance * (index - left) as f64 / (right - left) as f64;
        }
        left = right;
    }
    Ok(())
}

impl KeyframeEffectMethods<crate::DomTypeHolder> for KeyframeEffect {
    fn GetTarget(&self) -> Option<DomRoot<Element>> {
        self.target()
    }

    fn SetTarget(&self, cx: &mut JSContext, target: Option<&Element>) {
        if self.target().as_deref() != target {
            self.rebind(cx, target, self.composite.get());
        }
    }

    fn GetPseudoElement(&self) -> Option<DOMString> {
        self.pseudo_element.borrow().clone()
    }

    fn SetPseudoElement(&self, pseudo: Option<DOMString>) -> Fallible<()> {
        if *self.pseudo_element.borrow() == pseudo {
            return Ok(());
        }
        if let Some(selector) = pseudo.as_ref()
            && self
                .animationeffect
                .window()
                .parse_style_pseudo(&selector.str())
                .is_none()
            && !crate::dom::animation::Animation::valid_functional_pseudo(&selector.str())
        {
            return Err(Error::Syntax(None));
        }
        Err(Error::NotSupported(None))
    }

    fn Composite(&self) -> CompositeOperation {
        self.composite.get()
    }

    fn SetComposite(&self, cx: &mut JSContext, composite: CompositeOperation) {
        if self.composite.get() != composite {
            self.rebind(cx, self.target().as_deref(), composite);
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-keyframeeffect>
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        target: Option<&Element>,
        keyframes: *mut JSObject,
        options: UnrestrictedDoubleOrKeyframeEffectOptions,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        let effect = KeyframeEffect::new_with_proto(cx, window, proto);
        effect.target_element.set(target);
        let timing = match options {
            UnrestrictedDoubleOrKeyframeEffectOptions::UnrestrictedDouble(ms) => {
                OptionalEffectTiming {
                    duration: Some(UnrestrictedDoubleOrString::UnrestrictedDouble(ms)),
                    ..OptionalEffectTiming::default()
                }
            }
            UnrestrictedDoubleOrKeyframeEffectOptions::KeyframeEffectOptions(options) => {
                if options.pseudoElement.is_some() {
                    return Err(Error::NotSupported(None));
                }
                effect.composite.set(options.composite);
                let timing = options.parent;
                OptionalEffectTiming {
                    delay: Some(timing.delay),
                    direction: Some(timing.direction),
                    duration: Some(timing.duration),
                    easing: Some(timing.easing),
                    endDelay: Some(timing.endDelay),
                    fill: Some(timing.fill),
                    iterationStart: Some(timing.iterationStart),
                    iterations: Some(timing.iterations),
                }
            }
        };
        effect
            .animationeffect
            .update_the_timing_properties(&timing)?;
        effect.SetKeyframes(cx, keyframes)?;
        Ok(effect)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-keyframeeffect-source>
    fn Constructor_(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
        source: &KeyframeEffect,
    ) -> Fallible<DomRoot<KeyframeEffect>> {
        let copy = Self::new_with_proto(cx, window, proto);
        copy.target_element.set(source.target().as_deref());
        *copy.pseudo_element.borrow_mut() = source.pseudo_element.borrow().clone();
        copy.animationeffect
            .copy_timing_from(&source.animationeffect);
        copy.composite.set(source.composite.get());
        *copy.keyframes.borrow_mut() = source.keyframes.borrow().clone();
        // Immutable tracks can be shared until either copy changes. The
        // animation, clock and event delegate always belong to the new owner.
        *copy.tracks.borrow_mut() = source.tracks.borrow().clone();
        Ok(copy)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-getkeyframes>
    fn GetKeyframes(
        &self,
        cx: &mut JSContext,
        result: &mut RootedVec<'_, Box<Heap<*mut JSObject>>>,
    ) -> Fallible<()> {
        let window = self.upcast::<AnimationEffect>().window();

        // Step 1. Let result be an empty sequence of objects.
        debug_assert!(result.is_empty());

        // Step 2. Let keyframes be one of the following:
        // If this keyframe effect is associated with a CSSAnimation, and its keyframes have not been replaced
        // by a successful call to setKeyframes(),
        // the computed keyframes for this keyframe effect.
        // Otherwise,
        // the result of applying the procedure compute missing keyframe offsets to the keyframes for this keyframe effect.
        let keyframes = self.keyframes.borrow();

        // Step 3. For each keyframe in keyframes perform the following steps:
        for keyframe in keyframes.iter() {
            // Step 3.1 Initialize a dictionary object, output keyframe, using the following definition:
            // TODO Step 3.2 Set the offset, computedOffset, easing, and composite members of output keyframe
            // to the respective keyframe offset, computed keyframe offset, keyframe-specific easing function,
            // and keyframe-specific composite operation values of keyframe.
            let base_keyframe = BaseComputedKeyframe {
                composite: keyframe.composite,
                offset: keyframe.offset,
                computedOffset: Finite::new(keyframe.computed_offset),
                easing: DOMString::from(keyframe.easing_function.to_css_string()),
            };
            rooted!(&in(cx) let mut output_keyframe = JS_NewObject(cx, None));
            base_keyframe.to_jsobject(cx, output_keyframe.handle_mut());

            // Step 3.3 For each animation property-value pair declaration in keyframe, perform the following steps:
            for property_value_pair in &keyframe.declarations {
                debug_assert!(property_value_pair.property_id.is_animatable());

                // Step 3.3.1 Let property name be the result of applying the animation property name to IDL attribute
                // name algorithm to the property name of declaration.
                let mut property_name = String::new();
                let mut writer = CssWriter::new(&mut property_name);
                if property_value_pair.property_id.to_css(&mut writer).is_err() {
                    continue;
                }
                let property_name = animation_property_name_to_idl_attribute_name(&property_name);

                // Step 3.3.2 Let IDL value be the result of serializing the property value of declaration
                // by passing declaration to the algorithm to serialize a CSS value [CSSOM].
                let mut value_string = String::new();
                let is_single_value_value_to_css = {
                    let mut layout = window.layout_mut();
                    property_value_pair.block.single_value_to_css(
                        &property_value_pair.property_id,
                        &mut value_string,
                        None,
                        layout.stylist_mut(),
                    )
                };
                if is_single_value_value_to_css.is_err() {
                    continue;
                }

                // Step 3.3.3 Let value be the result of converting IDL value to an ECMAScript String value.
                rooted!(&in(cx) let mut value = UndefinedValue());
                value_string.to_jsval(cx, value.handle_mut());

                // Step 3.3.4 Call the [[DefineOwnProperty]] internal method on output keyframe with property
                // name property name, Property Descriptor { [[Writable]]: true, [[Enumerable]]: true, [[Configurable]]:
                // true, [[Value]]: value } and Boolean flag false.
                let Ok(property_name) = CString::new(property_name) else {
                    continue;
                };

                let success = JS_DefineProperty(
                    cx,
                    output_keyframe.handle(),
                    &property_name,
                    value.handle(),
                    PropertyFlags::ENUMERABLE
                        | PropertyFlags::WRITABLE
                        | PropertyFlags::CONFIGURABLE,
                );
                if !success {
                    if cfg!(debug_assertions) {
                        unreachable!("Setting a property on output_keyframe should never fail");
                    }
                    return Err(Error::Operation(None));
                }
            }

            // Step 3.4 Append output keyframe to result.
            result.push(Heap::boxed(output_keyframe.get()))
        }

        // Step 4. Return result.
        Ok(())
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-keyframeeffect-setkeyframes>
    fn SetKeyframes(&self, cx: &mut JSContext, keyframes: *mut JSObject) -> Fallible<()> {
        // > This effect’s set of keyframes is replaced with the result of performing the procedure to
        // > process a keyframes argument. If that procedure throws an exception, this effect’s
        // > keyframes are not modified.
        let document = self.upcast::<AnimationEffect>().window().Document();
        let mut keyframes = process_a_keyframes_argument(cx, &document, keyframes)?;
        compute_offsets(&mut keyframes)?;
        *self.keyframes.safe_borrow_mut(cx.no_gc()) = keyframes;
        self.rebind(cx, self.target().as_deref(), self.composite.get());
        Ok(())
    }
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframes-argument>
fn process_a_keyframes_argument(
    cx: &mut JSContext,
    document: &Document,
    keyframes: *mut JSObject,
) -> Fallible<Vec<Keyframe>> {
    // Step 1. If object is null, return an empty sequence of keyframes.
    if keyframes.is_null() {
        return Ok(Vec::new());
    }

    // Step 2. Let processed keyframes be an empty sequence of keyframes.

    // Step 3. Let method be the result of GetMethod(object, @@iterator).
    // Step 4. Check the completion record of method.
    // Step 5. Perform the steps corresponding to the first matching condition below:
    rooted!(&in(cx) let iterable = ObjectValue(keyframes));
    let mut keyframes = Vec::new();
    let result = for_of(cx, iterable.handle(), |cx, iterator_element| {
        // Step 5.3.4 Let nextItem be IteratorValue(next).
        // Step 5.3.5 Check the completion record of nextItem.
        // Note: This happens inside the "for_of" call.

        // Step 5.3.6 If Type(nextItem) is not Undefined, Null or Object, then throw a TypeError
        // and abort these steps.
        if !iterator_element.is_null_or_undefined() && !iterator_element.is_object() {
            return Err(ForOfIterationFailure::Other(Error::Type(
                c"Keyframe must be an object, null or undefined".to_owned(),
            )));
        }

        // Step 5.3.7 Append to processed keyframes the result of running the procedure to process a
        // keyframe-like object passing nextItem as the keyframe input with the allow lists flag set to false.
        keyframes.push(process_a_keyframe_like_object(
            cx,
            document,
            iterator_element,
        )?);

        Ok(ControlFlow::Continue(()))
    });
    match result {
        // The property accessors on every object must run before validating
        // easing strings. In particular a throwing accessor takes precedence.
        Ok(()) => keyframes
            .into_iter()
            .map(|(frame, declarations)| {
                Ok(Keyframe {
                    computed_offset: 0.0,
                    offset: frame.offset,
                    easing_function: AnimationEffect::parse_easing(document, &frame.easing)?,
                    composite: frame.composite,
                    declarations,
                })
            })
            .collect(),
        Err(ForOfIterationFailure::ValueIsNotIterable) => {
            process_property_indexed(cx, document, iterable.handle())
        }
        Err(ForOfIterationFailure::JSFailed) => Err(Error::JSFailed),
        Err(ForOfIterationFailure::Other(error)) => Err(error),
    }
}

/// <https://drafts.csswg.org/web-animations-1/#keyframe>
#[derive(Clone, JSTraceable, MallocSizeOf)]
struct Keyframe {
    computed_offset: f64,
    offset: Option<Finite<f64>>,
    #[no_trace]
    easing_function: TimingFunction,
    composite: CompositeOperationOrAuto,
    declarations: Vec<KeyframePropertyDeclaration>,
}

#[derive(Clone, JSTraceable, MallocSizeOf)]
struct KeyframePropertyDeclaration {
    #[no_trace]
    property_id: PropertyId,
    /// The block is known to only contain declarations for `property_id`. There might
    /// be more than one value if `property_id` is a shorthand.
    #[no_trace]
    block: PropertyDeclarationBlock,
}

/// <https://drafts.csswg.org/web-animations-1/#process-a-keyframe-like-object>
fn process_a_keyframe_like_object(
    cx: &mut JSContext,
    document: &Document,
    keyframe_input: HandleValue,
) -> Fallible<(BaseKeyframe, Vec<KeyframePropertyDeclaration>)> {
    // Step 1. Run the procedure to convert an ECMAScript value to a dictionary type [WEBIDL] with keyframe input
    // as the ECMAScript value, and the dictionary type depending on the value of the allow lists flag as follows:
    // If allow lists is true,
    // Use the following dictionary type:
    //
    // dictionary BasePropertyIndexedKeyframe {
    //   (double? or sequence<double?>)                         offset = [];
    //   (DOMString or sequence<DOMString>)                     easing = [];
    //   (CompositeOperationOrAuto or sequence<CompositeOperationOrAuto>) composite = [];
    // };
    //
    // Otherwise,
    //     Use the following dictionary type:
    //
    //     dictionary BaseKeyframe {
    //       double?                  offset = null;
    //       DOMString                easing = "linear";
    //       CompositeOperationOrAuto composite = "auto";
    //     };
    //
    // Store the result of this procedure as keyframe output.
    //
    // Note: 'allow lists' is currently never true.
    // Use the following dictionary type:
    let Ok(keyframe_output) = BaseKeyframe::from_jsval(cx, keyframe_input, ()) else {
        return Err(Error::JSFailed);
    };
    let ConversionResult::Success(keyframe_output) = keyframe_output else {
        return Err(Error::Operation(None));
    };
    // Step 2. If keyframe input is null or undefined, return keyframe output.
    if keyframe_input.is_null_or_undefined() {
        return Ok((keyframe_output, Vec::new()));
    }

    // From Step 3 onwards our implementation diverges from the specification. The spec
    // wants us to build a list of animatable CSS properties and a list of properties on
    // the object, then compute the union between the two.
    //
    // Instead, we iterate over all properties on the object and then check if they correspond
    // to an animatable property.
    let urlextradata = document.url().into_url().into();
    let mut parser_context = parser_context_for_document(
        document,
        CssRuleType::Style,
        ParsingMode::DEFAULT,
        &urlextradata,
    );
    rooted!(&in(cx) let object = keyframe_input.to_object());

    // Steps 2 - 6 are in get_property_declarations
    let declarations = get_property_declarations(cx, object.handle(), &mut parser_context, false)?
        .into_iter()
        .filter_map(|(_, d)| d)
        .collect();

    // Step 7. Return keyframe output.
    Ok((keyframe_output, declarations))
}

/// Implements Step 2-6 of  <https://drafts.csswg.org/web-animations-1/#process-a-keyframe-like-object>.
#[expect(unsafe_code)]
fn get_property_declarations(
    cx: &mut JSContext,
    object: HandleObject,
    parser_context: &mut ParserContext<'_>,
    indexed: bool,
) -> Fallible<Vec<(f64, Option<KeyframePropertyDeclaration>)>> {
    // The spec tells us to iterate over all animatable properties and see if they're defined
    // on the object. Instead we can iterate over the own properties of the object and see
    // if they're animated properties, that's easier.
    let mut ids = IdVector::new(cx);
    if !GetPropertyKeys(cx, object, JSITER_OWNONLY, ids.handle_mut()) {
        return Err(Error::JSFailed);
    }

    let mut properties = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        rooted!(&in(cx) let id = *id);

        // See if the id for the current property on the object represents a animatable CSS property.
        if !id.is_string() {
            continue;
        }
        rooted!(&in(cx) let mut key_value = UndefinedValue());
        if !JS_IdToValue(cx, id.handle().get(), key_value.handle_mut()) {
            continue;
        }
        rooted!(&in(cx) let js_string = key_value.to_string());
        let Some(js_string) = NonNull::new(js_string.get()) else {
            continue;
        };
        let property_name = unsafe { jsstr_to_string(cx, js_string) };

        let Some(property_id) = lookup_css_property_by_idl_attribute_name(&property_name) else {
            continue;
        };
        debug_assert!(property_id.is_animatable());
        // Keep only indices into the GC-rooted id vector while sorting.
        properties.push((property_name, property_id, index));
    }

    properties.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut declarations = Vec::with_capacity(properties.len());
    for (_, property_id, index) in properties {
        rooted!(&in(cx) let id = ids[index]);
        // Step 6.1 Let raw value be the result of calling the [[Get]] internal method on keyframe input,
        // with property name as the property key and keyframe input as the receiver.
        // Step 6.2 Check the completion record of raw value.
        rooted!(&in(cx) let mut property_value = UndefinedValue());
        if !unsafe {
            JS_GetPropertyById(
                cx.raw_cx(),
                object.into_handle(),
                id.handle().into_handle(),
                property_value.handle_mut().into_handle_mut(),
            )
        } {
            return Err(Error::JSFailed);
        }

        // Property-indexed keyframes accept either one CSS value or a
        // sequence per property. Distribute offsets before merging lists.
        let values = if indexed && property_value.get().is_object() {
            let mut values = Vec::new();
            let result = for_of(cx, property_value.handle(), |cx, v| {
                values.push(keyframe_string(cx, v)?);
                Ok(ControlFlow::Continue(()))
            });
            match result {
                Ok(()) => values,
                Err(ForOfIterationFailure::ValueIsNotIterable) => {
                    vec![keyframe_string(cx, property_value.handle())?]
                }
                Err(ForOfIterationFailure::JSFailed) => return Err(Error::JSFailed),
                Err(ForOfIterationFailure::Other(err)) => return Err(err),
            }
        } else {
            vec![keyframe_string(cx, property_value.handle())?]
        };
        let count = values.len();
        for (i, value) in values.into_iter().enumerate() {
            // Invalid CSS values produce an empty slot, preserving the
            // offsets of the other property-indexed values.
            let declaration =
                parse_single_property_declaration(property_id, &value.str(), parser_context);
            let offset = if count == 1 {
                1.0
            } else {
                i as f64 / (count - 1) as f64
            };
            declarations.push((offset, declaration));
        }
    }
    Ok(declarations)
}

fn keyframe_string(cx: &mut JSContext, value: HandleValue) -> Fallible<DOMString> {
    match DOMString::from_jsval(cx, value, StringificationBehavior::Default) {
        Ok(ConversionResult::Success(s)) => Ok(s),
        Ok(ConversionResult::Failure(_)) => {
            Err(Error::Type(c"Expected a CSS keyframe value".to_owned()))
        }
        Err(_) => Err(Error::JSFailed),
    }
}

fn process_property_indexed(
    cx: &mut JSContext,
    document: &Document,
    input: HandleValue,
) -> Fallible<Vec<Keyframe>> {
    let Ok(ConversionResult::Success(options)) =
        BasePropertyIndexedKeyframe::from_jsval(cx, input, ())
    else {
        return Err(Error::JSFailed);
    };
    let offsets = match options.offset.flatten() {
        None => Vec::new(),
        Some(DoubleOrDoubleOrNullSequence::Double(value)) => vec![Some(value)],
        Some(DoubleOrDoubleOrNullSequence::DoubleOrNullSequence(values)) => values,
    };
    let easings = match options.easing {
        None => Vec::new(),
        Some(StringOrStringSequence::String(value)) => vec![value],
        Some(StringOrStringSequence::StringSequence(values)) => values,
    };
    let composites = match options.composite {
        None => Vec::new(),
        Some(CompositeList::CompositeOperationOrAuto(value)) => vec![value],
        Some(CompositeList::CompositeOperationOrAutoSequence(values)) => values,
    };
    rooted!(&in(cx) let object = input.to_object());
    let url = document.url().into_url().into();
    let mut context =
        parser_context_for_document(document, CssRuleType::Style, ParsingMode::DEFAULT, &url);
    let mut decls = get_property_declarations(cx, object.handle(), &mut context, true)?;
    let easings = easings
        .iter()
        .map(|easing| AnimationEffect::parse_easing(document, easing))
        .collect::<Fallible<Vec<_>>>()?;
    decls.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut frames: Vec<Keyframe> = Vec::new();
    for (offset, decl) in decls {
        if let Some(frame) = frames.last_mut()
            && frame.computed_offset == offset
        {
            frame.declarations.extend(decl);
            continue;
        }
        let i = frames.len();
        frames.push(Keyframe {
            computed_offset: offset,
            // The distributed position is for merging property lists.
            // An omitted author offset must remain null when spacing frames.
            offset: None,
            easing_function: easings
                .get(i % easings.len().max(1))
                .cloned()
                .unwrap_or(TimingFunction::Keyword(TimingKeyword::Linear)),
            composite: composites
                .get(i % composites.len().max(1))
                .copied()
                .unwrap_or(CompositeOperationOrAuto::Auto),
            declarations: decl.into_iter().collect(),
        });
    }
    for (frame, offset) in frames.iter_mut().zip(offsets) {
        frame.offset = offset;
    }
    Ok(frames)
}

/// Parses `input` as a value for `property`, returning `None` on failure.
fn parse_single_property_declaration(
    property: NonCustomPropertyId,
    input: &str,
    parser_context: &mut ParserContext<'_>,
) -> Option<KeyframePropertyDeclaration> {
    let mut declaration = SourcePropertyDeclaration::default();
    let mut parser = Parser::new(input);

    // TODO: Consider reporting parse errors somewhere useful, like the devtools console.
    parser
        .parse_entirely(|parser| {
            PropertyDeclaration::parse_into(
                &mut declaration,
                PropertyId::NonCustom(property),
                parser_context,
                parser,
            )
        })
        .ok()?;

    let mut block = PropertyDeclarationBlock::new();
    block.extend(declaration.drain(), Importance::Normal);

    Some(KeyframePropertyDeclaration {
        property_id: PropertyId::NonCustom(property),
        block,
    })
}

/// This is the inverse of <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>.
fn lookup_css_property_by_idl_attribute_name(attribute_name: &str) -> Option<NonCustomPropertyId> {
    // TODO: Step 1. If property follows the <custom-property-name> production, return property.

    // Step 4. Otherwise, return the result of applying the CSS property to IDL attribute algorithm
    // [CSSOM] to property.
    static IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE: LazyLock<
        FxHashMap<String, NonCustomPropertyId>,
    > = LazyLock::new(|| {
        log::debug!("Initializing map from IDL attribute names to CSS properties");

        NonCustomPropertyId::iter()
            .filter(|non_custom_property| non_custom_property.is_animatable())
            .filter(|non_custom_property| {
                non_custom_property
                    .to_property_id()
                    .enabled_for_all_content()
            })
            .map(|non_custom_property| {
                let idl_attribute_name =
                    animation_property_name_to_idl_attribute_name(non_custom_property.name());
                (idl_attribute_name, non_custom_property)
            })
            .collect()
    });
    IDL_ATTRIBUTE_TO_ANIMATED_PROPERTY_LOOKUP_TABLE
        .get(attribute_name)
        .copied()
}

/// <https://drafts.csswg.org/web-animations-1/#animation-property-name-to-idl-attribute-name>
///
/// # Panics
/// Panics when the property name is empty or consists only of `-` characters.
/// In general it is assumed that `property_name` is a CSS property.
fn animation_property_name_to_idl_attribute_name(property_name: &str) -> String {
    match property_name {
        "float" => return "cssFloat".to_owned(),
        "offset" => return "cssOffset".to_owned(),
        _ => (),
    }
    let mut idl_attribute_name = String::with_capacity(property_name.len());

    let mut chunks = property_name.split('-');
    let Some(first_chunk) = chunks.next() else {
        unreachable!("CSS property name should not consist only of dashes");
    };
    idl_attribute_name.push_str(first_chunk);
    for chunk in chunks {
        let mut characters = chunk.chars();
        let Some(to_capitalize) = characters.next() else {
            continue;
        };
        idl_attribute_name.push(to_capitalize.to_ascii_uppercase());
        idl_attribute_name.push_str(characters.as_str());
    }

    idl_attribute_name
}
