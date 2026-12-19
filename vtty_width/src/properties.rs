// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Per-code point properties and single-char width, the lookup layer the emoji
//! segmentation and width model build on.

include!("packing.rs");

/// Composite per code point properties.
///
/// One packed value holding the emoji flags and the display width.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Properties(u16);

impl Properties {
    /// Returns the packed properties from the baked table.
    #[inline(always)]
    pub const fn get(ch: char) -> Self {
        Self(crate::baked::composite_get(ch as u32))
    }

    /// The raw packed value, for the ICU4X differential test.
    #[cfg(test)]
    pub(crate) const fn packed(self) -> u16 {
        self.0
    }

    /// Returns true if the character has the `Emoji` property.
    #[inline]
    #[must_use]
    pub const fn is_emoji(self) -> bool {
        self.0 & EMOJI != 0
    }

    /// Returns true if the character has the `Emoji_Modifier_Base` property.
    #[inline]
    #[must_use]
    pub const fn is_modifier_base(self) -> bool {
        self.0 & MODIFIER_BASE != 0
    }

    /// Returns true if the character has the `Emoji_Presentation` property.
    #[inline]
    #[must_use]
    pub const fn is_emoji_presentation(self) -> bool {
        self.0 & EMOJI_PRESENTATION != 0
    }

    /// Returns true if the character has the `Emoji_Modifier` property
    /// (Fitzpatrick skin tone).
    #[inline]
    #[must_use]
    pub const fn is_emoji_modifier(self) -> bool {
        self.0 & EMOJI_MODIFIER != 0
    }

    /// Returns true if the character has the `Regional_Indicator` property,
    /// derived from the grapheme cluster break symbol (the two cover the same
    /// code points).
    #[inline]
    #[must_use]
    pub const fn is_regional_indicator(self) -> bool {
        matches!(self.gcb(), Gcb::RegionalIndicator)
    }

    /// Returns true if the character has the `Extended_Pictographic` property
    /// (includes the reserved emoji ranges, the VS15/VS16 base predicate),
    /// folded into the grapheme cluster break symbol as [`Gcb::ExtPict`].
    #[inline]
    #[must_use]
    pub const fn is_extended_pictographic(self) -> bool {
        matches!(self.gcb(), Gcb::ExtPict)
    }

    /// Returns the display width (0/1/2).
    #[inline]
    #[must_use]
    pub const fn width(self) -> u8 {
        ((self.0 >> WIDTH_SHIFT) & WIDTH_MASK) as u8
    }

    /// Returns true if the character has East Asian Width "Ambiguous" (`A`).
    ///
    /// One cell by default, two under CJK width mode.
    #[inline]
    #[must_use]
    pub const fn is_ambiguous(self) -> bool {
        self.0 & AMBIGUOUS != 0
    }

    /// Returns the grapheme cluster break symbol (UAX #29, folded to [`Gcb`]).
    #[inline]
    #[must_use]
    pub const fn gcb(self) -> Gcb {
        Gcb::from_u8(((self.0 >> GCB_SHIFT) & GCB_MASK) as u8)
    }

    /// Returns the folded [`Insc`] (the Indic syllable class).
    #[inline]
    #[must_use]
    pub const fn insc(self) -> Insc {
        Insc::from_u8(((self.0 >> INSC_SHIFT) & INSC_MASK) as u8)
    }

    /// Returns true if `c` can start an emoji sequence, from these packed
    /// properties.
    ///
    /// The hot form of the category-based `is_emoji_starter`.
    #[inline]
    pub(crate) const fn is_emoji_starter(self, c: char) -> bool {
        self.is_regional_indicator()
            || self.is_modifier_base()
            || self.is_emoji_presentation()
            || (self.is_emoji() && !self.is_emoji_modifier())
            || matches!(c as u32, 0x30..=0x39 | 0x23 | 0x2a | 0x1f3f4)
    }

    /// Returns true if `c` is an emoji continuation, from these packed
    /// properties.
    ///
    /// The hot form of the category-based `is_emoji_continuation`.
    #[inline]
    pub(crate) const fn is_emoji_continuation(self, c: char) -> bool {
        self.is_emoji_modifier()
            || matches!(
                c as u32,
                0x200d | 0x20e3 | 0xfe0e | 0xfe0f
                    | 0xe0030..=0xe0039
                    | 0xe0061..=0xe007a
                    | 0xe007f
            )
    }

