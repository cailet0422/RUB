/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::rc::Rc;

use super::operator_dictionary::{self, Form};

use app_units::Au;
use dom_struct::dom_struct;
use html5ever::{LocalName, Prefix, local_name, ns};
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::codegen::GenericBindings::ElementBinding::ScrollLogicalPosition;
use script_bindings::codegen::GenericBindings::WindowBinding::ScrollBehavior;
use script_bindings::str::DOMString;
use style::context::{SharedStyleContext, TreeCountingCaches};
use style::dom::DummyElementContext;
use style::parser::{Parse, ParserContext};
use style::properties::{ComputedValues, PropertyDeclaration, StyleBuilder, longhands};
use style::rule_cache::RuleCacheConditions;
use style::rule_tree::RuleCascadeFlags;
use style::stylesheets::container_rule::ContainerSizeQuery;
use style::stylesheets::{CssRuleType, Origin, UrlExtraData};
use style::values::computed::{Context, LengthPercentage, ToComputedValue};
use style::values::generics::NonNegative;
use style::values::specified::{FontSize, Integer, Length, MathDepth, MathStyle, Size, TextTransform};
use style_traits::ParsingMode;
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::HTMLOrSVGOrMathMLElementBinding::FocusOptions;
use crate::dom::bindings::codegen::Bindings::MathMLElementBinding::MathMLElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, LayoutDom, MutNullableDom};
use crate::dom::css::cssstyledeclaration::CSSStyleDeclaration;
use crate::dom::document::Document;
use crate::dom::document::focus::FocusableArea;
use crate::dom::domstringmap::DOMStringMap;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element};
use crate::dom::node::focus::FocusTrigger;
use crate::dom::node::virtualmethods::VirtualMethods;
use crate::dom::node::{Node, NodeDamage, NodeTraits};
use crate::dom::window::scrolling_box::{ScrollAxisState, ScrollRequirement};

#[dom_struct]
pub(crate) struct MathMLElement {
    element: Element,
    dataset: MutNullableDom<DOMStringMap>,
    style_decl: MutNullableDom<CSSStyleDeclaration>,
}

/// <https://w3c.github.io/mathml-core/#dom-mathmlelement>
impl MathMLElement {
    pub(crate) fn new_inherited(
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> MathMLElement {
        MathMLElement {
            element: Element::new_inherited_with_state(
                ElementState::empty(),
                tag_name,
                ns!(mathml),
                prefix,
                document,
            ),
            dataset: Default::default(),
            style_decl: Default::default(),
        }
    }

    pub(crate) fn new(
        cx: &mut JSContext,
        tag_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<MathMLElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(MathMLElement::new_inherited(tag_name, prefix, document)),
            document,
            proto,
        )
    }

    fn as_element(&self) -> &Element {
        self.upcast::<Element>()
    }
}

impl VirtualMethods for MathMLElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.as_element() as &dyn VirtualMethods)
    }

    fn attribute_mutated(
        &self,
        cx: &mut JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        self.super_type()
            .unwrap()
            .attribute_mutated(cx, attr, mutation);

        let element = self.as_element();
        // CSS can mask ascent changes. Operator gaps belong to the math
        // row, so the affected box must also be rebuilt after mutation.
        if *attr.namespace() == ns!() && matches!(
            (element.local_name(), attr.local_name()),
            (&local_name!("mspace"), &local_name!("height")) |
            (&local_name!("mo"), &local_name!("form") | &local_name!("lspace") | &local_name!("rspace")) |
            (&local_name!("mfrac"), &local_name!("linethickness"))
        ) {
            self.upcast::<Node>().dirty(cx.no_gc(), NodeDamage::Other);
        }
        if let (&local_name!("nonce"), mutation) = (attr.local_name(), mutation) {
            match mutation {
                AttributeMutation::Set(..) => {
                    let nonce = &**attr.value();
                    element.update_nonce_internal_slot(nonce.to_owned(), cx.no_gc());
                },
                AttributeMutation::Removed => {
                    element.update_nonce_internal_slot(String::new(), cx.no_gc());
                },
            }
        }
    }

    fn attribute_affects_presentational_hints(&self, attr: AttrRef<'_>) -> bool {
        match attr.local_name() {
            &local_name!("width") | &local_name!("height") | &local_name!("depth")
                if *self.as_element().local_name() == local_name!("mspace") => true,
            &local_name!("displaystyle") |
            &local_name!("scriptlevel") |
            &local_name!("mathvariant") |
            &local_name!("mathcolor") |
            &local_name!("mathbackground") |
            &local_name!("mathsize") |
            &local_name!("dir") => true,
            _ => self
                .super_type()
                .unwrap()
                .attribute_affects_presentational_hints(attr),
        }
    }
}

