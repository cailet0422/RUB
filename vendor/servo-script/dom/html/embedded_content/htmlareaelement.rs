/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::Cell;
use std::default::Default;
use std::rc::Rc;

use cssparser::match_ignore_ascii_case;
use dom_struct::dom_struct;
use euclid::default::Point2D;
use html5ever::{LocalName, Prefix, local_name};
use js::context::{JSContext, NoGC};
use js::rust::HandleObject;
use net_traits::blob_url_store::UrlWithBlobClaim;
use script_bindings::cell::DomRefCell;
use style::attr::AttrValue;
use stylo_atoms::Atom;
use stylo_dom::ElementState;

use crate::dom::bindings::codegen::Bindings::HTMLAreaElementBinding::HTMLAreaElementMethods;
use crate::dom::bindings::inheritance::Castable;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::bindings::str::{DOMString, USVString};
use crate::dom::document::Document;
use crate::dom::domtokenlist::DOMTokenList;
use crate::dom::element::attributes::storage::AttrRef;
use crate::dom::element::{AttributeMutation, Element, reflect_referrer_policy_attribute};
use crate::dom::html::htmlelement::HTMLElement;
use crate::dom::html::links::htmlhyperlinkelementutils::{
    HyperlinkElement, HyperlinkElementTraits,
};
use crate::dom::html::links::relations::LinkRelations;
use crate::dom::node::Node;
use crate::dom::node::virtualmethods::VirtualMethods;

#[derive(Debug, PartialEq)]
pub enum Area {
    Default,
    Circle {
        left: f32,
        top: f32,
        radius: f32,
    },
    Rectangle {
        top_left: (f32, f32),
        bottom_right: (f32, f32),
    },
    Polygon {
        /// Stored as a flat array of coordinates
        /// e.g. [x1, y1, x2, y2, x3, y3] for a triangle
        points: Vec<f32>,
    },
}

pub enum Shape {
    Circle,
    Rectangle,
    Polygon,
}

// https://html.spec.whatwg.org/multipage/#rules-for-parsing-a-list-of-floating-point-numbers
// https://html.spec.whatwg.org/multipage/#image-map-processing-model
impl Area {
    pub fn parse(coord: &str, target: Shape) -> Option<Area> {
        // A field can contain ignored suffixes such as CSS units. Parse
        // the leading decimal and its optional exponent once, without
        // copying each token or repeatedly retrying shorter prefixes.
        let mut numbers = coord
            .split(|c| matches!(c, ',' | ';' | ' ' | '\t' | '\n' | '\x0c' | '\r'))
            .filter_map(|field| {
                let start = field.find(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | 'E'))?;
                let field = &field[start..];
                let bytes = field.as_bytes();
                let mut end = usize::from(bytes.first() == Some(&b'-'));
                while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                    end += 1;
                }
                if bytes.get(end) == Some(&b'.') {
                    end += 1;
                    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                        end += 1;
                    }
                }
                if matches!(bytes.get(end), Some(b'e' | b'E')) {
                    let mut pos = end + 1;
                    if matches!(bytes.get(pos), Some(b'+' | b'-')) {
                        pos += 1;
                    }
                    let digits = pos;
                    while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
                        pos += 1;
                    }
                    if pos > digits {
                        end = pos;
                    }
                }
                Some(field[..end].parse::<f32>().ok().filter(|n| n.is_finite()).unwrap_or(0.0))
            });
        match target {
            Shape::Circle => {
                let left = numbers.next()?;
                let top = numbers.next()?;
                let radius = numbers.next()?;
                (radius > 0.0).then_some(Area::Circle { left, top, radius })
            },
            Shape::Rectangle => {
                let x1 = numbers.next()?;
                let y1 = numbers.next()?;
                let x2 = numbers.next()?;
                let y2 = numbers.next()?;
                Some(Area::Rectangle {
                    top_left: (x1.min(x2), y1.min(y2)),
                    bottom_right: (x1.max(x2), y1.max(y2)),
                })
            },
            Shape::Polygon => {
                let mut points: Vec<_> = numbers.collect();
                if points.len() % 2 != 0 {
                    points.pop();
                }
                (points.len() >= 6).then_some(Area::Polygon { points })
            },
        }
    }

    pub fn hit_test(&self, p: &Point2D<f32>) -> bool {
        match *self {
            Area::Default => true,
            Area::Circle { left, top, radius } => {
                let dx = f64::from(p.x) - f64::from(left);
                let dy = f64::from(p.y) - f64::from(top);
                dx * dx + dy * dy <= f64::from(radius).powi(2)
            },

            Area::Rectangle {
                top_left,
                bottom_right,
            } => {
                p.x <= bottom_right.0 &&
                    p.x >= top_left.0 &&
                    p.y <= bottom_right.1 &&
                    p.y >= top_left.1
            },

            Area::Polygon { ref points } => {
                // Ray-casting algorithm to determine if point is inside polygon
                // https://en.wikipedia.org/wiki/Point_in_polygon#Ray_casting_algorithm
                let mut inside = false;

                debug_assert!(points.len() % 2 == 0);
                let vertices = points.len() / 2;
                let (x, y) = (f64::from(p.x), f64::from(p.y));
                for i in 0..vertices {
                    let next_i = if i + 1 == vertices { 0 } else { i + 1 };
                    let xi = f64::from(points[2 * i]);
                    let yi = f64::from(points[2 * i + 1]);
                    let xj = f64::from(points[2 * next_i]);
                    let yj = f64::from(points[2 * next_i + 1]);
                    let cross = (xj - xi) * (y - yi) - (yj - yi) * (x - xi);
                    // Polygon boundaries belong to the area, including
                    // horizontal edges which cast no ray crossing.
                    if cross == 0.0 &&
                        (xi.min(xj)..=xi.max(xj)).contains(&x) &&
                        (yi.min(yj)..=yi.max(yj)).contains(&y)
                    {
                        return true;
                    }
                    if (yi > y) != (yj > y) && (cross > 0.0) == (yj > yi) {
                        inside = !inside;
                    }
                }
                inside
            },
        }
    }
}

