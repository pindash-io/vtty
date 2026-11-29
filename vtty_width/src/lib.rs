// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Display cell width and emoji-sequence handling.
//!
//! [`_documentation::width_model`] carries the whole document: Layers 1–3, the
//! symbol-to-code binding, the invariants, and the Unicode conformance counts
//! with the deliberate terminal overrides.
//!
//! ## Usage
//!
//! ```rust
//! use vtty_width::{cell_advance, cell_width, cell_widths};
//!
//! # #[cfg(any(feature = "baked", feature = "icu"))]
//! # {
//! assert_eq!(cell_width('中'), Some(2));
//! assert_eq!(cell_width('\u{1F3FB}'), Some(0)); // skin-tone modifier
//! assert_eq!(cell_widths("⚠\u{FE0F}"), [2, 0]); // VS16 widens the base
//! assert_eq!(cell_widths("👨\u{200D}👩\u{200D}👧"), [2, 0, 0, 0, 0]); // ZWJ family
//! # }
//! assert_eq!(cell_advance(16.0, 10.0), 20.0); // 1.6 cells snaps to 2 cells
//! ```
//!
//! ## API
//!
//! - Width: `cell_width`, `cell_widths`, `cell_width_sum`,
//!   `cell_col_byte_widths`, `cell_advance`.
//! - Predicates: `vs_width`, `is_zero_width`.
//! - Emoji segmentation: `mark_attaches`, `mark_is_stray`, `is_vs_base`,
//!   `is_vs_target`, `is_zwj_target`.
//! - `Properties`: packed emoji flags and width in one lookup.
//!
//! ## Features
//!
//! - `baked` (default): compile-time-generated emoji + width table
//!   (produced by `build.rs`).
//! - `icu`: runtime ICU4X property lookups, an alternative to `baked` (also
//!   used by the differential test).
//! - `simd` (default): vectorized first-non-ASCII scan in the width fast
//!   paths.
//! - `perf-inline` (default): `#[inline(always)]` on the width hot paths;
//!   opt out for smaller code at some throughput cost.
//! - `trie`: experimental `CodePointTrie` two-level lookup (built alongside
//!   the packtab tables; not the default).
//!
//! With neither `baked` nor `icu`, the ASCII/CJK/PUA fast paths still
//! resolve correctly; the composite emoji/width lookup degrades to width 1,
//! and `Gcb` reports `Other` for every char, so grapheme segmentation falls
//! back to one cluster per char.
//!
//! ## Credits
//!
//! The emoji DFA is provided by [`parley_emoji`] (MIT).
//!
//! [`parley_emoji`]: https://github.com/linebender/parley

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]
#![deny(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![allow(
    clippy::cast_possible_truncation,
    reason = "terminal cell/pixel math truncates to fixed-size types where the range is known-safe"
)]
#[cfg(feature = "baked")]
#[rustfmt::skip]
mod baked;
mod emoji;
#[cfg(feature = "icu")]
mod icu;
mod properties;
mod width;
mod write_order;

/// Re-export the `parley_emoji` DFA + categories so callers don't depend
/// on `parley_emoji` directly.
pub use parley_emoji::{EmojiDFA, EmojiPresentationStyle, EmojiSegmentationCategory};

#[cfg(feature = "icu")]
#[cfg_attr(docsrs, doc(cfg(feature = "icu")))]
pub use icu::width_icu;

pub use emoji::{
    Selector, is_keycap_base, is_vs_base, is_vs_target, is_zwj_target, mark_attaches, mark_is_stray,
};
pub use properties::{
    Gcb, Properties, cell_width, cjk_fast_width, composes_precomposed, emoji_fast_width,
    first_non_ascii, first_non_printable_ascii, is_printable_ascii, is_zero_width, pua_fast_width,
    vs_width,
};
pub use width::{
    cell_advance, cell_col_byte_ceil_from_widths, cell_col_byte_from_widths, cell_col_byte_widths,
    cell_col_char_ceil_from_widths, cell_col_char_end_from_widths, cell_col_char_from_widths,
    cell_width_sum, cell_widths, cell_widths_from_codepoints, grapheme_end_from_widths,
    grapheme_tail_end_from_widths, width_and_standalone, width_and_standalone_with,
};
pub use write_order::{
    EmojiTrace, SplitBoundaries, classify_cell, splice_offset, split_widths, wrap_width,
};

/// CJK width mode: East Asian Width "Ambiguous" chars become 2 cells, as
/// `wcwidth` does under a CJK locale.
static CJK_WIDTH: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Set whether Ambiguous chars are 2 cells wide.
#[inline]
pub fn set_cjk_width(wide: bool) {
    CJK_WIDTH.store(wide, core::sync::atomic::Ordering::Relaxed);
}

/// Whether Ambiguous chars are 2 cells wide.
#[inline]
pub fn cjk_width() -> bool {
    CJK_WIDTH.load(core::sync::atomic::Ordering::Relaxed)
}

/// Repository docs mirrored onto docs.rs.
#[allow(
    clippy::doc_markdown,
    reason = "embedded repository markdown documents LaTeX formulas, not Rust items"
)]
pub mod _documentation {
    #[doc = include_str!("../WIDTH-MODEL.md")]
    pub mod width_model {}
}

#[cfg(test)]
mod tests;
