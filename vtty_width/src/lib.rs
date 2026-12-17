// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Display cell widths and emoji segmentation for terminals.
//!
//! [`_documentation::width_model`] contains the full model: Layers 1–3, the
//! symbol-to-code binding, the invariants, and the Unicode conformance counts
//! with the deliberate terminal overrides.
//!
//! ## Features
//!
//! - `baked` (default): compile-time-generated emoji + width table
//!   (produced by `build.rs`).
//! - `icu`: runtime ICU4X property lookups, an alternative to `baked` (also
//!   used by the differential test).
//! - `simd` (default): vectorized first-non-ASCII scan in the width fast
//!   paths.
//! - `trie`: experimental `CodePointTrie` two-level lookup (built alongside
//!   the packtab tables; not the default).
//!
//! With neither `baked` nor `icu`, the ASCII/CJK/PUA fast paths still
//! resolve correctly; the composite emoji/width lookup degrades to width 1,
//! and [`Gcb`] reports `Other` for every char, so grapheme segmentation falls
//! back to one cluster per char.
//!
//! ## Usage
//!
//! ```rust
//! use vtty_width::{cell_advance, cell_width, cell_widths};
//!
//! # #[cfg(any(feature = "baked", feature = "icu"))]
//! # {
//! assert_eq!(cell_width('泳'), Some(2));
//! assert_eq!(cell_width('\u{1F3FB}'), Some(2)); // lone skin-tone swatch
//! assert_eq!(cell_widths("⚠\u{FE0F}"), [2, 0]); // VS16 widens the base
//! assert_eq!(cell_widths("👨\u{200D}👩\u{200D}👧"), [2, 0, 0, 0, 0]); // ZWJ family
//! # }
//! assert_eq!(cell_advance(16.0, 10.0), 20.0); // 1.6 cells snaps to 2 cells
//! ```
//!
//! ## API
//!
//! - Width: [`cell_width`], [`cell_widths`], [`cell_widths_from_chars`],
//!   [`cell_widths_from_codepoints`], [`cell_width_sum`],
//!   [`width_and_standalone`], [`cell_advance`].
//! - Offset mapping: [`TextWidths`], [`cell_col_byte_widths`].
//! - CJK width mode: [`cjk_width`], [`set_cjk_width`].
//! - Predicates: [`vs_width`], [`is_zero_width`], [`has_precomposed`].
//! - Emoji segmentation: [`is_attachable_to_base`], [`is_keycap_base`],
//!   [`is_vs_base`], [`is_vs_target`], [`is_zwj_target`], [`Selector`].
//! - Write order (Layer 3): [`Boundary`], [`EmojiTrace`], [`SplitBoundaries`],
//!   [`classify_cell`], [`splice_offset`], [`wrap_width`].
//! - [`Properties`]: packed emoji flags and width in one lookup; [`Gcb`] the
//!   grapheme cluster break symbol.
//! - Emoji DFA: [`EmojiDFA`], [`EmojiPresentationStyle`],
//!   [`EmojiSegmentationCategory`] (re-exported from `parley_emoji`);
//!   `width_icu` (feature `icu`) is the runtime alternative to the baked
//!   table.
//!
//! ## Formal verification
//!
//! The width model is formalized and proved in Lean 4 under
//! [`proofs/`](https://github.com/pindash-io/vtty/tree/main/proofs) (see
//! [`_documentation::width_model`] for the binding): Layer 1 overrides, the
//! Layer 2 UTS #51 merge rules, Theorem 1's non-compositionality, and the
//! `splice_offset` monotonicity invariant.
//!
//! ## Credits
//!
//! The emoji DFA is [`parley_emoji`](https://github.com/linebender/parley) (MIT).

#![no_std]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "terminal cell/pixel math truncates to fixed-size types where the range is known-safe"
)]

extern crate alloc;
#[cfg(test)]
extern crate std;

#[cfg(feature = "baked")]
#[rustfmt::skip]
mod baked;
mod cjk;
mod emoji;
#[cfg(feature = "icu")]
mod icu;
mod properties;
mod width;
mod write_order;

pub use cjk::{cjk_width, set_cjk_width};
pub use emoji::{
    Selector, is_attachable_to_base, is_keycap_base, is_vs_base, is_vs_target, is_zwj_target,
};
#[cfg(feature = "icu")]
#[cfg_attr(docsrs, doc(cfg(feature = "icu")))]
pub use icu::width_icu;
/// Re-exports the `parley_emoji` DFA + categories so callers don't depend
/// on `parley_emoji` directly.
pub use parley_emoji::{EmojiDFA, EmojiPresentationStyle, EmojiSegmentationCategory};
pub use properties::{
    Gcb, Properties, cell_width, cjk_fast_width, emoji_fast_width, has_precomposed, is_zero_width,
    pua_fast_width, vs_width,
};
pub use width::{
    TextWidths, cell_advance, cell_col_byte_widths, cell_width_sum, cell_widths,
    cell_widths_from_chars, cell_widths_from_codepoints, width_and_standalone,
};
pub use write_order::{
    Boundary, EmojiTrace, SplitBoundaries, classify_cell, splice_offset, wrap_width,
};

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
