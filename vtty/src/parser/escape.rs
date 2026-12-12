// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Escape and non-ground state handling.

use vtty_core::Perform;

use super::Parser;
use super::state::OscBuffer;
use crate::table::{Action, ParseState, transition};

impl<const OSC_CAP: usize, const BATCH: usize> Parser<OSC_CAP, BATCH> {
    /// Raw 8-bit C1 maps to (action, next state).
    ///
    /// An introducer starts its sequence, `ST` (`0x9c`) is a no-op, and any
    /// other control executes and returns to ground.
    ///
    /// [DEC parser state diagram]: https://vt100.net/emu/dec_ansi_parser
    #[inline]
    pub(super) const fn c1_transition(b: u8) -> (Action, ParseState) {
        match b {
            // DCS
            0x90 => (Action::NONE, ParseState::DcsEntry),
            // SOS
            0x98 => (Action::NONE, ParseState::SosPmApcString),
            // CSI
            0x9b => (Action::NONE, ParseState::CsiEntry),
            // ST
            0x9c => (Action::NONE, ParseState::Ground),
            // OSC
            0x9d => (Action::OSC_START, ParseState::OscString),
            // PM/APC
            0x9e | 0x9f => (Action::NONE, ParseState::SosPmApcString),
            // other C1
            _ => (Action::EXECUTE, ParseState::Ground),
        }
    }

    /// Escape-sequence states, kept cold and out of the hot loop.
    #[inline(never)]
    pub(super) fn advance_non_ground<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let b = bytes[i];
        let state = self.state;

        match b {
            // ESC aborts the sequence and starts over, then the table re-enters.
            0x1b => self.clear_seq_state(),
            // The string exit fires first, then execute or re-enter (DEC "anywhere").
            0x80..=0x9f => {
                match state {
                    ParseState::OscString => self.osc_end(p, false, bytes, i),
                    ParseState::DcsPassthrough => p.unhook(),
                    _ => {}
                }
                self.clear_seq_state();
                let (action, next) = Self::c1_transition(b);
                self.apply(p, action, b);
                self.state = next;
                return i + 1;
            }
            // Only rare bytes reach here; the common shapes dispatch inline in `advance`.
            // A `Csi*` final byte always dispatches, so skip the table lookup.
            0x40..=0x7e
                if !self.force_cold()
                    && matches!(
                        state,
                        ParseState::CsiEntry | ParseState::CsiParam | ParseState::CsiIntermediate
                    ) =>
            {
                // Same trailing-empty sentinel as the bulk/apply CSI paths.
                self.dispatch_csi(p, b);
                self.state = ParseState::Ground;
                return i + 1;
            }
            // Parameter / intermediate accumulation for CSI, DCS and ESC states.
            _ => match state {
                ParseState::CsiEntry
                | ParseState::CsiParam
                | ParseState::CsiIntermediate
                | ParseState::DcsEntry
                | ParseState::DcsParam
                | ParseState::DcsIntermediate => match b {
                    0x20..=0x2f => self.push_intermediate(b),
                    b'0'..=b'9' => self.param_digit(b),
                    b':' => self.param_colon(),
                    b';' => self.param_semicolon(),
                    // Private markers (`<` `=` `>` `?`).
                    0x3c..=0x3f => self.push_intermediate(b),
                    _ => {}
                },
                ParseState::Escape | ParseState::EscapeIntermediate if matches!(b, 0x20..=0x2f) => {
                    self.push_intermediate(b);
                }
                _ => {}
            },
        }

        let (action, next) = transition(state, b);
        self.apply(p, action, b);
        self.state = next;
        // Ground clears collected params, so bulk CSI cannot inherit a stale or
        // ignored sequence.
        if next == ParseState::Ground {
            self.clear_seq_state();
        }
        i + 1
    }

    /// Escape-state dispatch.
    ///
    /// Introducers (`[`, `]`, `P`, `X`/`^`/`_`), `ESC` finals, intermediates
    /// and C0 controls.
    #[inline(always)]
    pub(super) fn advance_escape_byte<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let b = bytes[i];

        match b {
            0x5b => {
                self.state = ParseState::CsiEntry;
                i + 1
            }
            0x5d => {
                self.osc.payload.clear();
                self.osc.overflow = false;
                self.osc.num_starts = 1;
                self.osc.buffer = OscBuffer::Deferred { base: i + 1 };
                self.state = ParseState::OscString;
                i + 1
            }
            0x50 => {
                self.state = ParseState::DcsEntry;
                i + 1
            }
            0x58 | 0x5e | 0x5f => {
                self.state = ParseState::SosPmApcString;
                i + 1
            }
            // Charset, DECALN, and UTF-8 select dispatch inline; the
            // table costs ~4 ns more.
            0x20..=0x2f if matches!(bytes.get(i + 1), Some(0x30..=0x7e)) => {
                p.esc_dispatch(&bytes[i..i + 1], bytes[i + 1]);
                self.state = ParseState::Ground;
                i + 2
            }
            0x20..=0x2f => {
                self.push_intermediate(b);
                self.state = ParseState::EscapeIntermediate;
                i + 1
            }
            // ESC finals (`esc_dispatch`) are disjoint from introducers, so arm
            // order is free.
            0x30..=0x4f | 0x51..=0x57 | 0x59 | 0x5a | 0x5c | 0x60..=0x7e => {
                self.dispatch_esc(p, b);
                self.state = ParseState::Ground;
                i + 1
            }
            0x00..=0x17 | 0x19 | 0x1c..=0x1f => {
                p.execute(b);
                i + 1
            }
            0x18 | 0x1a => {
                p.execute(b);
                self.state = ParseState::Ground;
                i + 1
            }
            _ => self.advance_non_ground(p, bytes, i),
        }
    }

    /// CSI/DCS parameter run.
    ///
    /// Digits, `;` and `:` never dispatch, so one loop consumes them.
    #[inline(always)]
    pub(super) fn advance_param_run<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let mut j = i;
        while j < bytes.len() && self.param_byte(bytes[j]) {
            j += 1;
        }
        if j > i {
            return j;
        }
        self.advance_non_ground(p, bytes, i)
    }
}