impl<'dom> LayoutDom<'dom, MathMLElement> {
    /// Synthesizes presentational hints for MathML attributes that map directly to CSS properties.
    /// <https://w3c.github.io/mathml-core/#css-styling>
    /// <https://w3c.github.io/mathml-core/#global-attributes>
    pub(crate) fn synthesize_presentational_hints(
        self,
        document: LayoutDom<'dom, Document>,
        push: &mut impl FnMut(PropertyDeclaration),
    ) {
        // <https://w3c.github.io/mathml-core/#dfn-displaystyle>
        let element = self.upcast::<Element>();
        if let Some(value) = element.get_attr_val_for_layout(&ns!(), &local_name!("displaystyle")) {
            if value.eq_ignore_ascii_case("true") {
                push(PropertyDeclaration::MathStyle(MathStyle::Normal));
            } else if value.eq_ignore_ascii_case("false") {
                push(PropertyDeclaration::MathStyle(MathStyle::Compact));
            }
        }

        // <https://w3c.github.io/mathml-core/#dfn-mathvariant>
        if *element.local_name() == local_name!("mi") &&
            element
                .get_attr_val_for_layout(&ns!(), &local_name!("mathvariant"))
                .is_some_and(|value| value.eq_ignore_ascii_case("normal"))
        {
            push(PropertyDeclaration::TextTransform(TextTransform::none()));
        }

        // A sign means an increment relative to the inherited depth, including
        // for +0 and -0. Do not accept CSS syntax or trailing characters here.
        // <https://w3c.github.io/mathml-core/#dfn-scriptlevel>
        if let Some(value) = element.get_attr_val_for_layout(&ns!(), &local_name!("scriptlevel")) &&
            let Ok(level) = value.parse::<i32>()
        {
            let level = Integer::new(level);
            let depth = if value.starts_with(['+', '-']) {
                MathDepth::Add(level)
            } else {
                MathDepth::Absolute(level)
            };
            push(PropertyDeclaration::MathDepth(depth));
        }

        let url_data = UrlExtraData(document.url_for_layout().get_arc());
        let parsing_mode =
            ParsingMode::ALLOW_UNITLESS_LENGTH | ParsingMode::ALLOW_ALL_NUMERIC_VALUES;

        let mut parser_context = ParserContext::new(
            Origin::Author,
            &url_data,
            Some(CssRuleType::Style),
            parsing_mode,
            document.quirks_mode(),
            Default::default(),
            None,
            None,
            Default::default(),
        );

        if *element.local_name() == local_name!("mspace") {
            parser_context.parsing_mode = ParsingMode::DEFAULT;
            self.space_hints(&parser_context, push);
            parser_context.parsing_mode = parsing_mode;
        }

        // Standard MathML Core presentational hints
        // https://w3c.github.io/mathml-core/#dfn-mathcolor
        // https://w3c.github.io/mathml-core/#dfn-mathbackground
        // > In that case, the user agent is expected to treat
        // > these attributes as a presentational hint setting the element's
        // > color and background-color properties to the corresponding values.
        self.parse_mathml_attribute(
            &parser_context,
            local_name!("mathcolor"),
            longhands::color::parse_declared,
            push,
        );
        self.parse_mathml_attribute(
            &parser_context,
            local_name!("mathbackground"),
            longhands::background_color::parse_declared,
            push,
        );

        // https://w3c.github.io/mathml-core/#dfn-mathsize
        // > In that case, the user agent is expected to treat
        // > the attribute as a presentational hint setting the element's
        // > font-size property to the corresponding value.
        // We should only accept <length-percentage> value.
        self.parse_mathml_attribute_matching(
            &parser_context,
            local_name!("mathsize"),
            |decl| {
                matches!(
                    decl,
                    PropertyDeclaration::FontSize(size)
                        if matches!(size, FontSize::Length(..))
                )
            },
            longhands::font_size::parse_declared,
            push,
        );
        // https://w3c.github.io/mathml-core/#dfn-dir
        // > if present, must be an ASCII case-insensitive match to ltr or rtl.
        // > In that case, the user agent is expected to treat
        // > the attribute as a presentational hint setting the element's
        // > direction property to the corresponding value.
        self.parse_mathml_attribute(
            &parser_context,
            local_name!("dir"),
            longhands::direction::parse_declared,
            push,
        );
    }

