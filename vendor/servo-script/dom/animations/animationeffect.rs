/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use crate::dom::bindings::root::MutNullableDom;
use cssparser::Parser;
use dom_struct::dom_struct;
use js::context::NoGC;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::AnimationEffectBinding::{
    AnimationEffectMethods, ComputedEffectTiming, EffectTiming, FillMode, OptionalEffectTiming,
    PlaybackDirection,
};
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::error::{Error, Fallible};
use script_bindings::num::Finite;
use script_bindings::reflector::Reflector;
use script_bindings::root::Dom;
use script_bindings::str::DOMString;
use style::parser::Parse;
use style::stylesheets::CssRuleType;
use style::values::generics::easing::{BeforeFlag, TimingKeyword};
use style::values::specified::TimingFunction;
use style_traits::{ParsingMode, ToCss};

use crate::css::css::parser_context_for_document;
use crate::dom::Window;
use crate::dom::animation::Animation;
use crate::dom::bindings::codegen::UnionTypes::UnrestrictedDoubleOrString;

/// <https://drafts.csswg.org/web-animations-1/#animationeffect>
#[dom_struct]
pub(crate) struct AnimationEffect {
    reflector: Reflector,

    /// The window that this `AnimationEffect` was constructed in.
    window: Dom<Window>,
    animation: MutNullableDom<Animation>,

    specified_timing_properties: DomRefCell<SpecifiedTimingProperties>,
}

#[derive(Clone, JSTraceable, MallocSizeOf)]
struct SpecifiedTimingProperties {
    /// <https://drafts.csswg.org/web-animations-1/#start-delay>
    start_delay: Finite<f64>,

    /// <https://drafts.csswg.org/web-animations-1/#end-delay>
    end_delay: Finite<f64>,

    /// <https://drafts.csswg.org/web-animations-1/#fill-mode>
    fill_mode: FillMode,

    /// <https://drafts.csswg.org/web-animations-1/#iteration-count>
    iteration_count: f64,

    /// <https://drafts.csswg.org/web-animations-1/#iteration-start>
    iteration_start: Finite<f64>,

    /// <https://drafts.csswg.org/web-animations-1/#iteration-duration>
    iteration_duration: IterationDurationOrAuto,

    /// <https://drafts.csswg.org/web-animations-1/#playback-direction>
    playback_direction: PlaybackDirection,

    /// <https://drafts.csswg.org/css-easing-2/#easing-function>
    #[no_trace]
    easing_function: style::values::computed::TimingFunction,
}

impl AnimationEffect {
    pub(crate) fn new_inherited(window: &Window) -> Self {
        Self {
            reflector: Reflector::new(),
            window: Dom::from_ref(window),
            animation: Default::default(),

            specified_timing_properties: DomRefCell::new(SpecifiedTimingProperties {
                start_delay: Default::default(),
                end_delay: Default::default(),
                fill_mode: FillMode::Auto,
                iteration_count: 1.0,
                iteration_start: Default::default(),
                iteration_duration: IterationDurationOrAuto::Auto,
                playback_direction: PlaybackDirection::Normal,
                easing_function: style::values::computed::TimingFunction::Keyword(
                    TimingKeyword::Linear,
                ),
            }),
        }
    }

    pub(crate) fn set_css_timing(&self, timing: &crate::dom::cssplayback::CssTiming) {
        let mut properties = self.specified_timing_properties.borrow_mut();
        properties.start_delay = Finite::wrap(timing.delay);
        properties.iteration_duration = IterationDurationOrAuto::Duration(timing.duration);
        properties.fill_mode = timing.fill;
        properties.iteration_count = timing.iterations;
        properties.playback_direction = timing.direction;
    }

    pub(crate) fn copy_timing_from(&self, source: &Self) {
        *self.specified_timing_properties.borrow_mut() =
            source.specified_timing_properties.borrow().clone();
    }

    pub(crate) fn animation(&self) -> &MutNullableDom<Animation> {
        &self.animation
    }

    pub(crate) fn window(&self) -> &Window {
        &self.window
    }

    pub(crate) fn parse_easing(
        document: &crate::dom::document::Document,
        input: &DOMString,
    ) -> Fallible<style::values::computed::TimingFunction> {
        let url = document.url().into_url().into();
        let context =
            parser_context_for_document(document, CssRuleType::Style, ParsingMode::DEFAULT, &url);
        let text = input.str();
        let mut parser = Parser::new(&text);
        parser
            .parse_entirely(|p| TimingFunction::parse(&context, p))
            .map(|easing| easing.to_computed_value_without_context())
            .map_err(|_| Error::Type(c"Invalid animation easing".to_owned()))
    }

    // Time-based effects start at local zero. The delay positions the
    // active interval relative to that origin, independently of the
    // associated animation's start time on its document timeline.
    const EFFECT_START_MS: f64 = 0.0;

    fn active_duration(&self) -> f64 {
        let timing = self.specified_timing_properties.borrow();
        let duration = timing.iteration_duration.computed_value();
        if duration == 0.0 || timing.iteration_count == 0.0 {
            return 0.0;
        }
        duration * timing.iteration_count
    }

