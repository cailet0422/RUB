/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::vec::Vec;

use app_units::Au;
use euclid::default::Point2D;
use euclid::num::Zero;
use itertools::Either;
use log::{debug, error};
use malloc_size_of_derive::MallocSizeOf;
use servo_base::text::Utf32CodeUnits;

use crate::{GlyphShapingResult, ShapedGlyph, ShapingOptions};

/// GlyphEntry is a port of Gecko's CompressedGlyph scheme for storing glyph data compactly.
///
/// In the common case (reasonable glyph advances, no offsets from the font em-box, and one glyph
/// per character), we pack glyph advance, glyph id, and some flags into a single u32.
///
/// In the uncommon case (multiple glyphs per unicode character, large glyph index/advance, or glyph
/// offsets), we create a DetailedGlyphEntry for the glyph and pack its index into the GlyphEntry.
#[derive(Clone, Copy, Debug, MallocSizeOf, PartialEq)]
pub struct GlyphEntry {
    value: u32,
}

impl GlyphEntry {
    fn new(value: u32) -> GlyphEntry {
        GlyphEntry { value }
    }

    // Creates a GlyphEntry for the common case
    fn simple(id: GlyphId, advance: Au) -> GlyphEntry {
        assert!(is_simple_glyph_id(id));
        assert!(is_simple_advance(advance));

        let id_mask = id;
        let Au(advance) = advance;
        let advance_mask = (advance as u32) << GLYPH_ADVANCE_SHIFT;

        GlyphEntry::new(id_mask | advance_mask | FLAG_IS_SIMPLE_GLYPH)
    }

    fn complex(detailed_glyph_index: usize) -> GlyphEntry {
        assert!(detailed_glyph_index as u32 <= u32::MAX >> 1);
        GlyphEntry::new(detailed_glyph_index as u32)
    }
}

/// The id of a particular glyph within a font
pub(crate) type GlyphId = u32;

// TODO: make this more type-safe.

const FLAG_CHAR_IS_WORD_SEPARATOR: u32 = 0x40000000;
const FLAG_IS_SIMPLE_GLYPH: u32 = 0x80000000;

// glyph advance; in Au's.
const GLYPH_ADVANCE_MASK: u32 = 0x3FFF0000;
const GLYPH_ADVANCE_SHIFT: u32 = 16;
const GLYPH_ID_MASK: u32 = 0x0000FFFF;

// Non-simple glyphs (more than one glyph per char; missing glyph,
// newline, tab, large advance, or nonzero x/y offsets) may have one
// or more detailed glyphs associated with them. They are stored in a
// side array so that there is a 1:1 mapping of GlyphEntry to
// unicode char.

fn is_simple_glyph_id(id: GlyphId) -> bool {
    (id & GLYPH_ID_MASK) == id
}

fn is_simple_advance(advance: Au) -> bool {
    advance >= Au::zero() && {
        let unsigned_au = advance.0 as u32;
        (unsigned_au & (GLYPH_ADVANCE_MASK >> GLYPH_ADVANCE_SHIFT)) == unsigned_au
    }
}

// Getters and setters for GlyphEntry. Setter methods are functional,
// because GlyphEntry is immutable and only a u32 in size.
impl GlyphEntry {
    #[inline(always)]
    fn advance(&self) -> Au {
        Au::new(((self.value & GLYPH_ADVANCE_MASK) >> GLYPH_ADVANCE_SHIFT) as i32)
    }

    #[inline]
    fn id(&self) -> GlyphId {
        self.value & GLYPH_ID_MASK
    }

    /// True if the original character was a word separator. These include spaces
    /// (U+0020), non-breaking spaces (U+00A0), and a few other characters
    /// non-exhaustively listed in the specification. Other characters may map to the same
    /// glyphs, but this function does not take mapping into account.
    ///
    /// See <https://drafts.csswg.org/css-text/#word-separator>.
    fn char_is_word_separator(&self) -> bool {
        self.has_flag(FLAG_CHAR_IS_WORD_SEPARATOR)
    }

    #[inline(always)]
    fn set_char_is_word_separator(&mut self) {
        self.value |= FLAG_CHAR_IS_WORD_SEPARATOR;
    }

    fn detailed_glyph_index(&self) -> usize {
        self.value as usize
    }

    #[inline(always)]
    fn is_simple(&self) -> bool {
        self.has_flag(FLAG_IS_SIMPLE_GLYPH)
    }

    #[inline(always)]
    fn has_flag(&self, flag: u32) -> bool {
        (self.value & flag) != 0
    }
}

#[derive(Clone, MallocSizeOf)]
pub struct DetailedGlyphEntry {
    /// The id of the this glyph within the font.
    id: u32,
    /// The advance that this glyphs needs ie the distance between where this
    /// glyph is painted and the next is painted.
    advance: Au,
    /// The physical offset that this glyph should be painted with.
    offset: Option<Point2D<Au>>,
    /// The number of character this glyph corresponds to in the original string.
    /// This might be zero and this might be more than one.
    character_count: Utf32CodeUnits,
    /// Whether or not the originating character for this glyph was a word separator
    is_word_separator: bool,
}

