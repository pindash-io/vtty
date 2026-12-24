// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Emoji segmentation.
//!
//! The UTS #51 rules for which chars merge into one terminal glyph.

use parley_emoji::{EmojiDFA, EmojiPresentationStyle, EmojiSegmentationCategory};

use crate::properties::{Gcb, Properties, cjk_fast_width, is_emoji_attachable};

/// Returns the parley `EmojiSegmentationCategory` for a char, from the baked
/// properties: the input to `parley_emoji`'s UTS #51 DFA.
#[inline]
pub(crate) const fn emoji_category(c: char) -> EmojiSegmentationCategory {
    emoji_category_from(Properties::get(c), c)
}

/// Returns [`emoji_category`] from an already-looked-up [`Properties`].
#[inline]
pub(crate) const fn emoji_category_from(p: Properties, c: char) -> EmojiSegmentationCategory {
    EmojiSegmentationCategory::from_codepoint(
        c as u32,
        p.is_emoji(),
        p.is_emoji_presentation(),
        p.is_emoji_modifier(),
        p.is_modifier_base(),
        p.is_regional_indicator(),
    )
}

/// A zero-width mark that modifies a base (UAX #29 GB9 + UTS #51).
///
/// A variation selector or a ZWJ; combining marks are not selectors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Selector {
    /// VS16, emoji presentation.
    Vs16,
    /// VS15, text presentation.
    Vs15,
    /// ZWJ, joins the next element.
    Zwj,
    /// Not a selector.
    ///
    /// A combining mark, or any other char.
    None,
}

impl Selector {
    /// Returns the selector for a zero-width mark; [`Self::None`] for
    /// combining marks.
    #[inline]
    pub const fn from_char(c: char) -> Self {
        match c {
            '\u{FE0F}' => Self::Vs16,
            '\u{FE0E}' => Self::Vs15,
            '\u{200D}' => Self::Zwj,
            _ => Self::None,
        }
    }

    /// Returns `true` if this is [`Self::None`] (a combining mark, not a
    /// selector).
    #[inline]
    #[must_use]
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    /// Returns `true` if this is a variation selector (VS15 or VS16).
    #[inline]
    #[must_use]
    pub const fn is_vs(self) -> bool {
        matches!(self, Self::Vs15 | Self::Vs16)
    }

    /// Returns `true` if this is a zero-width joiner (ZWJ).
    #[inline]
    #[must_use]
    pub const fn is_zwj(self) -> bool {
        matches!(self, Self::Zwj)
    }

    /// Returns `true` if the selector is attachable to `base`; a stray selector
    /// is dropped. VS15/VS16 use [`is_vs_base`] plus the keycap bases (a
    /// `#`/`*`/digit takes a VS16 in the keycap sequence), ZWJ uses
    /// [`is_zwj_target`].
    #[inline]
    #[must_use]
    pub const fn is_attachable_to(self, base: char) -> bool {
        if self.is_zwj() {
            return is_zwj_target(base);
        }
        if self.is_vs() {
            return is_vs_base(base) || is_keycap_base(base);
        }
        true
    }

    /// Returns the base's target width when this selector applies; `None` for
    /// ZWJ and for a VS on a non-variation base.
    #[inline]
    #[must_use]
    pub const fn target_width(self, base: char) -> Option<usize> {
        if !self.is_vs() || !is_vs_target(base) {
            return None;
        }
        Some(match self {
            Self::Vs16 => 2,
            _ => 1,
        })
    }
}

/// An open emoji run.
///
/// A lead plus its continuations.
///
/// The width is known only once the run closes, since a later VS16 or ZWJ can
/// change it.
pub(crate) struct Run {
    dfa: EmojiDFA,
    lead: char,
    lead_w1: usize,
    lead_ep: bool,
    lead_cat: EmojiSegmentationCategory,
    lead_gcb: Gcb,
    len: usize,
    prev_zwj: bool,
    ri_count: u8,
    keycap_end: bool,
}

/// Tracks the preceding visible base and Hangul syllable state across runs
/// for lone-mark attachment (UAX #29 GB6–GB9).
#[derive(Copy, Clone, Debug)]
pub(crate) struct BaseState {
    has_base: bool,
    hangul: u8,
    space_base: bool,
}

impl BaseState {
    /// The initial state: no visible base, no Hangul syllable, no space base.
    pub(crate) const DEFAULT: Self = Self { has_base: false, hangul: 0, space_base: false };

    /// Updates state after a run of printable ASCII ending with
    /// `last_is_space`.
    #[inline]
    pub(crate) const fn record_ascii(&mut self, last_is_space: bool) {
        self.has_base = true;
        self.hangul = 0;
        self.space_base = last_is_space;
    }

