// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ICU4X runtime lookups, the alternative to the baked table (`icu` feature).
//!
//! The emoji property source for the segmentation DFA lives in
//! [`crate::Properties::from_icu`].

use icu_properties::props::{
    DefaultIgnorableCodePoint, EastAsianWidth, Emoji, EmojiModifier, EmojiModifierBase,
    EmojiPresentation, ExtendedPictographic, GeneralCategory, GraphemeClusterBreak,
};
use icu_properties::{
    CodePointMapData, CodePointMapDataBorrowed, CodePointSetData, CodePointSetDataBorrowed,
};

use crate::properties::Gcb;

include!("packing.rs");
include!("raw_width.rs");

const GC: CodePointMapDataBorrowed<'static, GeneralCategory> = CodePointMapData::new();
const EAW: CodePointMapDataBorrowed<'static, EastAsianWidth> = CodePointMapData::new();
const GCB: CodePointMapDataBorrowed<'static, GraphemeClusterBreak> = CodePointMapData::new();
const EMOJI_SET: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<Emoji>();
const PRES_SET: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<EmojiPresentation>();
const MOD_SET: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<EmojiModifier>();
const MOD_BASE_SET: CodePointSetDataBorrowed<'static> =
    CodePointSetData::new::<EmojiModifierBase>();
const EXT_PICT: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<ExtendedPictographic>();
const DI: CodePointSetDataBorrowed<'static> = CodePointSetData::new::<DefaultIgnorableCodePoint>();

/// Returns the full packed `Properties` value from the ICU4X runtime lookups,
/// in one pass over the code point's properties.
pub(crate) fn pack_from_icu(ch: char) -> u16 {
    let mut b = 0_u16;
    if EMOJI_SET.contains(ch) {
        b |= EMOJI;
    }
    if PRES_SET.contains(ch) {
        b |= EMOJI_PRESENTATION;
    }
    if MOD_SET.contains(ch) {
        b |= EMOJI_MODIFIER;
    }
    if MOD_BASE_SET.contains(ch) {
        b |= MODIFIER_BASE;
    }
    let gc = GC.get(ch);
    let eaw = EAW.get(ch);
    let gcb = GCB.get(ch);
    b |= (raw_width(ch as u32, gc, eaw, gcb, DI.contains(ch)) as u16) << WIDTH_SHIFT;
    if eaw == EastAsianWidth::Ambiguous {
        b |= AMBIGUOUS;
    }
    b |= (gcb_symbol(gcb, EXT_PICT.contains(ch)) as u16) << GCB_SHIFT;
    b
}

/// Returns the ICU4X-backed display width, an alternative to `unicode-width`.
///
/// Control, surrogate, non-spacing and enclosing marks, default-ignorable,
/// and `Grapheme_Extend` chars are `0` cells; `EastAsianWidth` `Wide` and
/// `Fullwidth` are `2`; everything else is `1` (see `raw_width`).
///
/// [`crate::cell_width`] uses the baked table instead.
#[must_use]
pub fn width_icu(cp: char) -> usize {
    raw_width(cp as u32, GC.get(cp), EAW.get(cp), GCB.get(cp), DI.contains(cp)) as usize
}

impl Gcb {
    /// Returns the ICU4X-backed grapheme cluster break symbol, the `icu`
    /// alternative to the baked table.
    #[cfg(not(feature = "baked"))]
    pub(crate) fn from_icu(c: char) -> Self {
        Self::from_u8(gcb_symbol(GCB.get(c), EXT_PICT.contains(c)))
    }
}