// This enum is a proxy that's provided to ShapedText clients when iterating
// through glyphs (either for a particular TextRun offset, or all glyphs).
#[derive(Clone, Copy)]
pub enum GlyphInfo<'a> {
    Simple(&'a GlyphEntry),
    Detail(&'a DetailedGlyphEntry),
}

impl GlyphInfo<'_> {
    pub fn id(self) -> GlyphId {
        match self {
            GlyphInfo::Simple(entry) => entry.id(),
            GlyphInfo::Detail(entry) => entry.id,
        }
    }

    #[inline(always)]
    pub fn advance(self) -> Au {
        match self {
            GlyphInfo::Simple(entry) => entry.advance(),
            GlyphInfo::Detail(entry) => entry.advance,
        }
    }

    #[inline]
    pub fn offset(self) -> Option<Point2D<Au>> {
        match self {
            GlyphInfo::Simple(..) => None,
            GlyphInfo::Detail(entry) => entry.offset,
        }
    }

    #[inline]
    pub fn char_is_word_separator(self) -> bool {
        match self {
            GlyphInfo::Simple(entry) => entry.char_is_word_separator(),
            GlyphInfo::Detail(entry) => entry.is_word_separator,
        }
    }

    /// The number of characters that this glyph corresponds to. This may be more
    /// than one when a single glyph is produced for multiple characters. This may
    /// be zero when multiple glyphs are produced for a single character.
    #[inline]
    pub fn character_count(self) -> Utf32CodeUnits {
        match self {
            GlyphInfo::Simple(..) => Utf32CodeUnits(1),
            GlyphInfo::Detail(entry) => entry.character_count,
        }
    }
}

/// Stores the glyph data belonging to a text run.
///
/// Simple glyphs are stored inline in the `entry_buffer`, detailed glyphs are
/// stored as pointers into the `detail_store`.
///
/// ~~~ascii
/// +- ShapedText --------------------------------+
/// |               +---+---+---+---+---+---+---+ |
/// | entry_buffer: |   | s |   | s |   | s | s | |  d = detailed
/// |               +-|-+---+-|-+---+-|-+---+---+ |  s = simple
/// |                 |       |       |           |
/// |                 |   +---+-------+           |
/// |                 |   |                       |
/// |               +-V-+-V-+                     |
/// | detail_store: | d | d |                     |
/// |               +---+---+                     |
/// +---------------------------------------------+
/// ~~~
#[derive(Clone, MallocSizeOf)]
pub struct ShapedText {
    // TODO(pcwalton): Allocation of this buffer is expensive. Consider a small-vector
    // optimization.
    /// A collection of [`GlyphEntry`]s within the [`ShapedText`]. Each [`GlyphEntry`]
    /// maybe simple or detailed. When detailed, there will be a corresponding entry
    /// in [`Self::detailed_glyphs`].
    glyphs: Vec<GlyphEntry>,

    /// A vector of glyphs that cannot fit within a single [`GlyphEntry`] or that
    /// correspond to 0 or more than 1 character in the original string.
    detailed_glyphs: Vec<DetailedGlyphEntry>,

    /// A cache of the advance of the entire glyph store.
    total_advance: Au,

    /// The number of characters that correspond to the glyphs in this [`ShapedText`]
    character_count: Utf32CodeUnits,

    /// A cache of the number of word separators in the entire glyph store.
    /// See <https://drafts.csswg.org/css-text/#word-separator>.
    total_word_separators: usize,

    /// Whether or not this [`ShapedText`] has right-to-left text, which has implications
    /// about the order of the glyphs in the store.
    is_rtl: bool,
}

impl ShapedText {
    /// UAX #50 fallback orientation for `text-orientation: mixed`. The caller
    /// keeps combining marks and joiners with the orientation of their base.
    #[inline]
    pub fn upright_in_mixed_text(character: char) -> bool {
        use icu_properties::props::VerticalOrientation;
        let map = icu_properties::CodePointMapData::<VerticalOrientation>::new();
        matches!(
            map.get(character),
            VerticalOrientation::Upright | VerticalOrientation::TransformedUpright
        )
    }

    /// Initializes the glyph store with the given capacity, but doesn't actually add any glyphs.
    ///
    /// Use the `add_*` methods to store glyph data.
    pub(crate) fn new(length: usize, is_rtl: bool) -> Self {
        Self {
            glyphs: Vec::with_capacity(length),
            detailed_glyphs: Default::default(),
            total_advance: Au::zero(),
            character_count: Utf32CodeUnits(0),
            total_word_separators: 0,
            is_rtl,
        }
    }

