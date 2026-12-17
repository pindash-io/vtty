// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CJK width mode: East Asian Width "Ambiguous" chars become 2 cells, as
//! `wcwidth` does under a CJK locale.

use core::sync::atomic::{AtomicBool, Ordering};

static CJK_WIDTH: AtomicBool = AtomicBool::new(false);

/// Sets the process-local CJK width mode (EAW "Ambiguous" = 2 cells).
#[inline]
pub fn set_cjk_width(wide: bool) {
    CJK_WIDTH.store(wide, Ordering::Relaxed);
}

/// Returns the process-local CJK width mode.
#[inline]
#[must_use]
pub fn cjk_width() -> bool {
    CJK_WIDTH.load(Ordering::Relaxed)
}
