// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Differential tests against ICU4X's `GraphemeClusterSegmenter` (the UAX #29
//! reference implementation), locking the direct-code GB rules to conformance.

use alloc::string::String;
use alloc::vec::Vec;

use icu_segmenter::GraphemeClusterSegmenter;

use crate::grapheme::*;

fn icu_boundaries(text: &str) -> Vec<usize> {
    GraphemeClusterSegmenter::new().segment_str(text).collect()
}

fn vtty_boundaries(text: &str) -> Vec<usize> {
    let mut v = alloc::vec![0];
    v.extend(graphemes(text).map(|g| g.end()));
    v
}

fn assert_same(text: &str) {
    assert_eq!(vtty_boundaries(text), icu_boundaries(text), "mismatch for {text:?}");
}

/// One representative char per folded `Gcb` class, for the all-pairs sweep.
const CLASSES: [char; 15] = [
    'a',         // Other
    '\u{0000}',  // Control
    '\r',        // CR
    '\n',        // LF
    '\u{0301}',  // Extend
    '\u{200D}',  // ZWJ
    '\u{1F1E6}', // RegionalIndicator
    '\u{0600}',  // Prepend
    '\u{0E33}',  // SpacingMark
    '\u{1100}',  // L
    '\u{1161}',  // V
    '\u{11A8}',  // T
    '\u{AC00}',  // LV
    '\u{AC01}',  // LVT
    '\u{1F468}', // ExtPict
];

#[test]
fn matches_icu_for_all_gcb_class_pairs() {
    // GB3-GB11 depend only on the two adjacent classes, so the 15×15 sweep
    // covers every pairwise rule.
    let mut s = String::new();
    for &a in &CLASSES {
        for &b in &CLASSES {
            s.clear();
            s.push(a);
            s.push(b);
            assert_same(&s);
        }
    }
}

#[test]
fn matches_icu_for_gb11_and_ri_sequences() {
    // GB11 needs `ExtPict Extend* ZWJ × ExtPict`; RI needs odd/even pairing.
    for text in [
        "👨\u{200D}👩",
        "👨\u{0301}\u{200D}👩",
        "a\u{200D}👩",
        "🇺🇸",
        "🇺🇸🇨",
        "🇺🇸🇨🇦",
        "🇺🇸🇨🇦🇩",
        "\u{1100}\u{1161}\u{11A8}",
        "\u{AC00}\u{11A8}",
        "\u{0600}\u{1100}\u{1161}",
    ] {
        assert_same(text);
    }
}

#[test]
fn matches_icu_for_corpus() {
    for text in [
        "a",
        "abc",
        "e\u{301}",
        "e\u{301}x",
        "👨\u{200D}👩\u{200D}👧",
        "मांजर",
        "நி",
        "Hello 🗺",
        "a\r\nb",
        "\u{0600}a",
        "❤\u{FE0F}",
        "\u{200B}",
        "®\u{1160}",
        "\u{1160}\u{11A8}",
        "ᏣᎳᎩ ᎠᏂᏴᏫ",
        "我能吞下玻璃而不傷身體。",
    ] {
        assert_same(text);
    }
}
