// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Per-code point properties and single-char width, the lookup layer the emoji
//! segmentation and width model build on.

use parley_emoji::EmojiSegmentationCategory;

/// Composite per-code-point properties.
///
/// One packed value holding the emoji flags and the display width.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Properties(u16);

impl Properties {
    const EMOJI: u16 = 1 << 0;
    const EMOJI_PRESENTATION: u16 = 1 << 1;
    const EMOJI_MODIFIER: u16 = 1 << 2;
    const MODIFIER_BASE: u16 = 1 << 3;
    const REGIONAL_INDICATOR: u16 = 1 << 4;
    const EXTENDED_PICTOGRAPHIC: u16 = 1 << 7;
    const AMBIGUOUS: u16 = 1 << 8;
    const GCB_SHIFT: u16 = 9;
    const GCB_MASK: u16 = 0b1111;
    const WIDTH_SHIFT: u16 = 5;
    const WIDTH_MASK: u16 = 0b11;

    /// The packed properties, from the baked table, the ICU4X runtime, or a
    /// degenerate width-1 value when neither backend is compiled in.
    #[inline]
    pub fn get(ch: char) -> Self {
        cfg_select! {
            feature = "baked" => Self(crate::baked::composite_get(ch as u32)),
            feature = "icu" => Self::from_icu(ch),
            _ => {
                let _ = ch;
                Self(1 << Self::WIDTH_SHIFT)
            }
        }
    }

    /// The `Emoji` binary property.
    #[inline]
    pub const fn is_emoji(self) -> bool {
        self.0 & Self::EMOJI != 0
    }

    /// The `Emoji_Modifier_Base` binary property.
    #[inline]
    pub const fn is_modifier_base(self) -> bool {
        self.0 & Self::MODIFIER_BASE != 0
    }

    /// The `Emoji_Presentation` binary property.
    #[inline]
    pub const fn is_emoji_presentation(self) -> bool {
        self.0 & Self::EMOJI_PRESENTATION != 0
    }

    /// The `Emoji_Modifier` binary property (Fitzpatrick skin tone).
    #[inline]
    pub const fn is_emoji_modifier(self) -> bool {
        self.0 & Self::EMOJI_MODIFIER != 0
    }

    /// The `Regional_Indicator` binary property.
    #[inline]
    pub const fn is_regional_indicator(self) -> bool {
        self.0 & Self::REGIONAL_INDICATOR != 0
    }

    /// The `Extended_Pictographic` binary property (includes the reserved
    /// emoji ranges, the VS15/VS16 base predicate).
    #[inline]
    pub const fn is_extended_pictographic(self) -> bool {
        self.0 & Self::EXTENDED_PICTOGRAPHIC != 0
    }

    /// The display width (0/1/2).
    #[inline]
    pub const fn width(self) -> u8 {
        ((self.0 >> Self::WIDTH_SHIFT) & Self::WIDTH_MASK) as u8
    }

    /// East Asian Width "Ambiguous" (`A`).
    ///
    /// One cell by default, two under CJK width mode.
    #[inline]
    pub const fn is_ambiguous(self) -> bool {
        self.0 & Self::AMBIGUOUS != 0
    }

    /// The grapheme cluster break symbol (UAX #29, folded to [`Gcb`]).
    #[inline]
    pub const fn gcb(self) -> Gcb {
        Gcb::from_u8(((self.0 >> Self::GCB_SHIFT) & Self::GCB_MASK) as u8)
    }