    /// Updates state after a standalone non-ASCII base (never a space).
    #[inline]
    pub(crate) const fn record_visible_base(&mut self) {
        self.has_base = true;
        self.hangul = 0;
        self.space_base = false;
    }
}

impl Run {
    /// Starts a run whose lead is `c`, already classified as `cat`.
    pub(crate) fn start(
        c: char,
        cat: EmojiSegmentationCategory,
        lead_w1: usize,
        lead_ep: bool,
        lead_gcb: Gcb,
    ) -> Self {
        let mut dfa = EmojiDFA::new();
        dfa.step_record(cat);
        Self {
            dfa,
            lead: c,
            lead_w1,
            // Used only for the basic case (lead + combining marks); VS16/ZWJ
            // sequences are decided by the DFA.
            lead_ep,
            lead_cat: cat,
            lead_gcb,
            len: 1,
            prev_zwj: cat == EmojiSegmentationCategory::Zwj,
            ri_count: u8::from(cat == EmojiSegmentationCategory::RegionalIndicator),
            keycap_end: false,
        }
    }

    /// Records `c`, already classified as `cat`, as a continuation.
    pub(crate) fn push(&mut self, cat: EmojiSegmentationCategory) {
        self.dfa.step_record(cat);
        self.len += 1;
        self.prev_zwj = cat == EmojiSegmentationCategory::Zwj;
        self.ri_count =
            if cat == EmojiSegmentationCategory::RegionalIndicator { self.ri_count + 1 } else { 0 };
        self.keycap_end |= cat == EmojiSegmentationCategory::KeycapEnd;
    }

    /// Returns the number of chars in the run.
    ///
    /// The lead plus its continuations.
    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    /// Returns the terminal cell width of this run's leading char (1 or 2).
    ///
    /// From the `parley_emoji` presentation, one column narrower for a bare
    /// keycap: a keycap base is 2 cells only in the complete `base + VS16 +
    /// U+20E3` sequence (the no-VS16 `1 U+20E3` and the incomplete `1 VS16`
    /// both stay text-default 1; a VS16 after a keycap base is dropped
    /// because it is not `Extended_Pictographic`).
    #[inline]
    const fn width(&self) -> usize {
        if matches!(self.lead_cat, EmojiSegmentationCategory::KeycapBase) {
            return if self.dfa.has_vs() && self.keycap_end { 2 } else { 1 };
        }
        match self.dfa.presentation_style(self.lead_ep) {
            EmojiPresentationStyle::Emoji => 2,
            _ => 1,
        }
    }

    /// Returns `true` if `c` (already classified as `cat` and `gcb`) continues
    /// this open run.
    ///
    /// The spec's `cont_t` predicate.
    ///
    /// The parley DFA's transition from the run's accumulated state (a keycap
    /// or RI lead has no transition on `ZWJ`), plus the deliberate combining-mark
    /// exception: a `w₁ = 0` non-selector attaches to any emoji base.
    /// `next_is_vs15` is the one-char lookahead for UTS #51 §2.7.1, where a
    /// VS15 on the next char breaks the ZWJ sequence at `c`.
    #[inline]
    pub(crate) const fn continues(
        &self,
        c: char,
        cat: EmojiSegmentationCategory,
        gcb: Gcb,
        next_is_vs15: bool,
    ) -> bool {
        use EmojiSegmentationCategory as C;
        if !is_emoji_starter(self.lead_cat) {
            return false;
        }
        match self.lead_cat {
            C::KeycapBase => matches!(cat, C::Vs15 | C::Vs16 | C::KeycapEnd),
            C::RegionalIndicator => matches!(cat, C::RegionalIndicator) && self.ri_count == 1,
            _ => {
                let zwj_target =
                    matches!(cat, C::Emoji | C::EmojiPresentation | C::EmojiModifierBase);
                // A VS15 on the next char breaks the sequence; `c` stays the
                // last family element and starts its own `c VS15` text
                // presentation.
                if next_is_vs15 && self.prev_zwj && zwj_target {
                    return false;
                }
                is_emoji_continuation(cat)
                    || (self.prev_zwj && zwj_target)
                    || is_emoji_attachable(gcb, c)
            }
        }
    }

