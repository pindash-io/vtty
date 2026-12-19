// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Compile-time (`const`) evaluation of the baked property lookup, the
//! CJK-parameterized width paths, and the emoji predicates.
//!
//! The width table is always baked, so these are checked by the const
//! evaluator: a regression fails the build rather than a test run.

use crate::{
    Gcb, Properties, cell_width_cjk, is_keycap_base, is_vs_base, is_zero_width_cjk, is_zwj_target,
    pua_fast_width_cjk,
};

// `Properties::get` is a single const table lookup.
const _: () = assert!(Properties::get('a').width() == 1);
const _: () = assert!(matches!(Properties::get('a').gcb(), Gcb::Other));
const _: () = assert!(Properties::get('泳').width() == 2);
const _: () = assert!(Properties::get('\u{1F3FB}').width() == 0);
const _: () = assert!(Properties::get('\u{1F3FB}').is_emoji_modifier());
const _: () = assert!(Properties::get('\u{0301}').width() == 0);

// The CJK mode is a parameter rather than the global `cjk_width()` flag.
const _: () = assert!(matches!(pua_fast_width_cjk('\u{E000}', true), Some(2)));
const _: () = assert!(matches!(pua_fast_width_cjk('\u{E000}', false), Some(1)));
// U+00B7 MIDDLE DOT is East Asian Width "Ambiguous".
const _: () = assert!(matches!(cell_width_cjk('·', true), Some(2)));
const _: () = assert!(matches!(cell_width_cjk('·', false), Some(1)));
const _: () = assert!(is_zero_width_cjk('\u{0301}', false));

// The emoji predicates are const too.
const _: () = assert!(is_vs_base('👍'));
const _: () = assert!(is_keycap_base('#'));
const _: () = assert!(is_zwj_target('👨'));