    pub(crate) fn end_time(&self) -> f64 {
        let timing = self.specified_timing_properties.borrow();
        (*timing.start_delay + self.active_duration() + *timing.end_delay)
            .max(Self::EFFECT_START_MS)
    }

    /// Resolve the phase, fill, iteration and directed progress in order.
    /// None is an out-of-effect sample, not the initial keyframe.
    /// <https://drafts.csswg.org/web-animations-1/#calculating-the-transformed-progress>
    pub(crate) fn progress(&self) -> Option<(f64, f64)> {
        let animation = self.animation.get()?;
        let time = animation.local_time()?;
        let timing = self.specified_timing_properties.borrow();
        let delay = *timing.start_delay;
        let active = self.active_duration();
        let end = self.end_time();
        let start_boundary = delay.clamp(Self::EFFECT_START_MS, end);
        let end_boundary = (delay + active).clamp(Self::EFFECT_START_MS, end);
        let before = time < start_boundary || (time == start_boundary && animation.backwards());
        let after = time > end_boundary || (time == end_boundary && !animation.backwards());
        if (before && !matches!(timing.fill_mode, FillMode::Backwards | FillMode::Both))
            || (after && !matches!(timing.fill_mode, FillMode::Forwards | FillMode::Both))
        {
            return None;
        }
        let elapsed = (time - delay).clamp(0.0, active);
        let duration = timing.iteration_duration.computed_value();
        let overall = *timing.iteration_start
            + if duration > 0.0 {
                elapsed / duration
            } else if before {
                0.0
            } else {
                timing.iteration_count
            };
        let mut simple = if overall.is_finite() {
            overall.fract()
        } else {
            timing.iteration_start.fract()
        };
        if simple == 0.0 && elapsed == active && !before && timing.iteration_count != 0.0 {
            simple = 1.0;
        }
        let iteration = if simple == 1.0 {
            (overall.floor() - 1.0).max(0.0)
        } else {
            overall.floor()
        };
        let odd = iteration % 2.0 == 1.0;
        let reversed = match timing.playback_direction {
            PlaybackDirection::Normal => false,
            PlaybackDirection::Reverse => true,
            PlaybackDirection::Alternate => odd,
            PlaybackDirection::Alternate_reverse => !odd,
        };
        let directed = if reversed { 1.0 - simple } else { simple };
        let flag = if (before && !reversed) || (after && reversed) {
            BeforeFlag::Set
        } else {
            BeforeFlag::Unset
        };
        let progress = timing
            .easing_function
            .calculate_output(directed, flag, 1e-7);
        progress.is_finite().then_some((iteration, progress))
    }

    /// <https://drafts.csswg.org/web-animations-1/#update-the-timing-properties-of-an-animation-effect>
    pub(crate) fn update_the_timing_properties(
        &self,
        input: &OptionalEffectTiming,
    ) -> Fallible<()> {
        // Step 1. If the iterationStart member of input exists and is less than zero,
        // throw a TypeError and abort this procedure.
        if input
            .iterationStart
            .is_some_and(|iteration_start| *iteration_start < 0.0)
        {
            return Err(Error::Type(
                c"Negative values for iterationStart are not allowed".to_owned(),
            ));
        }

        // Step 2. If the iterations member of input exists, and is less than zero or is the value NaN,
        // throw a TypeError and abort this procedure.
        if input
            .iterations
            .is_some_and(|iterations| iterations < 0.0 || iterations.is_nan())
        {
            return Err(Error::Type(
                c"\"iterations\" must be a positive number".to_owned(),
            ));
        }

        // Step 3. If the duration member of input exists, and is less than zero, is the value NaN,
        // or is a string other than the lowercase auto, throw a TypeError and abort this procedure.
        let Ok(duration) = input
            .duration
            .as_ref()
            .map(|duration| match duration {
                UnrestrictedDoubleOrString::UnrestrictedDouble(double) => {
                    if *double < 0.0 || double.is_nan() {
                        Err(())
                    } else {
                        Ok(IterationDurationOrAuto::Duration(*double))
                    }
                }
                UnrestrictedDoubleOrString::String(string) => {
                    if string == "auto" {
                        Ok(IterationDurationOrAuto::Auto)
                    } else {
                        Err(())
                    }
                }
            })
            .transpose()
        else {
            return Err(Error::Type(
                c"\"duration\" must be a positive number".to_owned(),
            ));
        };

        // Step 4. If the easing member of input exists but cannot be parsed using the <easing-function> production [CSS-EASING-1],
        // throw a TypeError and abort this procedure.
        let easing = input
            .easing
            .as_ref()
            .map(|v| Self::parse_easing(&self.window.Document(), v))
            .transpose()?;

        // Step 5. Assign each member that exists in input to the corresponding timing property of effect as follows:
        // delay → start delay
        let mut specified_timing_properties = self.specified_timing_properties.borrow_mut();
        if let Some(start_delay) = input.delay {
            specified_timing_properties.start_delay = start_delay;
        }

        // endDelay → end delay
        if let Some(end_delay) = input.endDelay {
            specified_timing_properties.end_delay = end_delay;
        }

        // fill → fill mode
        if let Some(fill) = input.fill {
            specified_timing_properties.fill_mode = fill;
        }

        // iterationStart → iteration start
        if let Some(iteration_start) = input.iterationStart {
            specified_timing_properties.iteration_start = iteration_start;
        }

        // iterations → iteration count
        if let Some(iterations) = input.iterations {
            specified_timing_properties.iteration_count = iterations;
        }

        // duration → iteration duration
        if let Some(duration) = duration {
            specified_timing_properties.iteration_duration = duration;
        }

        // direction → playback direction
        if let Some(direction) = input.direction {
            specified_timing_properties.playback_direction = direction;
        }

        // easing → easing function
        if let Some(easing) = easing {
            specified_timing_properties.easing_function = easing;
        }
        Ok(())
    }
}

