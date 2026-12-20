/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

mod custom;
mod format;
mod index;
mod regional;
mod scope;

pub(crate) use index::{Alternative, CounterIndex, PreviousCounters};
use style::counter_style::CounterStyle;
use style::properties::longhands::list_style_type::computed_value::T as ListStyleType;
use style::values::computed::Image;
use style::values::generics::counters::Content;
use stylo_atoms::atom;

use crate::context::LayoutContext;
use crate::dom_traversal::{
    NodeAndStyleInfo, PseudoElementContentItem, generate_pseudo_element_content,
};
use crate::replaced::ReplacedContents;

/// <https://drafts.csswg.org/css-lists/#content-property>
pub(crate) fn make_marker<'dom>(
    context: &LayoutContext,
    info: &NodeAndStyleInfo<'dom>,
) -> Option<(NodeAndStyleInfo<'dom>, Vec<PseudoElementContentItem>)> {
    let marker_info =
        info.with_pseudo_element(context, style::selector_parser::PseudoElement::Marker)?;
    let style = &marker_info.style;
    let list_style = style.get_list();

    // https://drafts.csswg.org/css-lists/#marker-image
    let marker_image = || match &list_style.list_style_image {
        Image::Url(url) => Some(vec![
            PseudoElementContentItem::Replaced(ReplacedContents::from_image_url(
                marker_info.node,
                context,
                url,
            )?),
            PseudoElementContentItem::Text(" ".into()),
        ]),
        Image::Gradient(_) => Some(vec![
            PseudoElementContentItem::Replaced(ReplacedContents::gradient_marker(
                marker_info.node,
                style,
                context,
            )),
            PseudoElementContentItem::Text(" ".into()),
        ]),
        Image::ImageSet(..)
        | Image::Image(..)
        | Image::CrossFade(..)
        | Image::PaintWorklet(..)
        | Image::None => None,
        Image::LightDark(..) => unreachable!("light-dark() should be disabled"),
    };

    let content = match &marker_info.style.get_counters().content {
        Content::Items(_) => generate_pseudo_element_content(&marker_info, context),
        Content::None => return None,
        Content::Normal => marker_image().or_else(|| {
            Some(vec![PseudoElementContentItem::Text(marker_string(
                context,
                info,
                &list_style.list_style_type,
            )?)])
        })?,
    };

    Some((marker_info, content))
}

/// Generated content uses the counter representation without the marker's
/// prefix and suffix. A counters() separator joins all in-scope values.
pub(crate) fn counter_text(
    context: &LayoutContext,
    info: &NodeAndStyleInfo,
    index: usize,
    style: &CounterStyle,
    separator: Option<&str>,
) -> String {
    let rtl = !info.style.writing_mode.is_bidi_ltr();
    let values = context.counters.values(info, index, separator.is_some());
    let mut text = String::new();
    for (i, value) in values.into_iter().enumerate() {
        if i > 0 {
            text.push_str(separator.unwrap_or_default());
        }
        text.push_str(&format::represent(context, style, value, rtl, false));
    }
    text
}

/// <https://drafts.csswg.org/css-lists/#marker-string>
fn marker_string(
    context: &LayoutContext,
    info: &NodeAndStyleInfo,
    list_style_type: &ListStyleType,
) -> Option<String> {
    if matches!(list_style_type.0, CounterStyle::None) {
        return None;
    }
    // The built-in bullet symbols are independent of the counter value.
    let value = if list_style_type.0.is_bullet() {
        0
    } else {
        context.counters.marker(info)
    };
    let rtl = !info.style.writing_mode.is_bidi_ltr();
    Some(format::represent(
        context,
        &list_style_type.0,
        value,
        rtl,
        true,
    ))
}

fn marker_suffix(name: &stylo_atoms::Atom) -> &'static str {
    match *name {
        atom!("disc")
        | atom!("circle")
        | atom!("square")
        | atom!("disclosure-open")
        | atom!("disclosure-closed") => " ",
        atom!("hiragana")
        | atom!("hiragana-iroha")
        | atom!("katakana")
        | atom!("katakana-iroha")
        | atom!("cjk-decimal")
        | atom!("cjk-earthly-branch")
        | atom!("cjk-heavenly-stem")
        | atom!("japanese-informal")
        | atom!("japanese-formal")
        | atom!("simp-chinese-informal")
        | atom!("simp-chinese-formal")
        | atom!("trad-chinese-informal")
        | atom!("trad-chinese-formal")
        | atom!("cjk-ideographic") => "\u{3001}", /* "、" */
        atom!("korean-hangul-formal")
        | atom!("korean-hanja-informal")
        | atom!("korean-hanja-formal") => ", ",
        atom!("ethiopic-numeric") => "/ ",
        _ => match &**name {
            "japanese" | "simp-chinese" | "trad-chinese" => "、",
            "korean-hanja" | "korean-hangul" => ", ",
            "nko-ordinal" => " - ",
            _ => ". ",
        },
    }
}