#[dom_struct]
pub(crate) struct HTMLAreaElement {
    htmlelement: HTMLElement,
    rel_list: MutNullableDom<DOMTokenList>,
    #[no_trace]
    relations: Cell<LinkRelations>,
    #[no_trace]
    url: DomRefCell<Option<UrlWithBlobClaim>>,
}

impl HTMLAreaElement {
    fn new_inherited(
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
    ) -> HTMLAreaElement {
        HTMLAreaElement {
            htmlelement: HTMLElement::new_inherited(local_name, prefix, document),
            rel_list: Default::default(),
            relations: Cell::new(LinkRelations::empty()),
            url: DomRefCell::new(None),
        }
    }

    pub(crate) fn new(
        cx: &mut js::context::JSContext,
        local_name: LocalName,
        prefix: Option<Prefix>,
        document: &Document,
        proto: Option<HandleObject>,
    ) -> DomRoot<HTMLAreaElement> {
        Node::reflect_weak_referenceable_node_with_proto(
            cx,
            Rc::new(HTMLAreaElement::new_inherited(local_name, prefix, document)),
            document,
            proto,
        )
    }

    pub(crate) fn get_shape_from_coords(&self) -> Option<Area> {
        let elem = self.upcast::<Element>();
        let shape = elem.get_string_attribute(&local_name!("shape"));
        let shp: Shape = match_ignore_ascii_case! { &*shape.str(),
            "default" => return Some(Area::Default),
            "circle" => Shape::Circle,
            "circ" => Shape::Circle,
            "polygon" => Shape::Polygon,
            "poly" => Shape::Polygon,
            _ => Shape::Rectangle,
        };
        let attribute = elem.get_attribute_string_value(&local_name!("coords"))?;
        Area::parse(&attribute, shp)
    }
}

impl HyperlinkElement for HTMLAreaElement {
    fn get_url(&self) -> &DomRefCell<Option<UrlWithBlobClaim>> {
        &self.url
    }

    fn relations(&self) -> LinkRelations {
        self.relations.get()
    }
}

impl VirtualMethods for HTMLAreaElement {
    fn super_type(&self) -> Option<&dyn VirtualMethods> {
        Some(self.upcast::<HTMLElement>() as &dyn VirtualMethods)
    }

    fn parse_plain_attribute(&self, name: &LocalName, value: DOMString) -> AttrValue {
        match name {
            &local_name!("rel") => AttrValue::from_serialized_tokenlist(value.into()),
            _ => self
                .super_type()
                .unwrap()
                .parse_plain_attribute(name, value),
        }
    }

    fn attribute_mutated(
        &self,
        cx: &mut js::context::JSContext,
        attr: AttrRef<'_>,
        mutation: AttributeMutation,
    ) {
        self.super_type()
            .unwrap()
            .attribute_mutated(cx, attr, mutation);

        self.attribute_mutated_for_hyperlinks(cx.no_gc(), attr, mutation);

        // https://html.spec.whatwg.org/multipage/#introduction-2
        // > Similarly, for a and area elements with an href attribute and a rel attribute,
        // > links must be created for the keywords of the rel attribute
        // > as defined for those keywords in the link types section.
        match *attr.local_name() {
            local_name!("href") => self.upcast::<Element>().set_state(
                cx.no_gc(),
                ElementState::UNVISITED,
                !mutation.is_removal(),
            ),
            local_name!("rel") | local_name!("rev") => {
                self.relations
                    .set(LinkRelations::for_element(self.upcast()));
            },
            _ => {},
        }
    }
}