impl AnimationEffectMethods<crate::DomTypeHolder> for AnimationEffect {
    /// <https://drafts.csswg.org/web-animations-1/#dom-animationeffect-gettiming>
    fn GetTiming(&self) -> EffectTiming {
        // > Returns the specified timing properties for this animation effect.
        let specified_timing_properties = self.specified_timing_properties.borrow();
        EffectTiming {
            delay: specified_timing_properties.start_delay,
            direction: specified_timing_properties.playback_direction,
            duration: specified_timing_properties.iteration_duration.into(),
            easing: specified_timing_properties
                .easing_function
                .to_css_string()
                .into(),
            endDelay: specified_timing_properties.end_delay,
            fill: specified_timing_properties.fill_mode,
            iterationStart: specified_timing_properties.iteration_start,
            iterations: specified_timing_properties.iteration_count,
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animationeffect-getcomputedtiming>
    fn GetComputedTiming(&self) -> ComputedEffectTiming {
        // > Returns the calculated timing properties for this animation effect.
        let specified_timing_properties = self.specified_timing_properties.borrow();

        // > while getTiming() can return the string auto, getComputedTiming() must return a number
        // > corresponding to the calculated value of the iteration duration as defined in the description
        // > of the duration member of the EffectTiming interface.
        // > In this level of the specification, that simply means that an auto value is replaced by zero.
        let computed_duration = specified_timing_properties
            .iteration_duration
            .computed_value();

        // > likewise, while getTiming() can return the string auto, getComputedTiming() must return the
        // > specific FillMode used for timing calculations as defined in the description of the fill
        // > member of the EffectTiming interface.
        // > In this level of the specification, that simply means that an auto value is replaced by the none FillMode.
        let computed_fill_mode = if specified_timing_properties.fill_mode == FillMode::Auto {
            FillMode::None
        } else {
            specified_timing_properties.fill_mode
        };

        let sample = self.progress();
        let local = self
            .animation
            .get()
            .and_then(|animation| animation.local_time());
        ComputedEffectTiming {
            parent: EffectTiming {
                delay: specified_timing_properties.start_delay,
                direction: specified_timing_properties.playback_direction,
                duration: UnrestrictedDoubleOrString::UnrestrictedDouble(computed_duration),
                easing: specified_timing_properties
                    .easing_function
                    .to_css_string()
                    .into(),
                endDelay: specified_timing_properties.end_delay,
                fill: computed_fill_mode,
                iterationStart: specified_timing_properties.iteration_start,
                iterations: specified_timing_properties.iteration_count,
            },
            startTime: Some(Self::EFFECT_START_MS),
            endTime: Some(self.end_time()),
            activeDuration: Some(self.active_duration()),
            localTime: Some(local.and_then(Finite::new)),
            progress: Some(sample.and_then(|(_, progress)| Finite::new(progress))),
            currentIteration: Some(sample.map(|(iteration, _)| iteration)),
        }
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-animationeffect-updatetiming>
    fn UpdateTiming(&self, no_gc: &NoGC, timing: &OptionalEffectTiming) -> Fallible<()> {
        // > Updates the specified timing properties of this animation effect by performing the procedure
        // > to update the timing properties of an animation effect passing the timing parameter as input.
        self.update_the_timing_properties(timing)?;
        if let Some(animation) = self.animation.get() {
            animation.refresh(no_gc);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, JSTraceable, MallocSizeOf)]
enum IterationDurationOrAuto {
    Duration(f64),
    Auto,
}

impl IterationDurationOrAuto {
    fn computed_value(&self) -> f64 {
        match self {
            IterationDurationOrAuto::Auto => 0.0,
            IterationDurationOrAuto::Duration(double) => *double,
        }
    }
}

impl From<IterationDurationOrAuto> for UnrestrictedDoubleOrString {
    fn from(value: IterationDurationOrAuto) -> Self {
        match value {
            IterationDurationOrAuto::Auto => {
                UnrestrictedDoubleOrString::String(DOMString::from_static("auto"))
            }
            IterationDurationOrAuto::Duration(double) => {
                UnrestrictedDoubleOrString::UnrestrictedDouble(double)
            }
        }
    }
}