    /// Returns `(width, standalone)` for `c` with these already-looked-up
    /// properties; `next` is the lookahead code point plus its properties.
    #[inline]
    #[must_use]
    pub fn standalone(self, c: char, next: Option<(u32, Self)>) -> (Option<usize>, bool) {
        self.standalone_cjk(c, crate::cjk_width(), next)
    }

    /// Returns `(width, standalone)` with the CJK ambiguous mode fixed, so the
    /// result is a pure, const-evaluable function of `(c, cjk, next)`.
    #[inline]
    #[must_use]
    pub const fn standalone_cjk(
        self,
        c: char,
        cjk: bool,
        next: Option<(u32, Self)>,
    ) -> (Option<usize>, bool) {
        let w = self.cell_width_cjk(c, cjk);
        let standalone = matches!(w, Some(1) | Some(2))
            && (if self.is_emoji_starter(c) {
                // An emoji starter is standalone iff the next char does not
                // continue it; ASCII never continues, so only a non-ASCII
                // lookahead is interesting.
                match next {
                    Some((cp2, p2)) if cp2 >= 0x80 => {
                        let c2 = match char::from_u32(cp2) {
                            Some(c) => c,
                            None => char::REPLACEMENT_CHARACTER,
                        };
                        !self.continues_with(c, p2, c2)
                    }
                    _ => true,
                }
            } else {
                // A plain base never merges when its GCB is `Other` or
                // `ExtPict` (not a Jamo, mark, RI, or Prepend sequence
                // category).
                matches!(self.gcb(), Gcb::Other | Gcb::ExtPict)
            });
        (w, standalone)
    }

    /// Returns the width for a non-ASCII char with the CJK ambiguous mode
    /// fixed, so the width is a pure, const-evaluable function of `(c, cjk)`.
    #[inline]
    pub(crate) const fn cell_width_cjk(self, c: char, cjk: bool) -> Option<usize> {
        // Terminal width overrides, where the Unicode tables disagree with the
        // terminal cell grid:
        match c {
            // Tags only appear inside a tag sequence, so they are zero-width.
            '\u{E0020}'..='\u{E007F}' => return Some(0),
            // Halfwidth sound marks are 1 cell, though Grapheme_Extend makes
            // them 0 in Unicode.
            '\u{FF9E}' | '\u{FF9F}' => return Some(1),
            // Regional indicators render full-width even when isolated during
            // streaming, so the grid keeps 2 cells.
            '\u{1F1E6}'..='\u{1F1FF}' => return Some(2),
            _ => {}
        }

        let w = self.width() as usize;
        if w <= 1 && self.is_emoji_presentation() {
            return Some(2);
        }
        if w == 1 && self.is_ambiguous() && cjk {
            return Some(2);
        }
        Some(w)
    }

    /// Returns true if `next_c` continues a fresh emoji run led by `c`.
    #[inline]
    pub(crate) const fn continues_with(self, c: char, next: Self, next_c: char) -> bool {
        match c as u32 {
            0x30..=0x39 | 0x23 | 0x2a => matches!(next_c as u32, 0xfe0e | 0xfe0f | 0x20e3),
            _ if self.is_regional_indicator() => next.is_regional_indicator(),
            _ => next.is_emoji_continuation(next_c) || is_emoji_attachable(next.gcb(), next_c),
        }
    }
}

/// Returns true if `c` is a halfwidth sound mark (U+FF9E/U+FF9F).
///
/// Both are `Grapheme_Extend`, but terminals render them in one halfwidth cell,
/// so the DFA must not treat them as continuations.
#[inline]
pub(crate) const fn is_halfwidth_sound_mark(c: char) -> bool {
    matches!(c, '\u{FF9E}' | '\u{FF9F}')
}

/// Returns true if a combining mark (`Extend`/`SpacingMark`) attaches to an
/// emoji base; the halfwidth sound marks are excluded (one cell, not a
/// continuation).
#[inline]
pub(crate) const fn is_emoji_attachable(gcb: Gcb, c: char) -> bool {
    matches!(gcb, Gcb::Extend | Gcb::SpacingMark) && !is_halfwidth_sound_mark(c)
}

