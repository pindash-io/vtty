// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ICU4X derivation must agree with `unicode-width` and the baked tables.

use crate::*;

#[cfg(feature = "icu")]
#[test]
fn width_icu_agrees_with_unicode_width() {
    use unicode_width::UnicodeWidthChar;
    // Curated common cases must agree exactly.
    for c in [
        'a', '中', 'ｱ', 'ア', '👍', '\u{0301}', '\u{200D}', '\u{AC00}', '¡',
    ] {
        assert_eq!(
            width_icu(c),
            UnicodeWidthChar::width(c).unwrap_or(0),
            "U+{:04X}",
            c as u32
        );
    }
    // Matches `unicode-width` except the intentional zero-cell divergences:
    // every Mc spacing mark (the shell cursor model), the 5 skin-tone
    // modifiers, U+FF9E/U+FF9F (Grapheme_Extend in ICU4X 2.4, a terminal
    // halfwidth cell), and U+17D8 (width 3).
    let mut diffs = 0_u32;
    for cp in 0..=0x10FFFF_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let icu = width_icu(c);
        let uw = UnicodeWidthChar::width(c).unwrap_or(0);
        if icu != uw {
            let mc = icu == 0 && uw == 1 && is_mc(c);
            let known = matches!(cp, 0x1F3FB..=0x1F3FF | 0xFF9E | 0xFF9F | 0x17D8);
            assert!(
                mc || known,
                "unexpected divergence U+{cp:04X}: icu={icu} uw={uw}"
            );
            diffs += 1;
        }
    }
    assert!(
        diffs > 400,
        "{diffs} divergences; the Mc spacing-mark set should dominate"
    );
}

/// True for `Mc` spacing marks, the intentional zero-cell divergence.
#[cfg(feature = "icu")]
fn is_mc(c: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::CodePointMapDataBorrowed;
    use icu_properties::props::GeneralCategory;
    const GC: CodePointMapDataBorrowed<'static, GeneralCategory> = CodePointMapData::new();
    GC.get(c) == GeneralCategory::SpacingMark
}

#[cfg(all(feature = "baked", feature = "icu"))]
#[test]
fn baked_width_agrees_with_width_icu() {
    // The baked composite width is the ICU4X (EAW + GC) derivation computed
    // at generation time, and must match `width_icu` exactly.
    for cp in 0..=0x10FFFF_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        assert_eq!(Properties::get(c).width(), width_icu(c) as u8, "U+{cp:04X}");
    }
}

#[cfg(all(not(feature = "baked"), feature = "icu"))]
#[test]
fn from_icu_resolves_properties() {
    let emoji = Properties::from_icu('👍');
    assert!(emoji.is_emoji());
    assert!(emoji.is_emoji_presentation());
    assert_eq!(emoji.width(), 2);
    assert!(!Properties::from_icu('a').is_emoji());
}
