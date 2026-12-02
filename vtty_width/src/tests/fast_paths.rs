// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fast paths and baked tables must agree with the property lookup.

use super::cjk_guard;
use crate::*;

#[cfg(feature = "baked")]
#[test]
fn cjk_fast_width_matches_table() {
    let _guard = cjk_guard();
    // The CJK fast path must agree with the baked table: width 2, a
    // standalone base, not an emoji starter.
    for cp in 0x80_u32..=0x10_FFFF {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let Some(fast) = cjk_fast_width(c) else {
            continue;
        };
        let p = Properties::get(c);
        assert_eq!(
            properties::cell_width_from(p, c),
            Some(fast),
            "width mismatch U+{cp:04X}"
        );
        assert_eq!(p.gcb(), Gcb::Other, "gcb mismatch U+{cp:04X}");
        assert!(
            !emoji::is_emoji_starter_from(p, c),
            "emoji starter U+{cp:04X}"
        );
        assert!(!p.is_emoji(), "emoji U+{cp:04X}");
        assert!(!p.is_emoji_modifier(), "emoji modifier U+{cp:04X}");
    }
}

#[cfg(feature = "baked")]
#[test]
fn pua_fast_width_matches_table() {
    let _guard = cjk_guard();
    // The PUA fast path must match the baked table: width 1 (or 2 under CJK
    // width), standalone base, not an emoji starter.
    let cjk = cjk_width();
    for cp in 0xE000_u32..=0x10_FFFD {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let Some(fast) = pua_fast_width(c) else {
            continue;
        };
        let p = Properties::get(c);
        assert_eq!(
            properties::cell_width_from(p, c),
            Some(fast),
            "width mismatch U+{cp:04X}"
        );
        assert_eq!(p.gcb(), Gcb::Other, "gcb mismatch U+{cp:04X}");
        assert!(!p.is_emoji(), "emoji U+{cp:04X}");
        assert!(!p.is_emoji_presentation(), "epresent U+{cp:04X}");
        assert_eq!(fast, if cjk { 2 } else { 1 }, "cjk U+{cp:04X}");
    }
}

#[cfg(feature = "baked")]
#[test]
fn emoji_fast_width_matches_table() {
    // The emoji fast path must match the baked table: width 2 and an emoji
    // starter.
    for cp in 0x80_u32..=0x10_FFFF {
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let Some(fast) = emoji_fast_width(c) else {
            continue;
        };
        let p = Properties::get(c);
        assert_eq!(
            properties::cell_width_from(p, c),
            Some(fast),
            "width mismatch U+{cp:04X}"
        );
        assert!(
            emoji::is_emoji_starter_from(p, c),
            "not an emoji starter U+{cp:04X}"
        );
    }
}

#[cfg(all(feature = "baked", feature = "trie"))]
#[test]
fn trie_matches_packtab_for_every_codepoint() {
    // The CodePointTrie-style two-level table must reproduce the packtab
    // level-walk for the full code point space (not just the hot ranges).
    for cp in 0_u32..=0x10_FFFF {
        assert_eq!(
            baked::composite_get_trie(cp),
            baked::composite_get(cp),
            "composite trie diverges at U+{cp:04X}"
        );
        assert_eq!(
            baked::ep_get_trie(cp),
            baked::ep_get(cp),
            "EP trie diverges at U+{cp:04X}"
        );
    }
}