/// Grapheme cluster break property (UAX #29).
///
/// Reduced to the symbols the classic GB rules need, with
/// `Extended_Pictographic` folded in as its own symbol for GB11.
///
/// The retired emoji GCB values (`E_Base`, `E_Base_GAZ`, `E_Modifier`,
/// `Glue_After_Zwj`) fold into [`Gcb::Other`]; they are unassigned in current
/// Unicode, and emoji sequences are the DFA's job anyway.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Gcb {
    /// Any other value, including the emoji-specific ones.
    Other = 0,
    /// Control, including newlines other than CR and LF.
    Control = 1,
    /// Carriage return.
    CR = 2,
    /// Line feed.
    LF = 3,
    /// Extend, combining marks and selectors.
    Extend = 4,
    /// Zero-width joiner.
    ZWJ = 5,
    /// Regional indicator, a flag half.
    RegionalIndicator = 6,
    /// `Prepend`, joins the following cluster (`GB9b`).
    Prepend = 7,
    /// `SpacingMark`, joins the preceding cluster (`GB9a`).
    SpacingMark = 8,
    /// Hangul leading jamo `L`.
    L = 9,
    /// Hangul vowel jamo `V`.
    V = 10,
    /// Hangul trailing jamo `T`.
    T = 11,
    /// Hangul syllable `LV`.
    LV = 12,
    /// Hangul syllable `LVT`.
    LVT = 13,
    /// Extended pictographic.
    ExtPict = 14,
}

impl Gcb {
    /// Returns the grapheme cluster break property of `c`.
    #[inline(always)]
    pub const fn get(c: char) -> Self {
        Properties::get(c).gcb()
    }

    /// Returns true if this symbol is a C0 control, CR, or LF (GB4/GB5).
    #[inline]
    #[must_use]
    pub const fn is_control(self) -> bool {
        matches!(self, Self::Control | Self::CR | Self::LF)
    }

    /// Returns the Hangul continuation bits after a syllable start (UAX #29
    /// GB6/GB7/GB8): bit 0 is "V may follow", bit 1 is "T may follow".
    #[inline]
    pub(crate) const fn hangul_after(self) -> u8 {
        match self {
            Self::L => 1,             // V may follow
            Self::LV | Self::V => 3,  // V or T may follow
            Self::LVT | Self::T => 2, // T may follow
            _ => 0,
        }
    }

    /// Returns the `Gcb` for the packed symbol `v` (0-14).
    #[inline]
    pub(crate) const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Control,
            2 => Self::CR,
            3 => Self::LF,
            4 => Self::Extend,
            5 => Self::ZWJ,
            6 => Self::RegionalIndicator,
            7 => Self::Prepend,
            8 => Self::SpacingMark,
            9 => Self::L,
            10 => Self::V,
            11 => Self::T,
            12 => Self::LV,
            13 => Self::LVT,
            14 => Self::ExtPict,
            _ => Self::Other,
        }
    }
}

/// Indic syllabic category, folded to the classes the terminal's syllable
/// model needs.
///
/// The full 37-value property collapses to four classes because the joins
/// predicate only cares whether a char joins the preceding or following base.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Insc {
    /// A base: consonant, independent vowel, number, or anything else.
    Base = 0,
    /// A dependent vowel (postposed or preposed, disambiguated by position).
    VowelDependent = 1,
    /// A virama, coeng/stacker, or preceding-repha: joins the following base.
    Virama = 2,
    /// A dependent mark, tone letter, or subjoined consonant: joins the
    /// preceding base.
    Mark = 3,
}

impl Insc {
    /// Returns the indic syllabic category of `c`.
    #[inline(always)]
    pub const fn get(c: char) -> Self {
        Properties::get(c).insc()
    }

    /// Returns the category for the packed symbol `v` (0-3).
    #[inline]
    pub(crate) const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::VowelDependent,
            2 => Self::Virama,
            3 => Self::Mark,
            _ => Self::Base,
        }
    }
}

/// Returns true if a char takes no cell.
///
/// A combining mark, selector, ZWJ, skin tone, tag char or control.
#[inline]
#[must_use]
pub fn is_zero_width(c: char) -> bool {
    is_zero_width_cjk(c, crate::cjk_width())
}