    /// This constructor turns shaping output from HarfBuzz into a glyph run to be
    /// used by layout. The idea here is that we add each glyph to the [`ShapedText`]
    /// and track to which characters from the original string each glyph
    /// corresponds. HarfBuzz will either give us glyphs that correspond to
    /// characters left-to-right or right-to-left. Each character can produce
    /// multiple glyphs and multiple characters can produce one glyph. HarfBuzz just
    /// guarantees that the resulting character offsets are in monotone order.
    pub(crate) fn with_shaped_glyph_data(
        text: &str,
        options: &ShapingOptions,
        shaped_glyph_data: &impl GlyphShapingResult,
    ) -> Self {
        debug!(
            "Shaped: '{text:?}: {:?}",
            shaped_glyph_data.iter().collect::<Vec<_>>()
        );

        // Note: Even if we set the `RTL_FLAG` in the options, Harfbuzz may still
        // give us shaped glyphs in left-to-right order. We need to look at the
        // actual cluster indices in the shaped run.
        let shaped_run_is_rtl = shaped_glyph_data.is_rtl();
        let mut characters = if !shaped_run_is_rtl {
            Either::Left(text.char_indices())
        } else {
            Either::Right(text.char_indices().rev())
        };

        let mut previous_character_offset = None;
        let mut glyph_store = ShapedText::new(shaped_glyph_data.len(), shaped_run_is_rtl);
        if shaped_glyph_data.len() == 0 {
            return glyph_store;
        }

        for mut shaped_glyph in shaped_glyph_data.iter() {
            // The glyph "cluster" (HarfBuzz terminology) is the byte offset in the string that
            // this glyph corresponds to. More than one glyph can share a cluster.
            let glyph_cluster = shaped_glyph.string_byte_offset;

            if let Some(previous_character_offset) = previous_character_offset &&
                previous_character_offset == glyph_cluster
            {
                glyph_store.add_glyph_for_current_character(&shaped_glyph, options);
                continue;
            }

            previous_character_offset = Some(glyph_cluster);
            let mut characters_skipped = 0;
            let Some(character) = characters.find_map(|(character_offset, character)| {
                if glyph_cluster == character_offset {
                    Some(character)
                } else {
                    characters_skipped += 1;
                    None
                }
            }) else {
                error!("HarfBuzz shaping results extended past character count");
                return glyph_store;
            };

            shaped_glyph.adjust_for_character(character, options);

            // If the we are working from the end of the string to the start and
            // characters were skipped to produce this glyph, they belong to this
            // glyph.
            if shaped_run_is_rtl {
                glyph_store.add_glyph(character, &shaped_glyph);
            }

            for _ in 0..characters_skipped {
                glyph_store.extend_previous_glyph_by_character()
            }

            // If the we are working from the estart of the string to the end and
            // characters were skipped to produce this glyph, they belong to the
            // previous glyph.
            if !shaped_run_is_rtl {
                glyph_store.add_glyph(character, &shaped_glyph);
            }
        }

        // Consume any remaining characters that belong to the more-recently added glyph.
        for (_, _) in characters {
            glyph_store.extend_previous_glyph_by_character();
        }

        glyph_store
    }

    /// Heap storage retained by this run, including unused vector capacity.
    pub(crate) fn glyph_storage_bytes(&self) -> usize {
        self.glyphs.capacity() * size_of::<GlyphEntry>() +
            self.detailed_glyphs.capacity() * size_of::<DetailedGlyphEntry>()
    }

    /// Return the number of glyphs stored in this [`ShapedText`].
    #[inline]
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Get the number of characters that were shaped to produce this [`ShapedText`].
    pub fn character_count(&self) -> Utf32CodeUnits {
        self.character_count
    }

    /// Adds glyph that corresponds to a single character (as far we know) in the originating string.
    #[inline]
    pub(crate) fn add_glyph(&mut self, character: char, glyph: &ShapedGlyph) {
        if !glyph.can_be_simple_glyph() {
            self.add_detailed_glyph(glyph, Some(character), Utf32CodeUnits(1));
            return;
        }

        let mut simple_glyph_entry = GlyphEntry::simple(glyph.glyph_id, glyph.advance);
        if character_is_word_separator(character) {
            self.total_word_separators += 1;
            simple_glyph_entry.set_char_is_word_separator();
        }

        self.character_count += Utf32CodeUnits(1);
        self.total_advance += glyph.advance;
        self.glyphs.push(simple_glyph_entry)
    }

    fn add_detailed_glyph(
        &mut self,
        shaped_glyph: &ShapedGlyph,
        character: Option<char>,
        character_count: Utf32CodeUnits,
    ) {
        let is_word_separator = character.is_some_and(character_is_word_separator);
        if is_word_separator {
            self.total_word_separators += 1;
        }

        self.character_count += character_count;
        self.total_advance += shaped_glyph.advance;
        self.detailed_glyphs.push(DetailedGlyphEntry {
            id: shaped_glyph.glyph_id,
            advance: shaped_glyph.advance,
            offset: shaped_glyph.offset,
            character_count,
            is_word_separator,
        });
        self.glyphs
            .push(GlyphEntry::complex(self.detailed_glyphs.len() - 1));
    }

    fn extend_previous_glyph_by_character(&mut self) {
        let detailed_glyph_index = self.ensure_last_glyph_is_detailed();
        let detailed_glyph = self
            .detailed_glyphs
            .get_mut(detailed_glyph_index)
            .expect("GlyphEntry should have valid index to detailed glyph");
        detailed_glyph.character_count += Utf32CodeUnits(1);
        self.character_count += Utf32CodeUnits(1);
    }

