// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::vec::Vec;

use crate::cell_width_sum;
use crate::grapheme::*;

fn clusters_vec(text: &str) -> Vec<&str> {
    graphemes(text).map(|g| g.as_str(text)).collect()
}

#[test]
fn uax29_sample_clusters() {
    // UAX #29 Table 1a sample grapheme clusters.
    assert_eq!(clusters_vec("मांजर"), ["मां", "ज", "र"]);
    // Tamil NA + vowel sign I is a single extended cluster.
    assert_eq!(clusters_vec("நி"), ["நி"]);
    // World map U+1F5FA is one 4-byte cluster.
    assert_eq!(clusters_vec("Hello 🗺"), ["H", "e", "l", "l", "o", " ", "🗺"]);
}

#[test]
fn zwj_family_is_one_cluster() {
    assert_eq!(clusters_vec("👨‍👩‍👧"), ["👨‍👩‍👧"]);
}

#[test]
fn combining_sequence_is_one_cluster() {
    assert_eq!(clusters_vec("e\u{301}"), ["e\u{301}"]);
}

#[test]
fn regional_indicator_pairing() {
    // Two regional indicators form one cluster; four form two.
    assert_eq!(clusters_vec("🇺🇸"), ["🇺🇸"]);
    assert_eq!(clusters_vec("🇺🇸🇨🇦"), ["🇺🇸", "🇨🇦"]);
}

#[test]
fn hangul_jamo_sequence() {
    // L + V jamo form one cluster.
    assert_eq!(clusters_vec("\u{1100}\u{1161}"), ["\u{1100}\u{1161}"]);
}

#[test]
fn empty_string_has_no_clusters() {
    assert_eq!(clusters_vec(""), Vec::<&str>::new());
    assert_eq!(cluster_count(""), 0);
}

#[test]
fn ascii_is_one_cluster_per_byte() {
    assert_eq!(clusters_vec("abc"), ["a", "b", "c"]);
    assert_eq!(cluster_count("abc"), 3);
    assert_eq!(cluster_width_sum("abc"), 3);
}

#[test]
fn control_chars_break() {
    // GB4/GB5: controls break on both sides (CR×LF stays together).
    assert_eq!(clusters_vec("a\nb"), ["a", "\n", "b"]);
    assert_eq!(clusters_vec("a\r\nb"), ["a", "\r\n", "b"]);
}

#[test]
fn cluster_widths_match_cells() {
    // ZWJ family = one cluster, width 2.
    assert_eq!(cluster_widths("👨‍👩‍👧").collect::<Vec<_>>(), [2]);
    // base + combining = one cluster, width 1.
    assert_eq!(cluster_widths("e\u{301}").collect::<Vec<_>>(), [1]);
    // Wide CJK = width 2.
    assert_eq!(cluster_widths("泳").collect::<Vec<_>>(), [2]);
    // VS16 widens a text-default emoji base.
    assert_eq!(cluster_widths("❤\u{FE0F}").collect::<Vec<_>>(), [2]);
}

#[test]
fn cluster_width_sum_equals_per_char_sum() {
    // Cluster boundaries never split a `vtty_width` sequence, so the
    // per-cluster sum equals the per-char sum.
    for text in [
        "hello",
        "中文字",
        "👨‍👩‍👧 family",
        "e\u{301} combine",
        "🇺🇸🇨🇦 flags",
        "❤\u{FE0F} vs16",
        "가나 hangul",
        // Controls break clusters but are zero-width; Hangul V/T attach only to a
        // Hangul base. Both models must agree.
        "¡\0",
        "a\0b",
        "\u{200B}",
        "®\u{1160}",
        "\u{1160}\u{11A8}",
        "我能吞下•玻璃而不•伤身体。",
        "我能吞下玻璃而不傷身體。",
        // spellchecker:ignore-next-line
        "Góa ē-tàng chia̍h po-lê, mā bē tio̍h-siong.",
        "私はガラスを食べられます。それは私を傷つけません。",
    ] {
        assert_eq!(cluster_width_sum(text), cell_width_sum(text), "mismatch for {text:?}");
    }
}

#[test]
fn grapheme_accessors() {
    let g = Grapheme::new(1, 4);
    assert_eq!(g.start(), 1);
    assert_eq!(g.end(), 4);
    assert_eq!(g.len(), 3);
    assert!(!g.is_empty());
    assert!(Grapheme::new(2, 2).is_empty());
}

#[test]
fn hangul_lvt_t_and_prepend_clusters() {
    // GB8: (LVT | T) × T stays one cluster.
    assert_eq!(clusters_vec("각ᆨ"), ["각ᆨ"]);
    // GB9b: Prepend × (anything) stays one cluster.
    assert_eq!(clusters_vec("\u{0600}a"), ["\u{0600}a"]);
}

#[test]
fn zwj_after_non_emoji_resets_gb11() {
    // GB9 attaches the ZWJ to 'a'; 'b' then starts a new cluster.
    assert_eq!(clusters_vec("a\u{200D}b"), ["a\u{200D}", "b"]);
}

#[test]
fn len_clamps_inconsistent_range() {
    // `new` is public, so a reversed range is constructible. `len` must
    // stay total instead of underflowing.
    assert_eq!(Grapheme::new(5, 3).len(), 0);
}
