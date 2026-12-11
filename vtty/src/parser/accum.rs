// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CSI/DCS parameter and intermediate accumulation.

use vtty_core::{Perform, set_param_colon_sep};

use crate::limits::{MAX_PARAM_COUNT, MAX_PARAM_VALUE};
use crate::table::Action;

use super::Parser;

impl<const OSC_CAP: usize, const BATCH: usize> Parser<OSC_CAP, BATCH> {
    #[inline]
    pub(super) fn apply<P: Perform>(&mut self, p: &mut P, action: Action, byte: u8) {
        if action.is_empty() {
            return;
        }
        if action.contains(Action::PRINT) {
            p.print(byte as char);
        }
        if action.contains(Action::CSI_DISPATCH) {
            self.dispatch_csi(p, byte);
        }
        if action.contains(Action::ESC_DISPATCH) {
            self.dispatch_esc(p, byte);
        }
        if action.contains(Action::HOOK) {
            self.dispatch_hook(p, byte);
        }
        if action.contains(Action::PUT) {
            p.put(byte);
        }
        if action.contains(Action::UNHOOK) {
            p.unhook();
        }
        if action.contains(Action::OSC_START) {
            // Same reset as `osc_reset`, but the first param has already begun.
            self.osc_reset();
            self.osc.num_starts = 1;
        }
        if action.contains(Action::OSC_PUT) {
            self.osc_extend(&[byte]);
        }
        if action.contains(Action::OSC_END) {
            // The run fallback already flushed the deferred payload; dispatch from
            // `payload`.
            self.osc_end(p, byte == 0x07, &[], 0);
        }
        // Execute last; CAN/SUB also end a string, so the string dispatches
        // before the control.
        if action.contains(Action::EXECUTE) {
            p.execute(byte);
        }
    }

    pub(super) const fn clear_seq_state(&mut self) {
        self.params.len = 0;
        self.params.sep = 0;
        self.params.param = 0;
        self.params.empty = true;
        self.intermediates.len = 0;
    }

    pub(super) const fn push_intermediate(&mut self, b: u8) {
        if self.intermediates.len >= self.intermediates.bytes.len() {
            return;
        }
        self.intermediates.bytes[self.intermediates.len] = b;
        self.intermediates.len += 1;
    }

    /// Pushes a CSI/DCS parameter, capping at [`MAX_PARAM_COUNT`]. Past the
    /// cap, params are dropped; vte and rio-vt both use 32.
    #[inline]
    pub(super) const fn push_param(&mut self, value: i32) {
        if self.params.len >= MAX_PARAM_COUNT {
            return;
        }
        self.params.values[self.params.len] = value;
        self.params.len += 1;
    }

    /// Accumulates one digit, clamped to 16 bits.
    ///
    /// `param` is always ≤ `MAX_PARAM_VALUE` on entry, so `param * 10 + digit`
    /// cannot overflow and the saturating arithmetic is unnecessary.
    #[inline(always)]
    pub(super) const fn param_digit(&mut self, b: u8) {
        let param = self
            .params
            .param
            .saturating_mul(10)
            .saturating_add(b.saturating_sub(b'0') as i32);
        self.params.param = if param < MAX_PARAM_VALUE {
            param
        } else {
            MAX_PARAM_VALUE
        };
        self.params.empty = false;
    }

    /// Ends a parameter on a `:` separator, pushing it (empty becomes `-1`) and
    /// marking the `sep` bit so `4:2` stays distinct from `4;2`.
    #[inline(always)]
    pub(super) const fn param_colon(&mut self) {
        self.push_param(if self.params.empty {
            -1
        } else {
            self.params.param
        });
        set_param_colon_sep(&mut self.params.sep, self.params.len - 1);
        self.params.param = 0;
        self.params.empty = true;
    }

    /// Ends a parameter on `;`; an empty one becomes `-2`.
    ///
    /// That is distinct from the `-1` colon/trailing empty, so `CSI ; Pr s`
    /// (DECSLRM) differs from `CSI 0;Pr s`, and SGR can tell `;1m` (reset) from
    /// `48;2;r;g;b;m` (ignore).
    #[inline(always)]
    pub(super) const fn param_semicolon(&mut self) {
        self.push_param(if self.params.empty {
            -2
        } else {
            self.params.param
        });
        self.params.param = 0;
        self.params.empty = true;
    }

    /// Accumulates one CSI/DCS param byte (digit/`:`/`;`).
    ///
    /// Returns `false` for any other byte so the caller can handle it.
    #[inline(always)]
    pub(super) const fn param_byte(&mut self, b: u8) -> bool {
        match b {
            b'0'..=b'9' => {
                self.param_digit(b);
                true
            }
            // `;` is tested before `:`; semicolon params dominate real streams.
            b';' => {
                self.param_semicolon();
                true
            }
            b':' => {
                self.param_colon();
                true
            }
            _ => false,
        }
    }

    /// Pushes the trailing parameter before a dispatch.
    ///
    /// A trailing empty becomes `-1` for CSI (SGR ignores it) but stays raw for DCS.
    #[inline]
    pub(super) const fn push_trailing_param(&mut self, sentinel: bool) {
        if self.params.empty && self.params.len == 0 {
            return;
        }
        self.push_param(if sentinel && self.params.empty {
            -1
        } else {
            self.params.param
        });
    }

    /// Returns the collected CSI/DCS parameters.
    #[inline]
    pub(super) fn params(&self) -> &[i32] {
        &self.params.values[..self.params.len]
    }

    /// Returns the collected CSI/DCS/ESC intermediates.
    #[inline]
    pub(super) fn intermediates(&self) -> &[u8] {
        &self.intermediates.bytes[..self.intermediates.len]
    }
}