    /// <https://w3c.github.io/mathml-core/#space-mspace>
    /// Reject percentages and non-length CSS values before generating hints.
    /// Height and depth set the CSS height together. An author rule can
    /// override that property without changing the requested baseline.
    fn space_hints(
        self,
        context: &ParserContext,
        push: &mut impl FnMut(PropertyDeclaration),
    ) {
        let element = self.upcast::<Element>();
        if let Some(width) = element.get_attr_val_for_layout(&ns!(), &local_name!("width")) &&
            let Ok(length) = cssparser::Parser::new(width)
                .parse_entirely(|input| Length::parse_non_negative(context, input))
        {
            push(PropertyDeclaration::Width(Size::LengthPercentage(NonNegative(length.into()))));
        }

        let length_attr = |name: &LocalName| {
            element.get_attr_val_for_layout(&ns!(), name).filter(|value| {
                cssparser::Parser::new(value)
                    .parse_entirely(|input| Length::parse(context, input))
                    .is_ok()
            })
        };
        let height = length_attr(&local_name!("height"));
        let depth = length_attr(&local_name!("depth"));
        let sum;
        let value = match (height, depth) {
            (Some(height), Some(depth)) => {
                sum = format!("calc( {height} + {depth} )");
                sum.as_str()
            },
            (Some(length), None) | (None, Some(length)) => length,
            (None, None) => return,
        };
        if let Ok(height) = cssparser::Parser::new(value)
            .parse_entirely(|input| longhands::height::parse_declared(context, input))
        {
            push(height);
        }
    }

    pub(crate) fn requested_space_ascent(
        self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
    ) -> Au {
        let element = self.upcast::<Element>();
        let Some(value) = element.get_attr_val_for_layout(&ns!(), &local_name!("height")) else {
            return Au(0);
        };
        self.resolve_space_lengths(shared, style, [Some(value)])[0]
            .unwrap_or(Au(0))
            .max(Au(0))
    }

    /// <https://w3c.github.io/mathml-core/#dictionary-based-attributes>
    /// Resolve percentages against dictionary values. Lengths and default
    /// spacing both use the core operator's font, even inside a larger box.
    pub(crate) fn operator_gaps(
        self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
        content: &[char],
        implicit_form: Form,
    ) -> [Au; 2] {
        let element = self.upcast::<Element>();
        let explicit_form = element.get_attr_val_for_layout(&ns!(), &local_name!("form"))
            .and_then(Form::parse);
        let em = Au::from(style.get_font().font_size.computed_size());
        let defaults = operator_dictionary::spacing(content, explicit_form, implicit_form)
            .map(|units| em.scale_by(f32::from(units) / 18.0));
        let leading = element.get_attr_val_for_layout(&ns!(), &local_name!("lspace"));
        let trailing = element.get_attr_val_for_layout(&ns!(), &local_name!("rspace"));
        if leading.is_none() && trailing.is_none() {
            return defaults;
        }
        self.with_length_context(shared, style, |parser, context| {
            use style::values::specified::LengthPercentage as Specified;
            let mut gaps = defaults;
            for (value, gap) in [leading, trailing].into_iter().zip(&mut gaps) {
                let Some(value) = value else { continue };
                let Ok(length) = cssparser::Parser::new(value)
                    .parse_entirely(|input| Specified::parse(parser, input)) else { continue };
                if !matches!(length, Specified::Calc(_)) {
                    *gap = length.to_computed_value(context).to_used_value(*gap);
                }
            }
            gaps
        })
    }

    fn resolve_space_lengths<const N: usize>(
        self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
        values: [Option<&str>; N],
    ) -> [Option<Au>; N] {
        self.with_length_context(shared, style, |parser, context| {
            values.map(|value| {
                let length = cssparser::Parser::new(value?)
                    .parse_entirely(|input| Length::parse(parser, input))
                    .ok()?;
                Some(Au::from(length.to_computed_value(context)))
            })
        })
    }

    /// <https://w3c.github.io/mathml-core/#fractions-mfrac>
    /// Percentages resolve against the font's default rule thickness at layout.
    pub(crate) fn fraction_rule(
        self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
    ) -> LengthPercentage {
        let element = self.upcast::<Element>();
        let Some(value) = element.get_attr_val_for_layout(&ns!(), &local_name!("linethickness")) else {
            return LengthPercentage::hundred_percent();
        };
        self.with_length_context(shared, style, |parser, context| {
            // The MathML attribute accepts a length or percentage token.
            // CSS math functions remain available on CSS declarations.
            use style::values::specified::LengthPercentage as Specified;
            match cssparser::Parser::new(value).parse_entirely(|input| Specified::parse(parser, input)) {
                Ok(Specified::Calc(_)) | Err(_) => LengthPercentage::hundred_percent(),
                Ok(specified) => specified.to_computed_value(context),
            }
        })
    }

    fn with_length_context<T>(
        self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
        resolve: impl FnOnce(&ParserContext<'_>, &Context<'_>) -> T,
    ) -> T {
        let document = self.upcast::<Node>().owner_doc_for_layout();
        let url_data = UrlExtraData(document.url_for_layout().get_arc());
        let parser = ParserContext::new(
            Origin::Author,
            &url_data,
            Some(CssRuleType::Style),
            ParsingMode::DEFAULT,
            document.quirks_mode(),
            Default::default(),
            None,
            None,
            Default::default(),
        );
        let stylist = shared.stylist;
        let builder = StyleBuilder::for_derived_style(stylist.device(), Some(stylist), style, None);
        let mut conditions = RuleCacheConditions::default();
        let mut caches = TreeCountingCaches::default();
        let context = Context::new(
            builder,
            stylist.quirks_mode(),
            &mut conditions,
            ContainerSizeQuery::none(),
            RuleCascadeFlags::empty(),
            &DummyElementContext,
            &mut caches,
        );
        resolve(&parser, &context)
    }