    /// The ICU4X runtime counterpart of the baked lookup (feature `icu`).
    #[cfg(feature = "icu")]
    pub fn from_icu(ch: char) -> Self {
        use icu_properties::CodePointSetData;
        use icu_properties::CodePointSetDataBorrowed;
        use icu_properties::props::{
            Emoji, EmojiModifier, EmojiModifierBase, EmojiPresentation, ExtendedPictographic,
            RegionalIndicator,
        };
        const EMOJI: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<Emoji>();
        const PRES: CodePointSetDataBorrowed<'static> =
            CodePointSetData::new::<EmojiPresentation>();
        const MOD: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<EmojiModifier>();
        const MOD_BASE: CodePointSetDataBorrowed<'static> =
            CodePointSetData::new::<EmojiModifierBase>();
        const RI: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<RegionalIndicator>();
        const EXT_PICT: CodePointSetDataBorrowed<'static> =
            CodePointSetData::new::<ExtendedPictographic>();
        let mut b = 0_u16;
        macro_rules! set_flag {
            ($set:ident => $flag:ident) => {
                if $set.contains(ch) {
                    b |= Self::$flag;
                }
            };
        }
        set_flag!(EMOJI => EMOJI);
        set_flag!(PRES => EMOJI_PRESENTATION);
        set_flag!(MOD => EMOJI_MODIFIER);
        set_flag!(MOD_BASE => MODIFIER_BASE);
        set_flag!(RI => REGIONAL_INDICATOR);
        set_flag!(EXT_PICT => EXTENDED_PICTOGRAPHIC);
        if crate::icu::ambiguous_icu(ch) {
            b |= Self::AMBIGUOUS;
        }
        b |= (crate::icu::width_icu(ch) as u16) << Self::WIDTH_SHIFT;
        b |= (Gcb::from_icu(ch) as u16) << Self::GCB_SHIFT;
        Self(b)
    }
}