    fn add_glyph_for_current_character(
        &mut self,
        shaped_glyph: &ShapedGlyph,
        options: &ShapingOptions,
    ) {
        // If this glyph cluster is extending to include another glyph and we applied
        // letter spacing to the previous glyph, ensure that the letter spacing is only
        // applied to the last glyph in the cluster. Note that this is unconditionally
        // converting the previous glyph to a detailed one because it's quite likely that
        // the advance will not fit into the simple bitmask due to being negative.
        if options.letter_spacing != Au::zero() {
            let last_glyph_index = self.ensure_last_glyph_is_detailed();
            self.detailed_glyphs[last_glyph_index].advance -= options.letter_spacing;
        }

        // Add a detailed glyph entry for this new glyph, but it corresponds to a character
        // we have already started processing. It should not contribute any character count.
        self.add_detailed_glyph(shaped_glyph, None, Utf32CodeUnits(0));
    }

    /// If the last glyph added to this [`ShapedText`] was a simple glyph, convert it to a
    /// detailed one. In either case, return the index into [`Self::detailed_glyphs`] for
    /// the most recently added glyph.
    fn ensure_last_glyph_is_detailed(&mut self) -> usize {
        let last_glyph = self
            .glyphs
            .last_mut()
            .expect("Should never call this before any glyphs have been added.");
        if !last_glyph.is_simple() {
            return last_glyph.detailed_glyph_index();
        }

        self.detailed_glyphs.push(DetailedGlyphEntry {
            id: last_glyph.id(),
            advance: last_glyph.advance(),
            offset: Default::default(),
            character_count: Utf32CodeUnits(1),
            is_word_separator: last_glyph.char_is_word_separator(),
        });

        let detailed_glyph_index = self.detailed_glyphs.len() - 1;
        *last_glyph = GlyphEntry::complex(detailed_glyph_index);
        detailed_glyph_index
    }

    pub fn glyphs(&self) -> impl DoubleEndedIterator<Item = GlyphInfo<'_>> + use<'_> {
        self.glyph_slice(0..self.glyphs.len())
    }

    fn glyph_slice(
        &self,
        glyph_range: Range<usize>,
    ) -> impl DoubleEndedIterator<Item = GlyphInfo<'_>> + use<'_> {
        self.glyphs[glyph_range].iter().map(|entry| {
            if entry.is_simple() {
                GlyphInfo::Simple(entry)
            } else {
                GlyphInfo::Detail(&self.detailed_glyphs[entry.detailed_glyph_index()])
            }
        })
    }
}

impl ShapedGlyph {
    fn can_be_simple_glyph(&self) -> bool {
        is_simple_glyph_id(self.glyph_id) &&
            is_simple_advance(self.advance) &&
            self.offset
                .is_none_or(|offset| offset == Default::default())
    }

    /// After shaping is complete, some glyphs need their spacing adjusted to take into
    /// account `letter-spacing` and `word-spacing`.
    pub(crate) fn adjust_for_character(
        &mut self,
        character: char,
        shaping_options: &ShapingOptions,
    ) {
        self.advance += shaping_options.letter_spacing_for_character(character);

        // CSS 2.1 § 16.4 states that "word spacing affects each space (U+0020) and non-breaking
        // space (U+00A0) left in the text after the white space processing rules have been
        // applied. The effect of the property on other word-separator characters is undefined."
        // We elect to only space the two required code points.
        if character == ' ' || character == '\u{a0}' {
            // https://drafts.csswg.org/css-text-3/#word-spacing-property
            self.advance += shaping_options.word_spacing;
        }
    }
}

fn character_is_word_separator(character: char) -> bool {
    // This list is taken from the non-exhaustive list of word separator characters in
    // the CSS Text Module Level 3 Spec:
    // See https://drafts.csswg.org/css-text/#word-separator
    let is_word_separator = matches!(
        character,
        ' ' |
                '\u{00A0}' | // non-breaking space
                '\u{1361}' | // Ethiopic word space
                '\u{10100}' | // Aegean word separator
                '\u{10101}' | // Aegean word separator
                '\u{1039F}' | // Ugartic word divider
                '\u{1091F}' // Phoenician word separator
    );
    is_word_separator
}

