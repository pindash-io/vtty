// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ICU4X runtime derivation must agree with `unicode-width` and the baked
//! table, pinning the build-time table against the runtime lookup.
//!
//! `icu_properties` is a dev-dependency: it is compiled only for these tests.

use alloc::vec::Vec;

use icu_properties::props::{
    DefaultIgnorableCodePoint, EastAsianWidth, Emoji, EmojiModifier, EmojiModifierBase,
    EmojiPresentation, ExtendedPictographic, GeneralCategory, GraphemeClusterBreak,
    IndicSyllabicCategory,
};
use icu_properties::{
    CodePointMapData, CodePointMapDataBorrowed, CodePointSetData, CodePointSetDataBorrowed,
};

use crate::*;

include!("../packing.rs");
include!("../raw_width.rs");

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
const INSC: CodePointMapDataBorrowed<'static, IndicSyllabicCategory> = CodePointMapData::new();

/// Returns the full packed `Properties` value from the ICU4X runtime lookups,
/// in one pass over the code point's properties.
fn pack_from_icu(ch: char) -> u16 {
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
    b |= insc_fold(INSC.get(ch)) << INSC_SHIFT;
    b
}

/// Returns the ICU4X-backed display width, an alternative to `unicode-width`.
fn width_icu(cp: char) -> usize {
    raw_width(cp as u32, GC.get(cp), EAW.get(cp), GCB.get(cp), DI.contains(cp)) as usize
}

#[test]
fn width_icu_agrees_with_unicode_width() {
    use unicode_width::UnicodeWidthChar;
    // Curated common cases must agree exactly.
    for c in ['a', '泳', 'ｱ', 'ア', '👍', '\u{0301}', '\u{200D}', '\u{AC00}', '¡'] {
        assert_eq!(width_icu(c), UnicodeWidthChar::width(c).unwrap_or(0), "U+{:04X}", c as u32);
    }
    // The whole code space.
    let mut diffs = Vec::new();
    for cp in 0..=0x10ffff_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let (icu, uw) = (width_icu(c), UnicodeWidthChar::width(c).unwrap_or(0));
        if icu != uw {
            diffs.push((cp, icu, uw));
        }
    }
    // The terminal overrides live in `Properties::cell_width`, not here, so these are
    // the only expected differences: `(code point, width_icu, unicode-width)`.
    let mut expected = alloc::vec![(0x17d8, 1, 3), (0xff9e, 0, 1), (0xff9f, 0, 1)];
    expected.extend((0x1f3fb..=0x1f3ff).map(|cp| (cp, 0, 2)));
    assert_eq!(diffs, expected, "unexpected divergence from `unicode-width`");
}

#[test]
fn baked_agrees_with_icu() {
    // The baked table is the ICU4X derivation computed at generation time, so
    // the full packed value (emoji flags + width + EAW ambiguous + GCB) must
    // match the runtime ICU4X lookup exactly.
    for cp in 0..=0x10ffff_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        assert_eq!(Properties::get(c).packed(), pack_from_icu(c), "U+{cp:04X}");
    }
}