/// Grapheme cluster break property (UAX #29).
///
/// Reduced to the symbols the classic GB rules need, with
/// `Extended_Pictographic` folded in as its own symbol for GB11.
///
/// The emoji-specific GCB values (`E_Base`, `E_Base_GAZ`, `E_Modifier`,
/// `Glue_After_Zwj`) are folded into [`Gcb::Other`]: emoji sequences are the
/// DFA's job, not the classic GB rules'.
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
    /// The grapheme cluster break property of `c`.
    #[inline]
    pub fn get(c: char) -> Self {
        cfg_select! {
            feature = "baked" => Properties::get(c).gcb(),
            feature = "icu" => Self::from_icu(c),
            _ => {
                let _ = c;
                Self::Other
            }
        }
    }

    /// Whether this symbol is a C0 control, CR, or LF (GB4/GB5).
    #[inline]
    pub const fn is_control(self) -> bool {
        matches!(self, Self::Control | Self::CR | Self::LF)
    }

    /// The Hangul continuation bits after a syllable start (UAX #29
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

    #[inline]
    const fn from_u8(v: u8) -> Self {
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

/// The parley `EmojiSegmentationCategory` for a char, from the baked (or
/// ICU4X) properties: the input to `parley_emoji`'s UTS #51 DFA.
#[inline]
pub(crate) fn emoji_category(c: char) -> EmojiSegmentationCategory {
    category_from(Properties::get(c), c)
}

/// [`emoji_category`] from an already-looked-up [`Properties`]: callers that
/// also need the width can do one table lookup instead of two.
#[inline]
pub(crate) const fn category_from(p: Properties, c: char) -> EmojiSegmentationCategory {
    EmojiSegmentationCategory::from_codepoint(
        c as u32,
        p.is_emoji(),
        p.is_emoji_presentation(),
        p.is_emoji_modifier(),
        p.is_modifier_base(),
        p.is_regional_indicator(),
    )
}

/// Whether a char takes no cell.
///
/// A combining mark, selector, ZWJ, skin tone, tag char or control.
#[inline]
pub fn is_zero_width(c: char) -> bool {
    !matches!(cell_width(c), Some(1) | Some(2))
}

/// Whether `base` + `mark` would be composed by the shaper into a precomposed
/// glyph (canonical NFC composition), so the renderer must insert a grapheme
/// break (ZWSP) to keep the mark's separate glyph.
///
/// Scoped to the combining diacritical marks U+0300..=U+036F, the block
/// where the `ccmp` precomposed composition happens (e + U+0301 → é). Emoji
/// selectors, skin tones, and Hangul Jamo are excluded: they compose through
/// other shaping features (VS/ZWJ/algorithmic Hangul), not `ccmp`.
#[inline]
pub fn composes_precomposed(base: char, mark: char) -> bool {
    const COMPOSITION: icu_normalizer::properties::CanonicalCompositionBorrowed<'static> =
        icu_normalizer::properties::CanonicalComposition::new();
    matches!(mark, '\u{0300}'..='\u{036F}') && COMPOSITION.compose(base, mark).is_some()
}

/// The width a VS15/VS16 selector forces onto an emoji base.
///
/// `2` for emoji presentation (VS16), `1` for text presentation (VS15), `0`
/// for anything else. Mirrors [`crate::EmojiDFA::presentation_style`], the
/// single source of truth for which selector means which presentation.
#[inline]
pub const fn vs_width(selector: char) -> usize {
    match selector {
        '\u{FE0F}' => 2,
        '\u{FE0E}' => 1,
        _ => 0,
    }
}

/// The common CJK/kana/fullwidth blocks.
///
/// Width 2, a standalone base, not an emoji starter, so the table lookup is
/// pure overhead. Baked-table derived.
#[inline(always)]
#[doc(hidden)]
pub const fn cjk_fast_width(c: char) -> Option<usize> {
    let cp = c as u32;
    // CJK Unified + Ext A + Yi + enclosed/compat: the dominant non-ASCII hot
    // path. `wrapping_sub` makes one `<` test the whole range, no branch.
    if cp.wrapping_sub(0x329A) < (0xA48C - 0x329A + 1) {
        return Some(2);
    }
    // Kana, radicals, fullwidth, compat ideographs and the supplementary CJK
    // planes: split by plane so each lookup costs one compare plus its scan.
    // One flat `match` over all 23 ranges measured 22% slower per char, so the
    // plane split stays.
    match cp {
        ..0x10000
            if matches!(
                cp,
                0x2E9B..=0x2EF3
                    | 0x2F00..=0x2FD5
                    | 0x2FF0..=0x3029
                    | 0x3041..=0x3096
                    | 0x309B..=0x30FF
                    | 0x3105..=0x312F
                    | 0x3131..=0x3163
                    | 0x3165..=0x318E
                    | 0x3190..=0x31E5
                    | 0x31EF..=0x321E
                    | 0x3220..=0x3247
                    | 0x3250..=0x3296
                    | 0xA490..=0xA4C6
                    | 0xF900..=0xFAFF
                    | 0xFE30..=0xFE52
                    | 0xFF01..=0xFF60
            ) =>
        {
            Some(2)
        }
        ..0x10000 => None,
        _ if matches!(
            cp,
            0x17000..=0x18CD5
                | 0x18D80..=0x18DF2
                | 0x1B000..=0x1B122
                | 0x1B170..=0x1B2FB
                | 0x1D300..=0x1D356
                | 0x20000..=0x2FFFD
                | 0x30000..=0x3FFFD
        ) =>
        {
            Some(2)
        }
        _ => None,
    }
}

/// The Private Use Areas.
///
/// EAW ambiguous, never emoji or combining, a standalone base, so one range
/// check replaces the table lookup.
#[inline(always)]
#[doc(hidden)]
pub fn pua_fast_width(c: char) -> Option<usize> {
    let cp = c as u32;
    // Each `wrapping_sub` range check wraps below its lower bound, so one `<`
    // covers the inclusive range (see `cjk_fast_width`).
    if cp.wrapping_sub(0xE000) < (0xF8FF - 0xE000 + 1)
        || cp.wrapping_sub(0xF0000) < (0xFFFFD - 0xF0000 + 1)
        || cp.wrapping_sub(0x100000) < (0x10FFFD - 0x100000 + 1)
    {
        return Some(match crate::cjk_width() {
            true => 2,
            false => 1,
        });
    }
    None
}

/// The emoji-presentation blocks.
///
/// Width 2 and a starter, standalone unless a ZWJ or modifier follows. A
/// 1-bit table replaces the composite lookup.
#[inline(always)]
#[doc(hidden)]
pub fn emoji_fast_width(c: char) -> Option<usize> {
    // Skin-tone modifiers are Emoji_Presentation but zero-width (the
    // terminal override): they continue a preceding emoji, never start one.
    if matches!(c, '\u{1F3FB}'..='\u{1F3FF}') {
        return None;
    }
    cfg_select! {
        feature = "baked" => {
            if crate::baked::ep_get(c as u32) != 0 {
                Some(2)
            } else {
                None
            }
        }
        _ => {
            if Properties::get(c).is_emoji_presentation() {
                Some(2)
            } else {
                None
            }
        }
    }
}

/// Display cell width of a `char`.
///
/// `None` for control, `Some(0)` for a combining mark, `Some(1)`/`Some(2)`
/// for printable.
///
/// Resolution order.
///
/// ASCII, the terminal overrides (skin tones, halfwidth katakana, tags), the
/// baked composite width, then ICU4X `Emoji_Presentation` (width-1 emoji →
/// 2). The broader `Emoji` property is deliberately unused: it covers
/// text-default symbols the mono font owns at one cell.
#[inline]
pub fn cell_width(c: char) -> Option<usize> {
    // ASCII fast path: printable = 1 cell, control = no width.
    if c.is_ascii() {
        return (!c.is_ascii_control()).then_some(1);
    }
    if let Some(w) = cjk_fast_width(c) {
        return Some(w);
    }
    if let Some(w) = pua_fast_width(c) {
        return Some(w);
    }
    cell_width_from(Properties::get(c), c)
}

/// [`cell_width`] for a non-ASCII char from an already-looked-up
/// [`Properties`]: the single-lookup path for the `Widths` iterator.
#[inline]
pub(crate) fn cell_width_from(p: Properties, c: char) -> Option<usize> {
    // Terminal width overrides, where the Unicode tables disagree with the
    // terminal cell grid:
    match c {
        // Skin-tone modifiers (U+1F3FB..=U+1F3FF): zero-width Extend chars
        // that combine with the preceding emoji; Unicode reports them wide.
        '\u{1F3FB}'..='\u{1F3FF}' => return Some(0),
        // U+FF9E/U+FF9F: 1 halfwidth cell, though Grapheme_Extend makes them 0 in
        // Unicode.
        '\u{FF9E}' | '\u{FF9F}' => return Some(1),
        // Tag chars + cancel tag (U+E0020..=U+E007F): only appear inside a
        // tag-emoji sequence, so they contribute no cells.
        '\u{E0020}'..='\u{E007F}' => return Some(0),
        // Khmer signs (U+17B4..=U+17D3, the spacing vowels ា ោ included) join
        // their base rather than take a cell, matching the shell's cursor
        // model.
        '\u{17B4}'..='\u{17D3}' => return Some(0),
        // Myanmar signs (U+102B..=U+103E, the medials/vowels/virama/asat
        // included) join their base rather than take a cell.
        '\u{102B}'..='\u{103E}'
        | '\u{1056}'..='\u{1059}'
        | '\u{105E}'..='\u{1060}'
        | '\u{1062}'..='\u{1064}'
        | '\u{1067}'..='\u{106D}'
        | '\u{1071}'..='\u{1074}'
        | '\u{1082}'..='\u{108D}'
        | '\u{108F}'
        | '\u{109A}'..='\u{109D}' => return Some(0),
        _ => {}
    }

    let w = p.width() as usize;
    // Emoji_Presentation chars are 2 cells; text-default emoji like ❤ U+2764
    // stay 1 until a VS16 or a ZWJ family widens them.
    if w <= 1 && p.is_emoji_presentation() {
        return Some(2);
    }
    // CJK width mode: East Asian Width "Ambiguous" (A) becomes 2 cells,
    // matching wcwidth under a CJK locale.
    if w == 1 && p.is_ambiguous() && crate::cjk_width() {
        return Some(2);
    }
    Some(w)
}
