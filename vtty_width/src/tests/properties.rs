// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grapheme-cluster-boundary classes.

use crate::{Gcb, Properties, width_and_standalone};

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn gcb_classes_for_emoji_zwj_and_combining_marks() {
    assert_eq!(Gcb::get('👨'), Gcb::ExtPict);
    assert_eq!(Gcb::get('\u{200D}'), Gcb::ZWJ);
    // Thai Sara Am (U+0E33) is a spacing mark; the tone mark (U+0E48) extends.
    assert_eq!(Gcb::get('\u{0E33}'), Gcb::SpacingMark);
    assert_eq!(Gcb::get('\u{0E48}'), Gcb::Extend);
    assert_eq!(Gcb::get('.'), Gcb::Other);
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn regional_indicator_derives_from_gcb() {
    // The `Regional_Indicator` property is the GCB `RegionalIndicator` class,
    // so the flag is derived from the folded GCB rather than stored.
    for cp in 0x1f1e6..=0x1f1ff_u32 {
        let c = char::from_u32(cp).unwrap();
        assert!(Properties::get(c).is_regional_indicator());
        assert_eq!(Gcb::get(c), Gcb::RegionalIndicator);
    }
    assert!(!Properties::get('A').is_regional_indicator());
    assert!(!Properties::get('👍').is_regional_indicator());
}

#[cfg(any(feature = "baked", feature = "icu"))]
#[test]
fn ext_pictographic_non_starter_is_standalone() {
    // `Extended_Pictographic` code points without any `Emoji` property (the
    // reserved ranges) are standalone width-1 bases: `ExtPict` is a base GCB
    // class, not a continuation, so `standalone` treats it like `Other`.
    let mut count = 0;
    for cp in 0..=0x10_ffff_u32 {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let p = Properties::get(c);
        if !p.is_extended_pictographic() || p.is_emoji_starter(c) {
            continue;
        }
        count += 1;
        let (w, standalone) = width_and_standalone(c, None);
        assert_eq!(w, Some(1), "U+{cp:04X} should be width 1");
        assert!(standalone, "U+{cp:04X} should be standalone");
    }
    assert!(count > 1000, "expected the reserved EP ranges, got {count}");
}
