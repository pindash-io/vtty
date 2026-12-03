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
    // Matches `unicode-width` except the 5 skin-tone modifiers, U+FF9E/U+FF9F
    // (Grapheme_Extend in ICU4X 2.4, a terminal halfwidth cell), and U+17D8
    // (width 3).
    let mut diffs = 0_u32;
    for cp in 0..=0x10FFFF_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        if width_icu(c) != UnicodeWidthChar::width(c).unwrap_or(0) {
            diffs += 1;
        }
    }
    assert!(
        diffs <= 8,
        "ICU4X width derivation diverges from unicode-width for {diffs} codepoints"
    );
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
