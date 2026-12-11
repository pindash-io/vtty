// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DCS entry and passthrough handling.

use vtty_core::Perform;

use crate::table::ParseState;

use super::Parser;

impl<const OSC_CAP: usize, const BATCH: usize> Parser<OSC_CAP, BATCH> {
    /// `DcsEntry` dispatch.
    ///
    /// A final byte hooks inline, anything else takes the cold table.
    #[inline(always)]
    pub(super) fn advance_dcs_entry_byte<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let b = bytes[i];
        if matches!(b, 0x40..=0x7e) {
            // As in `apply(HOOK)`, a param-less DCS hooks with `[]`, not `[0]`.
            self.dispatch_hook(p, b);
            self.state = ParseState::DcsPassthrough;
            return i + 1;
        }
        self.advance_non_ground(p, bytes, i)
    }

    /// DCS bulk run.
    ///
    /// Everything up to the next passthrough boundary, in one call.
    #[inline]
    pub(super) fn advance_dcs_run<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let run = &bytes[i..];
        let n = self.scanner.first_dcs_boundary(run);
        if n > 0 {
            p.put_slice(&run[..n]);
            return i + n;
        }
        // Dispatch the common DCS terminator (ESC) inline.
        if bytes[i] == 0x1b {
            self.clear_seq_state();
            p.unhook();
            self.state = ParseState::Escape;
            return i + 1;
        }
        self.advance_non_ground(p, bytes, i)
    }
}
