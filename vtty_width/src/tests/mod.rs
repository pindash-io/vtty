// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crate's unit tests, by subject.
//!
//! The width rules, the emoji predicates, the column mappings, the fast
//! paths, and the ICU4X agreement checks.

mod columns;
mod const_eval;
mod emoji;
mod fast_paths;
mod grapheme;
mod grapheme_differential;
mod icu;
mod properties;
mod source_drift;
mod width;

/// Serialises the tests that read or write the global `CJK_WIDTH` flag.
static CJK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn cjk_guard() -> std::sync::MutexGuard<'static, ()> {
    CJK_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
