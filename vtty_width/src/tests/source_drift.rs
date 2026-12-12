// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `Bytes` and `Codepoints` sources must agree.
//!
//! Decoded on the fly or fed pre-decoded, the same text yields identical
//! per-char widths.

use alloc::vec::Vec;

use super::cjk_guard;
use crate::{cell_widths, cell_widths_from_codepoints};

fn assert_sources_agree(s: &str) {
    let cps: Vec<u32> = s.chars().map(u32::from).collect();
    assert_eq!(
        cell_widths(s),
        cell_widths_from_codepoints(&cps),
        "Bytes vs Codepoints source drift for {s:?}"
    );
}

/// Every valid BMP char as a lone char through both sources.
#[test]
fn every_bmp_char_matches_between_sources() {
    // The width of Ambiguous chars depends on the global CJK flag, so hold the
    // guard that serialises with the CJK-mutating tests.
    let _guard = cjk_guard();
    for cp in 0..=0xffff_u32 {
        // Surrogates (0xd800..=0xdfff) are not chars.
        let Some(c) = char::from_u32(cp) else {
            continue;
        };
        let mut buf = [0_u8; 4];
        assert_sources_agree(c.encode_utf8(&mut buf));
    }
}

/// Multi-char sequences a lone-char sweep cannot see.
///
/// The emoji DFA, Hangul, combining marks and the printable-ASCII fast path.
#[test]
fn sequences_match_between_sources() {
    let _guard = cjk_guard();
    for s in [
        "👨\u{200D}👩\u{200D}👧",
        "❤\u{FE0F}",
        "❤\u{FE0E}",
        "1\u{FE0F}\u{20E3}",
        "1\u{20E3}",
        "👍\u{1F3FB}",
        "🇺🇸🇨🇦",
        "e\u{301}",
        "가나",
        "각ᆨ",
        "中文字",
        "hello world",
        "a\tb\nc",
        "\u{200B}",
        "\u{1160}\u{11A8}",
        "®\u{1160}",
        "🏳️\u{200D}🌈",
        "👁️\u{200D}🗨️",
        "👩\u{200D}🚀",
    ] {
        assert_sources_agree(s);
    }
}