    fn parse_mathml_attribute<F>(
        self,
        parser_context: &ParserContext,
        attr_name: LocalName,
        parse: F,
        push: &mut impl FnMut(PropertyDeclaration),
    ) where
        F: for<'i> FnOnce(
            &ParserContext,
            &mut cssparser::Parser<'i>,
        ) -> Result<PropertyDeclaration, style_traits::ParseError>,
    {
        self.parse_mathml_attribute_matching(parser_context, attr_name, |_| true, parse, push)
    }

    fn parse_mathml_attribute_matching<P, F>(
        self,
        parser_context: &ParserContext,
        attr_name: LocalName,
        predicate: P,
        parse: F,
        push: &mut impl FnMut(PropertyDeclaration),
    ) where
        P: FnOnce(&PropertyDeclaration) -> bool,
        F: for<'i> FnOnce(
            &ParserContext,
            &mut cssparser::Parser<'i>,
        ) -> Result<PropertyDeclaration, style_traits::ParseError>,
    {
        let element = self.upcast::<Element>();
        if let Some(value) = element.get_attr_val_for_layout(&ns!(), &attr_name) {
            let mut parser = cssparser::Parser::new(value);
            if let Ok(property) =
                parser.parse_entirely(|parse_input| parse(parser_context, parse_input)) &&
                predicate(&property)
            {
                push(property);
            }
        }
    }
}

impl MathMLElementMethods<crate::DomTypeHolder> for MathMLElement {
    /// <https://drafts.csswg.org/css-typed-om/#dom-elementcssinlinestyle-attributestylemap>
    fn AttributeStyleMap(
        &self,
        cx: &mut JSContext,
    ) -> DomRoot<crate::dom::stylepropertymap::StylePropertyMap> {
        self.upcast::<Element>().inline_style_map(cx, &self.style_decl)
    }

    /// <https://drafts.csswg.org/cssom/#dom-elementcssinlinestyle-style>
    fn Style(&self, cx: &mut JSContext) -> DomRoot<CSSStyleDeclaration> {
        self.upcast::<Element>()
            .inline_style_declaration(cx, &self.style_decl)
    }

    global_event_handlers!();

    /// <https://html.spec.whatwg.org/multipage/#dom-dataset>
    fn Dataset(&self, cx: &mut JSContext) -> DomRoot<DOMStringMap> {
        self.dataset
            .or_init(|| DOMStringMap::new(cx, self.upcast()))
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-noncedelement-nonce>
    fn Nonce(&self) -> DOMString {
        self.as_element().nonce_value().into()
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-noncedelement-nonce>
    fn SetNonce(&self, cx: &mut JSContext, value: DOMString) {
        self.as_element()
            .update_nonce_internal_slot(String::from(value), cx.no_gc());
    }

    // <https://html.spec.whatwg.org/multipage/#dom-fe-autofocus>
    make_bool_getter!(Autofocus, "autofocus");

    // <https://html.spec.whatwg.org/multipage/#dom-fe-autofocus>
    make_bool_setter!(SetAutofocus, "autofocus");

    /// <https://html.spec.whatwg.org/multipage/#dom-focus>
    fn Focus(&self, cx: &mut JSContext, options: &FocusOptions) {
        if !self
            .upcast::<Node>()
            .run_the_focusing_steps(cx, None, FocusTrigger::Script)
        {
            return;
        }

        if !options.preventScroll {
            let scroll_axis = ScrollAxisState {
                position: ScrollLogicalPosition::Center,
                requirement: ScrollRequirement::IfNotVisible,
            };
            self.upcast::<Element>().scroll_into_view_with_options(
                cx,
                ScrollBehavior::Auto,
                scroll_axis,
                scroll_axis,
                None,
                None,
            );
        }
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-blur>
    fn Blur(&self, cx: &mut JSContext) {
        if !self.as_element().focus_state() {
            return;
        }
        self.owner_document().focus_handler().focus(
            cx,
            &FocusableArea::Viewport,
            FocusTrigger::Script,
        );
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-tabindex>
    fn TabIndex(&self) -> i32 {
        self.element.tab_index()
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-tabindex>
    fn SetTabIndex(&self, cx: &mut JSContext, tab_index: i32) {
        self.element
            .set_attribute(cx, &local_name!("tabindex"), tab_index.into());
    }
}