    /// Finalizes the run lead's width and updates `base`.
    ///
    /// A lone zero-width mark takes its own cell unless it is a selector.
    #[inline]
    pub(crate) const fn finalize(&self, base: &mut BaseState, followed_by_mark: bool) -> usize {
        let lead_w = if self.len > 1 && is_emoji_starter(self.lead_cat) {
            self.width()
        } else {
            self.lead_w1
        };
        let gcb = self.lead_gcb;
        // A width>0 lead is a visible base; a zero-width lead is 0 unless it
        // is a lone combining mark (a selector or control stays invisible).
        let w = match (lead_w, gcb) {
            (width, _) if width > 0 => width,
            (0, Gcb::Extend | Gcb::SpacingMark | Gcb::V | Gcb::T) => {
                // A lone skin-tone modifier is always a 2-cell swatch
                // (matching unicode-width's Emoji_Modifier width); an attached
                // one continues its base's run, so it never reaches this arm.
                if matches!(self.lead, '\u{1F3FB}'..='\u{1F3FF}') {
                    2
                } else {
                    let attaches = match gcb {
                        Gcb::V => base.hangul & 1 != 0, // after L/LV/V
                        Gcb::T => base.hangul & 2 != 0, // after LV/V/LVT/T
                        _ => base.has_base,             // combining marks: any base
                    };
                    // A lone mark, or a mark after a space that another mark
                    // follows, needs its own cell to be a visible base.
                    if Selector::from_char(self.lead).is_none()
                        && (!attaches || (followed_by_mark && base.space_base))
                    {
                        1
                    } else {
                        0
                    }
                }
            }
            _ => 0,
        };
        match (w > 0, gcb) {
            (true, _) => {
                base.has_base = true;
                base.hangul = gcb.hangul_after();
                base.space_base = self.lead == ' ';
            }
            // A control/format char is invisible and breaks the grapheme
            // chain: a following mark has no visible base to attach to.
            (false, Gcb::Control | Gcb::CR | Gcb::LF) => *base = BaseState::DEFAULT,
            // An attached V/T jamo extends the syllable (GB7/GB8).
            (false, Gcb::V | Gcb::T) => base.hangul = gcb.hangul_after(),
            (false, _) => {}
        }
        w
    }
}

/// Returns `true` if the zero-width `mark` is attachable to `base`.
///
/// A ZWJ needs an emoji ZWJ target, VS15/VS16 an emoji base, and a combining
/// mark any non-space base.
#[inline]
#[must_use]
pub const fn is_attachable_to_base(mark: char, base: char) -> bool {
    Selector::from_char(mark).is_attachable_to(base)
}

/// Returns `true` if `c` can carry a VS15/VS16 selector.
///
/// `Extended_Pictographic`, which excludes keycap bases.
#[inline]
#[must_use]
pub const fn is_vs_base(c: char) -> bool {
    Properties::get(c).is_extended_pictographic()
}

/// Returns `true` if a VS15/VS16 changes the width of `c`.
///
/// The `Emoji` property minus keycap bases.
#[inline]
#[must_use]
pub const fn is_vs_target(c: char) -> bool {
    Properties::get(c).is_emoji()
        && !matches!(emoji_category(c), EmojiSegmentationCategory::KeycapBase)
}

/// Returns `true` if `c` is a keycap base (`#`, `*`, `0-9`).
///
/// A buffered VS16/VS15 after it attaches; a lone selector is dropped.
#[inline]
#[must_use]
pub const fn is_keycap_base(c: char) -> bool {
    matches!(emoji_category(c), EmojiSegmentationCategory::KeycapBase)
}

/// Returns `true` if `c` can be the target of a preceding ZWJ, i.e. continue a
/// ZWJ sequence.
#[inline]
#[must_use]
pub const fn is_zwj_target(c: char) -> bool {
    // ASCII and the CJK/kana/fullwidth blocks are never emoji targets: skip
    // the property lookup on the append-path hot loop.
    if c.is_ascii() || cjk_fast_width(c).is_some() {
        return false;
    }
    matches!(
        emoji_category(c),
        EmojiSegmentationCategory::Emoji
            | EmojiSegmentationCategory::EmojiPresentation
            | EmojiSegmentationCategory::EmojiModifierBase
    )
}

/// Returns `true` if a category continues the current emoji run, costing zero
/// cells.
#[inline]
const fn is_emoji_continuation(cat: EmojiSegmentationCategory) -> bool {
    use EmojiSegmentationCategory as C;
    matches!(
        cat,
        C::Vs15 | C::Vs16 | C::Zwj | C::KeycapEnd | C::TagSpec | C::TagEnd | C::EmojiModifier
    )
}

/// Returns `true` if a category can start an emoji sequence (a real base
/// glyph).
#[inline]
pub(crate) const fn is_emoji_starter(cat: EmojiSegmentationCategory) -> bool {
    use EmojiSegmentationCategory as C;
    matches!(
        cat,
        C::Emoji
            | C::EmojiPresentation
            | C::EmojiModifierBase
            | C::KeycapBase
            | C::TagBase
            | C::RegionalIndicator
    )
}