/// Returns true if a char takes no cell, with the CJK ambiguous mode fixed.
///
/// A combining mark, selector, ZWJ, skin tone, tag char or control. Unlike
/// [`is_zero_width`], the CJK mode is a parameter rather than the global
/// [`cjk_width`](crate::cjk_width) flag, so the result is a pure,
/// const-evaluable function of `(c, cjk)`.
#[inline]
#[must_use]
pub const fn is_zero_width_cjk(c: char, cjk: bool) -> bool {
    !matches!(cell_width_cjk(c, cjk), Some(1) | Some(2))
}

/// Returns true if `base` + `mark` would be composed by the shaper into a
/// precomposed glyph (canonical NFC composition), so the renderer must insert
/// a grapheme break (ZWSP) to keep the mark's separate glyph.
///
/// Scoped to the combining diacritical marks U+0300..=U+036F, the block
/// where the `ccmp` precomposed composition happens (e + U+0301 forms é). Emoji
/// selectors, skin tones, and Hangul Jamo are excluded: they compose through
/// other shaping features (VS/ZWJ/algorithmic Hangul), not `ccmp`.
///
/// # Examples
///
/// ```
/// use vtty_width::has_precomposed;
///
/// assert!(has_precomposed('e', '\u{0301}')); // e + acute = é
/// assert!(!has_precomposed('◌', '\u{0301}')); // dotted circle + mark
/// assert!(!has_precomposed('e', '\u{FE0F}')); // VS16 is not a mark
/// ```
#[inline]
#[must_use]
pub fn has_precomposed(base: char, mark: char) -> bool {
    const COMPOSITION: icu_normalizer::properties::CanonicalCompositionBorrowed<'static> =
        icu_normalizer::properties::CanonicalComposition::new();
    matches!(mark, '\u{0300}'..='\u{036F}') && COMPOSITION.compose(base, mark).is_some()
}

/// Returns the width a VS15/VS16 selector forces onto an emoji base.
///
/// `2` for emoji presentation (VS16), `1` for text presentation (VS15), `0`
/// for anything else. Mirrors [`crate::EmojiDFA::presentation_style`], the
/// single source of truth for which selector means which presentation.
#[inline]
#[must_use]
pub const fn vs_width(selector: char) -> usize {
    match selector {
        '\u{FE0F}' => 2,
        '\u{FE0E}' => 1,
        _ => 0,
    }
}

/// Returns 2 if `c` is in the common CJK/kana/fullwidth blocks.
///
/// Width 2, a standalone base, not an emoji starter, so the table lookup is
/// pure overhead. Baked-table derived.
#[inline(always)]
#[must_use]
#[doc(hidden)]
pub const fn cjk_fast_width(c: char) -> Option<usize> {
    let cp = c as u32;
    // CJK Unified + Ext A + Yi + enclosed/compat: the dominant non-ASCII hot
    // path. `wrapping_sub` makes one `<` test the whole range, no branch.
    if cp.wrapping_sub(0x329a) < (0xa48c - 0x329a + 1) {
        return Some(2);
    }
    // Kana, radicals, fullwidth, compat ideographs and the supplementary CJK
    // planes; one flat match over all 23 ranges measured 22% slower per char.
    match cp {
        ..0x10000
            if matches!(
                cp,
                0x2e9b..=0x2ef3
                    | 0x2f00..=0x2fd5
                    | 0x2ff0..=0x3029
                    | 0x3041..=0x3096
                    | 0x309b..=0x30ff
                    | 0x3105..=0x312f
                    | 0x3131..=0x3163
                    | 0x3165..=0x318e
                    | 0x3190..=0x31e5
                    | 0x31ef..=0x321e
                    | 0x3220..=0x3247
                    | 0x3250..=0x3296
                    | 0xa490..=0xa4c6
                    | 0xf900..=0xfaff
                    | 0xfe30..=0xfe52
                    | 0xff01..=0xff60
            ) =>
        {
            Some(2)
        }
        ..0x10000 => None,
        _ if matches!(
            cp,
            0x17000..=0x18cd5
                | 0x18d80..=0x18df2
                | 0x1b000..=0x1b122
                | 0x1b170..=0x1b2fb
                | 0x1d300..=0x1d356
                | 0x20000..=0x2fffd
                | 0x30000..=0x3fffd
        ) =>
        {
            Some(2)
        }
        _ => None,
    }
}

