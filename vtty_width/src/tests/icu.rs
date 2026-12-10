// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ICU4X derivation must agree with `unicode-width` and the baked tables.

use alloc::vec::Vec;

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
    // The whole code space.
    let mut diffs = Vec::new();
    for cp in 0..=0x10FFFF_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let (icu, uw) = (width_icu(c), UnicodeWidthChar::width(c).unwrap_or(0));
        if icu != uw {
            diffs.push((cp, icu, uw));
        }
    }
    // The terminal overrides live in `cell_width_from`, not here, so these are
    // the only expected differences: `(code point, width_icu, unicode-width)`.
    let mut expected = alloc::vec![(0x17D8, 1, 3), (0xFF9E, 0, 1), (0xFF9F, 0, 1)];
    expected.extend((0x1F3FB..=0x1F3FF).map(|cp| (cp, 0, 2)));
    assert_eq!(
        diffs, expected,
        "unexpected divergence from `unicode-width`"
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
