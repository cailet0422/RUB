/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![expect(unsafe_code)]
#![deny(missing_docs)]

use std::fmt;
use std::hash::Hash;

use app_units::Au;
use html5ever::{LocalName, Namespace, local_name, ns};
use layout_api::{
    LayoutDataTrait, LayoutElement, LayoutNode, LayoutNodeType, PseudoElementChain, StyleData,
};
use servo_arc::Arc;
use style::attr::AttrValue;
use style::computed_values::direction::T as Direction;
use style::context::SharedStyleContext;
use style::data::{ElementDataMut, ElementDataRef};
use style::properties::ComputedValues;
use style::selector_parser::{PseudoElement, PseudoElementCascadeType};
use style::stylist::RuleInclusion;
use style::values::animated::{Animate, Procedure};
use style::values::computed::{LengthPercentage, Margin};

use crate::dom::bindings::root::LayoutDom;
use crate::dom::element::Element;
use crate::dom::mathmlelement::MathMLElement;
use crate::dom::node::{Node, NodeFlags};
use crate::layout_dom::{
    ServoDangerousStyleElement, ServoDangerousStyleShadowRoot, ServoLayoutDomTypeBundle,
    ServoLayoutNode,
};

impl fmt::Debug for LayoutDom<'_, Element> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "<{}", self.local_name())?;
        if let Some(id) = self.id_attribute() {
            write!(f, " id={}", *id)?;
        }
        write!(f, "> ({:#x})", self.upcast::<Node>().opaque().0)
    }
}

/// An implementation of [`LayoutElement`] for Servo's `script` crate.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ServoLayoutElement<'dom> {
    /// The wrapped private DOM Element.
    pub(super) element: LayoutDom<'dom, Element>,
    /// The possibly nested [`PseudoElementChain`] for this element.
    pub(super) pseudo_element_chain: PseudoElementChain,
}

unsafe impl Send for ServoLayoutElement<'_> {}
unsafe impl Sync for ServoLayoutElement<'_> {}

impl<'dom> ServoLayoutElement<'dom> {
    /// Return an explicit ARIA attribute or its author-defined default.
    /// Only accessibility consumers should see the internal attribute map.
    pub fn accessibility_attribute(&self, name: &LocalName) -> Option<&AttrValue> {
        self.attribute(&ns!(), name).or_else(|| {
            self.element
                .element_internals_for_layout()?
                .default_attribute(name)
        })
    }

    /// The line ascent is independent of the CSS height of an mspace.
    pub fn math_space_ascent(&self, shared: &SharedStyleContext, style: &ComputedValues) -> Option<Au> {
        if self.local_name() != &local_name!("mspace") || !self.pseudo_element_chain.is_empty() {
            return None;
        }
        Some(self.element.downcast::<MathMLElement>()?.requested_space_ascent(shared, style))
    }

    /// MathML table cells form implicit rows for their contents.
    pub fn is_math_table_cell(&self) -> bool {
        self.local_name() == &local_name!("mtd") && self.pseudo_element_chain.is_empty() &&
            self.element.is::<MathMLElement>()
    }

    /// The mfrac rule thickness, including percentages relative to the font default.
    pub fn math_fraction_rule(
        &self,
        shared: &SharedStyleContext,
        style: &ComputedValues,
    ) -> Option<LengthPercentage> {
        if self.local_name() != &local_name!("mfrac") || !self.pseudo_element_chain.is_empty() {
            return None;
        }
        Some(self.element.downcast::<MathMLElement>()?.fraction_rule(shared, style))
    }

    /// <https://w3c.github.io/mathml-core/#layout-of-mrow>
    pub fn math_row_adds_spacing(&self) -> bool {
        let name: &str = self.local_name().as_ref();
        match name {
            "math" | "msqrt" | "mtd" => true,
            "mfrac" | "mroot" | "mmultiscripts" | "mover" | "msub" | "msubsup" |
            "msup" | "munder" | "munderover" | "mo" | "mn" | "mi" | "mtext" |
            "ms" | "mspace" => false,
            _ => self.core_operator().is_none(),
        }
    }

    fn in_flow_children(self) -> impl Iterator<Item = Self> {
        // The traversal stack owns its iterators across each descent.
        let children = crate::layout_dom::ServoLayoutNodeChildrenIterator::new_for_flat_tree(self.as_node());
        style::dom::LayoutIterator(children).filter_map(|node| {
            let child = node.as_element()?;
            let data = child.style_data()?.element_data.borrow();
            let style = data.styles.primary.as_ref()?;
            let box_style = style.get_box();
            (!box_style.display.is_none() && !box_style.position.is_absolutely_positioned())
                .then_some(child)
        })
    }