impl HTMLAreaElementMethods<crate::DomTypeHolder> for HTMLAreaElement {
    // <https://html.spec.whatwg.org/multipage/#the-area-element>
    make_getter!(Alt, "alt");
    make_setter!(SetAlt, "alt");
    make_getter!(Coords, "coords");
    make_setter!(SetCoords, "coords");
    make_getter!(Shape, "shape");
    make_setter!(SetShape, "shape");

    // https://html.spec.whatwg.org/multipage/#attr-hyperlink-target
    make_getter!(Target, "target");

    // https://html.spec.whatwg.org/multipage/#attr-hyperlink-target
    make_setter!(SetTarget, "target");

    // https://html.spec.whatwg.org/multipage/#dom-a-download
    make_getter!(Download, "download");
    make_setter!(SetDownload, "download");

    // https://html.spec.whatwg.org/multipage/#dom-a-rel
    make_getter!(Rel, "rel");

    /// <https://html.spec.whatwg.org/multipage/#dom-a-rel>
    fn SetRel(&self, cx: &mut JSContext, rel: DOMString) {
        self.upcast::<Element>()
            .set_tokenlist_attribute(cx, &local_name!("rel"), rel);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-area-rellist>
    fn RelList(&self, cx: &mut JSContext) -> DomRoot<DOMTokenList> {
        self.rel_list.or_init(|| {
            DOMTokenList::new(
                cx,
                self.upcast(),
                &local_name!("rel"),
                Some(vec![
                    Atom::from("noopener"),
                    Atom::from("noreferrer"),
                    Atom::from("opener"),
                ]),
            )
        })
    }

    /// <https://html.spec.whatwg.org/multipage/#attr-iframe-referrerpolicy>
    fn ReferrerPolicy(&self) -> DOMString {
        reflect_referrer_policy_attribute(self.upcast::<Element>())
    }

    // https://html.spec.whatwg.org/multipage/#attr-iframe-referrerpolicy
    make_setter!(SetReferrerPolicy, "referrerpolicy");

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-href>
    fn Href(&self, no_gc: &NoGC) -> USVString {
        self.get_href(no_gc)
    }

    // https://html.spec.whatwg.org/multipage/#dom-hyperlink-href
    make_url_setter!(SetHref, "href");

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-origin>
    fn Origin(&self, no_gc: &NoGC) -> USVString {
        self.get_origin(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-protocol>
    fn Protocol(&self, no_gc: &NoGC) -> USVString {
        self.get_protocol(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-protocol>
    fn SetProtocol(&self, cx: &mut JSContext, value: USVString) {
        self.set_protocol(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-password>
    fn Password(&self, no_gc: &NoGC) -> USVString {
        self.get_password(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-password>
    fn SetPassword(&self, cx: &mut JSContext, value: USVString) {
        self.set_password(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-hash>
    fn Hash(&self, no_gc: &NoGC) -> USVString {
        self.get_hash(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-hash>
    fn SetHash(&self, cx: &mut JSContext, value: USVString) {
        self.set_hash(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-host>
    fn Host(&self, no_gc: &NoGC) -> USVString {
        self.get_host(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-host>
    fn SetHost(&self, cx: &mut JSContext, value: USVString) {
        self.set_host(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-hostname>
    fn Hostname(&self, no_gc: &NoGC) -> USVString {
        self.get_hostname(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-hostname>
    fn SetHostname(&self, cx: &mut JSContext, value: USVString) {
        self.set_hostname(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-port>
    fn Port(&self, no_gc: &NoGC) -> USVString {
        self.get_port(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-port>
    fn SetPort(&self, cx: &mut JSContext, value: USVString) {
        self.set_port(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-pathname>
    fn Pathname(&self, no_gc: &NoGC) -> USVString {
        self.get_pathname(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-pathname>
    fn SetPathname(&self, cx: &mut JSContext, value: USVString) {
        self.set_pathname(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-search>
    fn Search(&self, no_gc: &NoGC) -> USVString {
        self.get_search(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-search>
    fn SetSearch(&self, cx: &mut JSContext, value: USVString) {
        self.set_search(cx, value);
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-username>
    fn Username(&self, no_gc: &NoGC) -> USVString {
        self.get_username(no_gc)
    }

    /// <https://html.spec.whatwg.org/multipage/#dom-hyperlink-username>
    fn SetUsername(&self, cx: &mut JSContext, value: USVString) {
        self.set_username(cx, value);
    }

    // https://html.spec.whatwg.org/multipage/#dom-area-nohref
    make_bool_getter!(NoHref, "nohref");

    // https://html.spec.whatwg.org/multipage/#dom-area-nohref
    make_bool_setter!(SetNoHref, "nohref");
}