/// Returns the width if `c` is in a Private Use Area.
///
/// EAW ambiguous, never emoji or combining, a standalone base, so one range
/// check replaces the table lookup.
#[inline(always)]
#[must_use]
#[doc(hidden)]
pub fn pua_fast_width(c: char) -> Option<usize> {
    pua_fast_width_cjk(c, crate::cjk_width())
}

/// Returns the width if `c` is in a Private Use Area, with the CJK ambiguous
/// mode fixed.
///
/// Const-evaluable: unlike [`pua_fast_width`], the CJK mode is a parameter
/// instead of the global [`cjk_width`](crate::cjk_width) flag.
#[inline(always)]
#[must_use]
#[doc(hidden)]
pub const fn pua_fast_width_cjk(c: char, cjk: bool) -> Option<usize> {
    let cp = c as u32;
    // Each `wrapping_sub` range check wraps below its lower bound, so one `<`
    // covers the inclusive range (see `cjk_fast_width`).
    if cp.wrapping_sub(0xe000) < (0xf8ff - 0xe000 + 1)
        || cp.wrapping_sub(0xf0000) < (0xffffd - 0xf0000 + 1)
        || cp.wrapping_sub(0x100000) < (0x10fffd - 0x100000 + 1)
    {
        return Some(if cjk { 2 } else { 1 });
    }
    None
}

/// Returns the CJK/PUA fast-path width, when `c` is in one of those blocks.
#[inline]
pub(crate) fn fast_width(c: char) -> Option<usize> {
    fast_width_cjk(c, crate::cjk_width())
}

/// Returns the CJK/PUA fast-path width, with the CJK ambiguous mode fixed
/// (const-evaluable).
#[inline]
pub(crate) const fn fast_width_cjk(c: char, cjk: bool) -> Option<usize> {
    match cjk_fast_width(c) {
        Some(w) => Some(w),
        None => pua_fast_width_cjk(c, cjk),
    }
}

/// Returns 2 if `c` is in the emoji-presentation blocks.
///
/// Width 2 and a starter, standalone unless a ZWJ or modifier follows. A
/// 1-bit table replaces the composite lookup.
#[inline(always)]
#[must_use]
#[doc(hidden)]
pub fn emoji_fast_width(c: char) -> Option<usize> {
    // A skin-tone modifier's width depends on context (2 alone, 0 attached),
    // so it never takes the fast emoji path; the DFA decides.
    if matches!(c, '\u{1F3FB}'..='\u{1F3FF}') {
        return None;
    }
    if crate::baked::ep_get(c as u32) != 0 { Some(2) } else { None }
}

/// Returns the display cell width of a `char`.
///
/// `None` for control, `Some(0)` for a combining mark, `Some(1)`/`Some(2)`
/// for printable.
///
/// Resolution order: ASCII, the terminal overrides (skin tones, halfwidth
/// katakana, tags, regional indicators), the baked composite width, then
/// the baked `Emoji_Presentation` flag (width-1 emoji widens to 2). The
/// broader `Emoji` property is deliberately unused: it covers text-default
/// symbols the mono font owns at one cell.
#[inline]
#[must_use]
pub fn cell_width(c: char) -> Option<usize> {
    cell_width_cjk(c, crate::cjk_width())
}

/// Returns the display cell width with the CJK ambiguous mode fixed.
///
/// `None` for control, `Some(0)` for a combining mark, `Some(1)`/`Some(2)`
/// for printable. Unlike [`cell_width`], the CJK mode is a parameter rather
/// than the global [`cjk_width`](crate::cjk_width) flag, so the width is a
/// pure, const-evaluable function of `(c, cjk)`.
///
/// # Examples
///
/// ```
/// use vtty_width::cell_width_cjk;
///
/// // U+00B7 MIDDLE DOT is East Asian Width "Ambiguous".
/// const NARROW: Option<usize> = cell_width_cjk('·', false);
/// assert_eq!(NARROW, Some(1));
/// assert_eq!(cell_width_cjk('·', true), Some(2));
/// ```
#[inline]
#[must_use]
pub const fn cell_width_cjk(c: char, cjk: bool) -> Option<usize> {
    // The ASCII fast path gives printable 1 cell and control no width.
    if c.is_ascii() {
        return if c.is_ascii_control() { None } else { Some(1) };
    }
    match fast_width_cjk(c, cjk) {
        Some(w) => Some(w),
        None => Properties::get(c).cell_width_cjk(c, cjk),
    }
}