    /// <https://w3c.github.io/mathml-core/#embellished-operators>
    /// A script or fraction takes its base's operator. A grouping element
    /// takes its only operator and otherwise permits only space-like children.
    fn core_operator(&self) -> Option<Self> {
        let mut current = *self;
        // Keep lookahead local to the row. Long chains of wrappers must not
        // recurse on the native stack or make each ancestor scan the document.
        let mut stack = Vec::new();
        'descend: for _ in 0..256 {
            if !current.element.is::<MathMLElement>() {
                return None;
            }
            let name: &str = current.local_name().as_ref();
            let mut result = match name {
                "mo" => Some(current),
                "mtext" | "mspace" => None,
                "mi" | "mn" | "ms" | "mtable" | "mtd" | "mtr" | "msqrt" | "mroot" |
                "annotation" | "annotation-xml" => return None,
                "mfrac" | "mmultiscripts" | "mover" | "msub" | "msubsup" |
                "msup" | "munder" | "munderover" => {
                    current = current.in_flow_children().next()?;
                    stack.push(None);
                    continue;
                },
                _ => {
                    let mut children = current.in_flow_children();
                    if let Some(first) = children.next() {
                        current = first;
                        stack.push(Some((children, None::<Self>)));
                        continue;
                    }
                    None
                },
            };
            while let Some(frame) = stack.last_mut() {
                if let Some((children, operator)) = frame {
                    if let Some(core) = result &&
                        operator.replace(core).is_some()
                    {
                        return None;
                    }
                    if let Some(next) = children.next() {
                        current = next;
                        continue 'descend;
                    }
                    result = *operator;
                } else if result.is_none() {
                    // A scripted or fraction box is never space-like.
                    return None;
                }
                stack.pop();
            }
            return result;
        }
        None
    }

    /// Keep operator spacing out of CSSOM. Layout alone combines the gaps
    /// with the author's margins, retaining any percentage terms.
    pub fn style_with_operator_gaps(
        &self,
        shared: &SharedStyleContext,
        style: &Arc<ComputedValues>,
        direction: Direction,
    ) -> Option<Arc<ComputedValues>> {
        let core = self.core_operator()?;
        let inner = core.style_data()?.element_data.borrow();
        let core_style = inner.styles.primary.as_ref()?;
        let [leading, trailing] = core.element.downcast::<MathMLElement>()?
            .operator_gaps(shared, core_style);
        if leading.is_none() && trailing.is_none() {
            return None;
        }

        let mut adjusted = style.clone_with_flags(style.flags, None);
        let margin = Arc::get_mut(&mut adjusted)?.mutate_margin();
        let (left, right) = if direction == Direction::Rtl {
            (trailing, leading)
        } else {
            (leading, trailing)
        };
        for (edge, gap) in [(&mut margin.margin_left, left), (&mut margin.margin_right, right)] {
            let Some(gap) = gap else { continue };
            let added = LengthPercentage::new_length(gap.into());
            match edge {
                Margin::LengthPercentage(previous) => {
                    *previous = previous.animate(&added, Procedure::Add).ok()?;
                },
                Margin::Auto => *edge = Margin::LengthPercentage(added),
                _ => {},
            }
        }
        Some(adjusted)
    }

    pub(super) fn is_html_element(&self) -> bool {
        self.element.is_html_element()
    }

    /// The shadow root that this [`ServoLayoutElement`] is a host of, if it has one.
    ///
    /// Note: This should *not* be exposed to layout as it allows access to an ancestor element.
    pub(super) fn shadow_root(&self) -> Option<ServoDangerousStyleShadowRoot<'dom>> {
        self.element.get_shadow_root_for_layout().map(Into::into)
    }
}

impl<'dom> From<LayoutDom<'dom, Element>> for ServoLayoutElement<'dom> {
    fn from(element: LayoutDom<'dom, Element>) -> Self {
        Self {
            element,
            pseudo_element_chain: Default::default(),
        }
    }
}