impl fmt::Debug for ShapedText {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        writeln!(formatter, "ShapedText:")?;
        for entry in self.glyphs.iter() {
            if entry.is_simple() {
                writeln!(
                    formatter,
                    "  simple id={:?} advance={:?}",
                    entry.id(),
                    entry.advance()
                )?;
                continue;
            } else {
                let detailed_glyph = &self.detailed_glyphs[entry.detailed_glyph_index()];
                writeln!(
                    formatter,
                    "  detailed id={:?} advance={:?} characters={:?}",
                    detailed_glyph.id, detailed_glyph.advance, detailed_glyph.character_count,
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, MallocSizeOf)]
struct GlyphCountAndAdvance {
    count: usize,
    advance: Au,
}

impl GlyphCountAndAdvance {
    fn new(count: usize, advance: Au) -> Self {
        Self { count, advance }
    }
}

/// A record of the trailing white space at the end of a run of text or glyphs.
///
/// See <https://drafts.csswg.org/css-text-3/#white-space-phase-2>
#[derive(Clone, Debug, MallocSizeOf)]
pub struct TrailingWhiteSpace<Unit> {
    /// The part of the run that "hangs". This comes before the removable parts of the run.
    pub hangable: Unit,
    /// The part of the run that is removed at the end of a line. This comes after the
    /// hangable parts of the run.
    pub removable: Unit,
}

/// A slice of a [`ShapedText`] which allows having different views into a shaped
/// text run. This is used for splitting up shaped text during layout, without
/// duplicating the entire run.
#[derive(Clone, Debug, MallocSizeOf)]
pub struct ShapedTextSlice {
    /// The [`ShapedText`] that this [`ShapedTextSlice`] refers to.
    #[conditional_malloc_size_of]
    shaped_text: Arc<ShapedText>,

    /// The range of glyphs within the [`ShapedText`] that this [`ShapedTextSlice`] represents.
    glyph_range: Range<usize>,

    /// A cache of the advance of the entire [`ShapedTextSlice`].
    total_advance: Au,

    /// The number of characters that correspond to the glyphs in this [`ShapedTextSlice`]
    character_count: Utf32CodeUnits,

    /// A precomputed count of the number of word separators in the entire [`ShapedTextSlice`]. See
    /// <https://drafts.csswg.org/css-text/#word-separator>.
    total_word_separators: usize,

    /// The number of glyphs and their advance of the trailing white space portion of this
    /// slice during inline line layout.
    trailing_white_space: TrailingWhiteSpace<GlyphCountAndAdvance>,

    /// Whether or not the text that created this slice was entirely white space.
    all_white_space: bool,

    /// Only collapsed document spaces joined to following content are candidates.
    starts_with_collapsible_space: bool,
}

impl ShapedTextSlice {
    /// Return the number of glyphs represented by this [`ShapedTextSlice`].
    #[inline]
    pub fn glyph_count(&self) -> usize {
        self.glyph_range.len()
    }

    /// The number of characters that were consumed to produce this [`ShapedTextSlice`]. Some
    /// characters correspond to more than one glyph and some glyphs correspond to more than
    /// one character.
    #[inline]
    pub fn character_count(&self) -> Utf32CodeUnits {
        self.character_count
    }

    /// The total advance of the characters represented by this [`ShapedTextSlice`].
    #[inline]
    pub fn total_advance(&self) -> Au {
        self.total_advance
    }

    /// The number of word separators in this [`ShapedTextSlice`].
    #[inline]
    pub fn total_word_separators(&self) -> usize {
        self.total_word_separators
    }

    /// Whether or not this [`ShapedTextSlice`] has right-to-left text, which has implications about
    /// the order of the glyphs in the store.
    pub fn is_rtl(&self) -> bool {
        self.shaped_text.is_rtl
    }

    /// The number of word separators in the hanging and removable portion of this [`ShapedTextSlice`].
    pub fn hanging_and_removable_word_separators(&self) -> usize {
        let discard_glyph_count =
            self.trailing_white_space.removable.count + self.trailing_white_space.hangable.count;
        let iterator = if self.shaped_text.is_rtl {
            self.shaped_text
                .glyph_slice(self.glyph_range.start..self.glyph_range.start + discard_glyph_count)
        } else {
            self.shaped_text
                .glyph_slice(self.glyph_range.end - discard_glyph_count..self.glyph_range.end)
        };
        iterator
            .map(|glyph| if glyph.char_is_word_separator() { 1 } else { 0 })
            .sum()
    }

    /// Whether or not this [`ShapedTextSlice`] is composed of only removable characters.
    pub fn all_removable(&self) -> bool {
        self.trailing_white_space.removable.count >= self.glyph_count()
    }

    /// Whether or not this [`ShapedTextSlice`] has any non-hangable and non-removable glyphs.
    pub fn has_non_hangable_non_removable_content(&self) -> bool {
        self.trailing_white_space.removable.count + self.trailing_white_space.hangable.count <
            self.glyph_count()
    }

    /// The advance of this [`ShapedTextSlice`] that is removable at the end of a line.
    pub fn removable_advance(&self) -> Au {
        self.trailing_white_space.removable.advance
    }

    /// The advance of this [`ShapedTextSlice`] that is hangable at the end of a line.
    pub fn hangable_advance(&self) -> Au {
        self.trailing_white_space.hangable.advance
    }

    /// Whether or not this [`ShapedTextSlice`] is entirely composed of white space.
    pub fn all_white_space(&self) -> bool {
        self.all_white_space
    }

    /// An iterator over the glyphs represented by this [`ShapedTextSlice`].
    pub fn glyphs(&self) -> impl DoubleEndedIterator<Item = GlyphInfo<'_>> + use<'_> {
        self.shaped_text.glyph_slice(self.glyph_range.clone())
    }

    /// Logical glyphs that must stay on the line for the slice to fit.
    /// Emergency line breaking keeps any trailing whitespace on the last piece.
    pub fn content_glyph_count(&self) -> usize {
        self.glyph_count()
            - self.trailing_white_space.removable.count
            - self.trailing_white_space.hangable.count
    }

    /// Share the shaped backing store for a line fragment. `range` is in
    /// logical glyph order and must not divide clusters or trailing spaces.
    /// Count just the retained glyphs, never the (potentially long) suffix.
    pub fn logical_subslice(&self, range: Range<usize>) -> Arc<Self> {
        debug_assert!(range.start < range.end && range.start < self.content_glyph_count());
        debug_assert!(range.end <= self.content_glyph_count() || range.end == self.glyph_count());
        let mut result = self.clone();
        result.starts_with_collapsible_space &= range.start == 0;
        result.glyph_range = if self.is_rtl() {
            self.glyph_range.end - range.end..self.glyph_range.end - range.start
        } else {
            self.glyph_range.start + range.start..self.glyph_range.start + range.end
        };
        result.total_advance = Au::zero();
        result.character_count = Utf32CodeUnits(0);
        result.total_word_separators = 0;
        for glyph in self.shaped_text.glyph_slice(result.glyph_range.clone()) {
            result.total_advance += glyph.advance();
            result.character_count += glyph.character_count();
            result.total_word_separators += usize::from(glyph.char_is_word_separator());
        }
        if range.end != self.glyph_count() {
            result.trailing_white_space = TrailingWhiteSpace {
                hangable: GlyphCountAndAdvance::new(0, Au::zero()),
                removable: GlyphCountAndAdvance::new(0, Au::zero()),
            };
        }
        Arc::new(result)
    }

    /// Join adjacent portions of one shaped run in logical order. This is
    /// only for finalized lines, after breaking, trimming and justification.
    /// Skip isolated whitespace so its hanging and painting behavior stays
    /// independent. Cached slices retain their original ranges.
    pub fn try_append_on_line(self: &mut Arc<Self>, next: &Self) -> bool {
        if !Arc::ptr_eq(&self.shaped_text, &next.shaped_text) ||
            self.all_white_space ||
            next.all_white_space ||
            self.total_advance <= Au::zero() ||
            next.total_advance <= Au::zero()
        {
            return false;
        }
        let range = if self.is_rtl() {
            if self.glyph_range.start != next.glyph_range.end {
                return false;
            }
            next.glyph_range.start..self.glyph_range.end
        } else {
            if self.glyph_range.end != next.glyph_range.start {
                return false;
            }
            self.glyph_range.start..next.glyph_range.end
        };
        let combined = Arc::make_mut(self);
        combined.glyph_range = range;
        combined.character_count += next.character_count;
        combined.total_word_separators += next.total_word_separators;
        combined.total_advance += next.total_advance;
        combined.trailing_white_space.clone_from(&next.trailing_white_space);
        true
    }

    /// A collapsible space can share an unbreakable slice with punctuation
    /// (for example, " ."). Keep the cluster intact until line placement.
    fn leading_space(&self) -> Option<GlyphCountAndAdvance> {
        if !self.starts_with_collapsible_space {
            return None;
        }
        let mut glyphs = if self.is_rtl() {
            Either::Left(self.glyphs().rev())
        } else {
            Either::Right(self.glyphs())
        };
        let first = glyphs.next()?;
        if !first.char_is_word_separator() || first.character_count() != Utf32CodeUnits(1) {
            return None;
        }
        let mut space = GlyphCountAndAdvance::new(1, first.advance());
        for glyph in glyphs.take_while(|glyph| glyph.character_count() == Utf32CodeUnits(0)) {
            space.count += 1;
            space.advance += glyph.advance();
        }
        Some(space)
    }

    /// The space to discount when this slice starts an intrinsic line.
    pub fn leading_space_advance(&self) -> Option<Au> {
        self.leading_space().map(|space| space.advance)
    }

    /// Remove one collapsed space without changing any cached shape data.
    pub fn trim_leading_space(self: &mut Arc<Self>) -> Option<Au> {
        let space = self.leading_space()?;
        let slice = Arc::make_mut(self);
        if slice.is_rtl() {
            slice.glyph_range.end -= space.count;
        } else {
            slice.glyph_range.start += space.count;
        }
        slice.character_count -= Utf32CodeUnits(1);
        slice.total_word_separators -= 1;
        slice.total_advance -= space.advance;
        slice.starts_with_collapsible_space = false;
        Some(space.advance)
    }

    /// Trim the removable glyphs from the logical end of the slice. A line
    /// commonly ends with a word with no trailing spaces. Reuse that slice,
    /// and never allocate another slice for the discarded glyphs.
    pub fn trim_removable_white_space(self: &mut Arc<Self>) {
        let count = self.trailing_white_space.removable.count;
        if count == 0 && self.hangable_advance() >= Au::zero() {
            return;
        }

        // The shaped run can also back other lines or a future reflow.
        let slice = Arc::make_mut(self);
        let removed = if slice.is_rtl() {
            let start = slice.glyph_range.start;
            slice.glyph_range.start += count;
            start..slice.glyph_range.start
        } else {
            let end = slice.glyph_range.end;
            slice.glyph_range.end -= count;
            slice.glyph_range.end..end
        };

        for glyph in slice.shaped_text.glyph_slice(removed) {
            slice.character_count -= glyph.character_count();
            slice.total_word_separators -= usize::from(glyph.char_is_word_separator());
        }
        slice.total_advance -= slice.trailing_white_space.removable.advance;
        slice.trailing_white_space.removable = GlyphCountAndAdvance::new(0, Au::zero());
        // Negative letter spacing must not turn hanging into an added advance.
        slice.trailing_white_space.hangable.advance = slice.hangable_advance().max(Au::zero());
    }
}

/// A data structure used to efficiently slice up a [`ShapedText`] into [`ShapedTextSlice`]s.
pub struct ShapedTextSlicer {
    current_glyph_offset: usize,
    current_character_offset: Utf32CodeUnits,
    shaped_text: Arc<ShapedText>,
}

impl ShapedTextSlicer {
    pub fn new(shaped_text: Arc<ShapedText>) -> Self {
        let current_glyph_offset = if shaped_text.is_rtl {
            shaped_text.glyph_count()
        } else {
            0
        };

        Self {
            current_glyph_offset,
            current_character_offset: Utf32CodeUnits(0),
            shaped_text,
        }
    }

    /// Given a desired character offset, consume glyphs until that character offset
    /// is reached (inclusive of glyphs that come from zero characters). Return those
    /// glyphs as a [`ShapedTextSlice`] tagged with the given whitespace-related
    /// properties. Returns `None` if the resulting slice would not hold any glyphs.
    pub fn slice_until_character_offset(
        &mut self,
        desired_character_offset: Utf32CodeUnits,
        trailing_white_space: TrailingWhiteSpace<Utf32CodeUnits>,
        all_white_space: bool,
        starts_with_collapsible_space: bool,
    ) -> Option<Arc<ShapedTextSlice>> {
        let mut glyph_count = 0;
        let mut total_word_separators = 0;
        let mut total_advance = Au::zero();
        let original_character_offset = self.current_character_offset;

        if self.current_character_offset >= desired_character_offset {
            return None;
        }

        let starting_removable_offset = desired_character_offset - trailing_white_space.removable;
        let starting_hangable_offset = starting_removable_offset - trailing_white_space.hangable;
        let mut hangable_glyph_count = 0;
        let mut hangable_advance = Au::zero();
        let mut removable_glyph_count = 0;
        let mut removable_advance = Au::zero();

        // In `ShapedText` glyphs are stored in physical left-to-right order, which means that the
        // indices of the characters that they represent might decrease. Since we want to consume
        // characters in memory order, we may need to walk the glyphs in the `ShapedText` from right
        // to left.
        let iterator = if self.shaped_text.is_rtl {
            Either::Left(
                self.shaped_text
                    .glyph_slice(0..self.current_glyph_offset)
                    .rev(),
            )
        } else {
            Either::Right(
                self.shaped_text
                    .glyph_slice(self.current_glyph_offset..self.shaped_text.glyph_count()),
            )
        };

        for glyph in iterator {
            // When glyphs span two character slices, prioritize the first slice and also
            // ensure that glyphs that span zero characters are also included there.
            if self.current_character_offset >= desired_character_offset &&
                glyph.character_count().0 > 0
            {
                break;
            }

            if self.current_character_offset >= starting_removable_offset {
                removable_advance += glyph.advance();
                removable_glyph_count += 1;
            } else if self.current_character_offset >= starting_hangable_offset {
                hangable_advance += glyph.advance();
                hangable_glyph_count += 1;
            }

            glyph_count += 1;
            self.current_character_offset += glyph.character_count();
            total_advance += glyph.advance();
            if glyph.char_is_word_separator() {
                total_word_separators += 1;
            }
        }

        let (new_glyph_offset, glyph_range) = if self.shaped_text.is_rtl {
            assert!(self.current_glyph_offset >= glyph_count);
            let new_glyph_offset = self.current_glyph_offset - glyph_count;
            (
                new_glyph_offset,
                new_glyph_offset..self.current_glyph_offset,
            )
        } else {
            let new_glyph_offset = self.current_glyph_offset + glyph_count;
            (
                new_glyph_offset,
                self.current_glyph_offset..new_glyph_offset,
            )
        };

        if glyph_count == 0 {
            return None;
        }

        self.current_glyph_offset = new_glyph_offset;
        Some(Arc::new(ShapedTextSlice {
            shaped_text: self.shaped_text.clone(),
            glyph_range,
            total_advance,
            character_count: self.current_character_offset - original_character_offset,
            total_word_separators,
            trailing_white_space: TrailingWhiteSpace {
                hangable: GlyphCountAndAdvance::new(hangable_glyph_count, hangable_advance),
                removable: GlyphCountAndAdvance::new(removable_glyph_count, removable_advance),
            },
            all_white_space,
            starts_with_collapsible_space,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(rtl: bool, removable: bool, space_width: i32) -> Arc<ShapedTextSlice> {
        let mut text = ShapedText::new(4, rtl);
        let content = [('x', 15), (' ', 12), ('\u{2003}', 18), (' ', space_width)];
        for i in 0..content.len() {
            let pos = if rtl { content.len() - 1 - i } else { i };
            let (character, width) = content[pos];
            text.add_glyph(
                character,
                &ShapedGlyph {
                    glyph_id: pos as u32,
                    string_byte_offset: pos,
                    advance: Au(width),
                    offset: None,
                },
            );
        }
        ShapedTextSlicer::new(Arc::new(text))
            .slice_until_character_offset(
                Utf32CodeUnits(4),
                TrailingWhiteSpace {
                    hangable: Utf32CodeUnits(if removable { 1 } else { 2 }),
                    removable: Utf32CodeUnits(if removable { 1 } else { 0 }),
                },
                false,
                false,
            )
            .unwrap()
    }

    #[test]
    fn trailing_space_preserves_shared_slices_and_hanging_glyphs() {
        for rtl in [false, true] {
            for width in [-5, 0, 10] {
                let retained = sample(rtl, true, width);
                let mut line = retained.clone();
                line.trim_removable_white_space();
                assert_eq!(line.character_count(), Utf32CodeUnits(3));
                assert_eq!(line.total_advance(), Au(45));
                assert_eq!(line.total_word_separators(), 1);
                assert_eq!(line.removable_advance(), Au(0));
                assert_eq!(line.hangable_advance(), Au(18));
                assert!(line.glyphs().all(|glyph| glyph.id() != 3));
                assert_eq!(retained.glyph_count(), 4);
                assert_eq!(retained.total_advance(), Au(45 + width));
                assert_eq!(retained.total_word_separators(), 2);
            }
        }
    }

    #[test]
    fn reuse_unchanged_and_uniquely_owned_slices() {
        let original = sample(false, false, 6);
        let mut shared = original.clone();
        shared.trim_removable_white_space();
        assert!(Arc::ptr_eq(&shared, &original));

        let mut line = sample(true, true, 6);
        let ptr = Arc::as_ptr(&line);
        line.trim_removable_white_space();
        assert_eq!(Arc::as_ptr(&line), ptr);
        assert_eq!(line.glyph_count(), 3);
    }

    #[test]
    fn trim_only_the_leading_separator_and_keep_the_shared_slice() {
        for rtl in [true, false] {
            for width in [-3, 0, 12] {
                let mut text = ShapedText::new(3, rtl);
                let chars = [(' ', width), ('.', 6), ('A', 15)];
                for i in 0..chars.len() {
                    let pos = if rtl { chars.len() - 1 - i } else { i };
                    let (character, advance) = chars[pos];
                    text.add_glyph(character, &ShapedGlyph {
                        glyph_id: pos as u32,
                        string_byte_offset: pos,
                        advance: Au(advance),
                        offset: None,
                    });
                }
                let original = ShapedTextSlicer::new(Arc::new(text))
                    .slice_until_character_offset(
                        Utf32CodeUnits(3),
                        TrailingWhiteSpace {
                            hangable: Utf32CodeUnits(0),
                            removable: Utf32CodeUnits(0),
                        },
                        false,
                        true,
                    )
                    .unwrap();
                let mut line = original.clone();
                assert_eq!(line.trim_leading_space(), Some(Au(width)));
                assert_eq!(line.trim_leading_space(), None);
                assert_eq!(line.glyph_count(), 2);
                assert_eq!(line.total_word_separators(), 0);
                assert_eq!(line.total_advance(), Au(21));
                assert!(line.glyphs().all(|glyph| glyph.id() != 0));
                assert_eq!(original.character_count(), Utf32CodeUnits(3));
                assert_eq!(original.total_advance(), Au(21 + width));
                assert!(original.logical_subslice(1..3).leading_space_advance().is_none());
            }
        }
    }

    #[test]
    fn joining_adjacent_slices_preserves_the_cached_breaks() {
        for rtl in [false, true] {
            let mut text = ShapedText::new(6, rtl);
            let chars = ['a', ' ', 'b', ' ', 'c', ' '];
            for i in 0..chars.len() {
                let pos = if rtl { chars.len() - 1 - i } else { i };
                text.add_glyph(
                    chars[pos],
                    &ShapedGlyph {
                        glyph_id: pos as u32,
                        string_byte_offset: pos,
                        advance: Au(8),
                        offset: None,
                    },
                );
            }
            let mut slicer = ShapedTextSlicer::new(Arc::new(text));
            let [a, b, c] = [2, 4, 6].map(|end| {
                slicer
                    .slice_until_character_offset(
                        Utf32CodeUnits(end),
                        TrailingWhiteSpace {
                            hangable: Utf32CodeUnits(0),
                            removable: Utf32CodeUnits(1),
                        },
                        false,
                        false,
                    )
                    .unwrap()
            });
            let mut joined = a.clone();
            assert!(!joined.try_append_on_line(&c));
            assert!(Arc::ptr_eq(&joined, &a));
            assert!(joined.try_append_on_line(&b));
            assert!(!joined.try_append_on_line(&a));
            assert!(joined.try_append_on_line(&c));
            assert_eq!(joined.glyph_count(), 6);
            assert_eq!(joined.character_count(), Utf32CodeUnits(6));
            assert_eq!(joined.total_word_separators(), 3);
            assert_eq!(joined.total_advance(), Au(48));
            assert_eq!(joined.removable_advance(), Au(8));
            joined.trim_removable_white_space();
            assert_eq!(joined.glyph_count(), 5);
            assert_eq!(joined.total_word_separators(), 2);
            assert_eq!(a.glyph_count(), 2);
            assert_eq!(b.glyph_count(), 2);
            assert_eq!(c.glyph_count(), 2);
        }
    }
}
