// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CJK width mode: East Asian Width "Ambiguous" chars become 2 cells, as
//! `wcwidth` does under a CJK locale.

use core::sync::atomic::{AtomicBool, Ordering};

static CJK_WIDTH: AtomicBool = AtomicBool::new(false);

/// Sets whether Ambiguous chars are 2 cells wide.
#[inline]
pub fn set_cjk_width(wide: bool) {
    CJK_WIDTH.store(wide, Ordering::Relaxed);
}

/// Whether Ambiguous chars are 2 cells wide.
#[inline]
pub fn cjk_width() -> bool {
    CJK_WIDTH.load(Ordering::Relaxed)
}
