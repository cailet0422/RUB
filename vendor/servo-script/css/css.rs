/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Helpers for CSS value parsing.

use std::sync::LazyLock;

use style::context::QuirksMode;
use style::error_reporting::ParseErrorReporter;
use style::parser::ParserContext;
use style::stylesheets::{CssRuleType, Origin, UrlExtraData};
use style::values::computed::font::{FontStyle, FontWeight, FontWidth};
use style::values::generics::font::FontStyle as GenericFontStyle;
use style::values::specified::font as specified_font;
use style_traits::ParsingMode;
use url::Url;

use crate::dom::document::Document;

pub(crate) static ANONYMOUS_CONTENT_URL_DATA: LazyLock<UrlExtraData> =
    LazyLock::new(|| Url::parse("about:blank").unwrap().into());

/// Creates a `ParserContext` from the given document.
///
/// Automatically configures quirks mode and error reporter from the document.
pub(crate) fn parser_context_for_document<'a>(
    document: &'a Document,
    rule_type: CssRuleType,
    parsing_mode: ParsingMode,
    url_data: &'a UrlExtraData,
) -> ParserContext<'a> {
    let quirks_mode = document.quirks_mode();
    let error_reporter = document.window().css_error_reporter();

    ParserContext::new(
        Origin::Author,
        url_data,
        Some(rule_type),
        parsing_mode,
        quirks_mode,
        /* namespaces = */ Default::default(),
        Some(error_reporter),
        None,
        /* attr_taint = */ Default::default(),
    )
}

/// Creates a `ParserContext` for CSS parsed by script in a worker.
///
/// Workers have no document, so this uses no-quirks mode.
pub(crate) fn parser_context_for_worker<'a>(
    rule_type: CssRuleType,
    parsing_mode: ParsingMode,
    url_data: &'a UrlExtraData,
    error_reporter: Option<&'a dyn ParseErrorReporter>,
) -> ParserContext<'a> {
    ParserContext::new(
        Origin::Author,
        url_data,
        Some(rule_type),
        parsing_mode,
        QuirksMode::NoQuirks,
        /* namespaces = */ Default::default(),
        error_reporter,
        None,
        /* attr_taint = */ Default::default(),
    )
}

/// Like [`parser_context_for_document`], but with a custom error reporter.
pub(crate) fn parser_context_for_document_with_reporter<'a>(
    document: &'a Document,
    rule_type: CssRuleType,
    parsing_mode: ParsingMode,
    url_data: &'a UrlExtraData,
    error_reporter: &'a dyn ParseErrorReporter,
) -> ParserContext<'a> {
    let quirks_mode = document.quirks_mode();

    ParserContext::new(
        Origin::Author,
        url_data,
        Some(rule_type),
        parsing_mode,
        quirks_mode,
        /* namespaces = */ Default::default(),
        Some(error_reporter),
        None,
        /* attr_taint = */ Default::default(),
    )
}

/// Creates a `ParserContext` without a document, using no quirks mode
/// and no error reporter.
pub(crate) fn parser_context_for_anonymous_content<'a>(
    rule_type: CssRuleType,
    parsing_mode: ParsingMode,
    url_data: &'a UrlExtraData,
) -> ParserContext<'a> {
    ParserContext::new(
        Origin::Author,
        url_data,
        Some(rule_type),
        parsing_mode,
        QuirksMode::NoQuirks,
        /* namespaces = */ Default::default(),
        None,
        None,
        /* attr_taint = */ Default::default(),
    )
}

/// Attributes used to choose among faces in the same font family.
pub(crate) struct FontAttributes {
    pub(crate) weight: FontWeight,
    pub(crate) style: FontStyle,
    pub(crate) width: FontWidth,
}

/// FontFaceSet and offscreen canvas queries resolve relative weights
/// against the initial value because there is no element to inherit from.
pub(crate) fn resolve_font_attributes(
    weight: specified_font::FontWeight,
    style: specified_font::FontStyle,
    width: specified_font::FontWidth,
) -> Option<FontAttributes> {
    let weight = match weight {
        specified_font::FontWeight::Absolute(value) => value.compute()?,
        specified_font::FontWeight::Bolder => FontWeight::NORMAL.bolder(),
        specified_font::FontWeight::Lighter => FontWeight::NORMAL.lighter(),
        specified_font::FontWeight::System(_) => FontWeight::NORMAL,
    };
    let style = match style {
        specified_font::FontStyle::Specified(GenericFontStyle::Oblique(angle)) => {
            FontStyle::oblique(angle.degrees()?)
        },
        specified_font::FontStyle::Specified(GenericFontStyle::Italic) => FontStyle::ITALIC,
        specified_font::FontStyle::System(_) => FontStyle::NORMAL,
    };
    let width = match width {
        specified_font::FontWidth::Width(value) => FontWidth::from_percentage(value.0.resolve()?),
        specified_font::FontWidth::Keyword(keyword) => keyword.compute(),
        specified_font::FontWidth::System(_) => FontWidth::NORMAL,
    };
    Some(FontAttributes {
        weight,
        style,
        width,
    })
}