impl<'dom> LayoutElement<'dom> for ServoLayoutElement<'dom> {
    type ConcreteTypeBundle = ServoLayoutDomTypeBundle<'dom>;

    fn with_pseudo(&self, pseudo_element: PseudoElement) -> Option<Self> {
        if pseudo_element.is_eager() &&
            self.element_data()
                .styles
                .pseudos
                .get(&pseudo_element)
                .is_none()
        {
            return None;
        }

        if pseudo_element == PseudoElement::DetailsContent &&
            (self.element.local_name() != &local_name!("details") ||
                self.element.namespace() != &ns!(html) ||
                self.attribute(&ns!(), &local_name!("open")).is_none())
        {
            return None;
        }

        // These pseudo-element type cannot be nested.
        if !self.pseudo_element_chain.is_empty() {
            assert!(!pseudo_element.is_eager());
            assert!(pseudo_element != PseudoElement::DetailsContent);
        }

        Some(Self {
            element: self.element,
            pseudo_element_chain: self.pseudo_element_chain.with_pseudo(pseudo_element),
        })
    }

    fn pseudo_element_chain(&self) -> PseudoElementChain {
        self.pseudo_element_chain
    }

    fn as_node(&self) -> ServoLayoutNode<'dom> {
        ServoLayoutNode {
            node: self.element.upcast(),
            pseudo_element_chain: self.pseudo_element_chain,
        }
    }

    fn initialize_style_and_layout_data<RequestedLayoutDataType: LayoutDataTrait>(&self) {
        if self.element.style_data().is_none() {
            unsafe { self.element.initialize_style_data() };
        }

        let node = self.element.upcast::<Node>();
        if node.layout_data().is_none() {
            unsafe { node.initialize_layout_data(Box::<RequestedLayoutDataType>::default()) };
        }
    }

    fn unset_snapshot_flags(&self) {
        unsafe {
            self.as_node()
                .node
                .set_flag(NodeFlags::HAS_SNAPSHOT | NodeFlags::HANDLED_SNAPSHOT, false);
        }
    }

    fn set_has_snapshot(&self) {
        unsafe {
            self.as_node().node.set_flag(NodeFlags::HAS_SNAPSHOT, true);
        }
    }

    fn style_data(self) -> Option<&'dom StyleData> {
        self.element.style_data()
    }

    fn element_data(&self) -> ElementDataRef<'dom> {
        self.style_data()
            .expect("Unstyled layout node?")
            .element_data
            .borrow()
    }

    fn element_data_mut(&self) -> ElementDataMut<'dom> {
        self.style_data()
            .expect("Unstyled layout node?")
            .element_data
            .borrow_mut()
    }

    fn style(&self, context: &SharedStyleContext) -> Arc<ComputedValues> {
        let get_style_for_pseudo_element =
            |data: &ElementDataRef<'_>,
             base_style: &Arc<ComputedValues>,
             pseudo_element: PseudoElement| {
                // Precompute non-eagerly-cascaded pseudo-element styles if not
                // cached before.
                match pseudo_element.cascade_type() {
                    // Already computed during the cascade.
                    PseudoElementCascadeType::Eager => {
                        data.styles.pseudos.get(&pseudo_element).unwrap().clone()
                    },
                    PseudoElementCascadeType::Precomputed => context
                        .stylist
                        .precomputed_values_for_pseudo::<ServoDangerousStyleElement<'dom>>(
                        &context.guards,
                        &pseudo_element,
                        Some(base_style),
                    ),
                    PseudoElementCascadeType::Lazy => {
                        context
                            .stylist
                            .lazily_compute_pseudo_element_style(
                                &context.guards,
                                unsafe { self.dangerous_style_element() },
                                &pseudo_element,
                                RuleInclusion::All,
                                base_style,
                                /* is_probe = */ false,
                                /* matching_func = */ None,
                            )
                            .unwrap()
                    },
                }
            };

        let data = self.element_data();
        let element_style = data.styles.primary();
        let pseudo_element_chain = self.pseudo_element_chain();

        let primary_pseudo_style = match pseudo_element_chain.primary {
            Some(pseudo_element) => {
                get_style_for_pseudo_element(&data, element_style, pseudo_element)
            },
            None => return element_style.clone(),
        };
        match pseudo_element_chain.secondary {
            Some(pseudo_element) => {
                get_style_for_pseudo_element(&data, &primary_pseudo_style, pseudo_element)
            },
            None => primary_pseudo_style,
        }
    }

    fn type_id(&self) -> Option<LayoutNodeType> {
        self.as_node().type_id()
    }

    unsafe fn dangerous_style_element(self) -> ServoDangerousStyleElement<'dom> {
        self.element.into()
    }

    fn local_name(&self) -> &LocalName {
        self.element.local_name()
    }

    fn attribute(&self, namespace: &Namespace, name: &LocalName) -> Option<&AttrValue> {
        self.element.get_attr_for_layout(namespace, name)
    }

    fn attribute_as_str<'a>(&'a self, namespace: &Namespace, name: &LocalName) -> Option<&'a str> {
        self.element.get_attr_val_for_layout(namespace, name)
    }

    fn is_shadow_host(&self) -> bool {
        self.element.get_shadow_root_for_layout().is_some()
    }

    fn is_body_element_of_html_element_root(&self) -> bool {
        self.element.is_body_element_of_html_element_root()
    }

    fn is_html_element_in_html_document(&self) -> bool {
        self.element.is_html_element() &&
            self.element
                .upcast::<Node>()
                .owner_doc_for_layout()
                .is_html_document_for_layout()
    }

    fn is_root(&self) -> bool {
        self.element.is_root()
    }

    fn ensure_presentational_hints(&self) {
        self.element.ensure_presentational_hints()
    }
}
