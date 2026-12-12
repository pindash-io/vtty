// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! OSC payload accumulation and dispatch.

use vtty_core::Perform;

use super::Parser;
use super::state::{OscBuffer, OscUtf8};
use crate::limits::MAX_OSC_PARAMS;
use crate::table::ParseState;

impl<const BATCH: usize, const OSC_CAP: usize> Parser<BATCH, OSC_CAP> {
    /// OSC bulk run.
    ///
    /// Appends everything up to the next C0/C1 boundary in one copy.
    #[inline]
    pub(super) fn advance_osc_run<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
    ) -> usize {
        let run = &bytes[i..];
        let n = self.scanner.first_osc_boundary(run);
        if n > 0 {
            if !self.osc.buffer.is_deferred() {
                self.osc_extend(&run[..n]);
            }
            // Only a run reaching the end of the input can split a sequence; a
            // boundary byte ends the run and UTF-8 never contains one.
            if i + n == bytes.len() {
                self.osc.utf8 = OscUtf8::from_tail(&run[..n]);
            }
            return i + n;
        }
        // Dispatch common terminators and separators inline.
        match bytes[i] {
            0x07 => {
                self.osc_end(p, true, bytes, i);
                self.state = ParseState::Ground;
                i + 1
            }
            0x1b => {
                self.clear_seq_state();
                self.osc_end(p, false, bytes, i);
                self.state = ParseState::Escape;
                i + 1
            }
            0x3b => {
                // Offsets are `;`-free; subtract the separators seen so both buffer
                // modes agree.
                let offset = if let OscBuffer::Deferred { base } = self.osc.buffer {
                    (i - base - (self.osc.num_starts - 1)) as u32
                } else {
                    self.osc.payload.len() as u32
                };
                self.osc_param_boundary(offset);
                i + 1
            }
            _ => {
                // A C1 byte continues a payload when one is owed (`0x9c` is the second
                // byte of U+2700..=U+27BF); otherwise `0x9c` ends the string as `ST`.
                if matches!(bytes[i], 0x80..=0x9f) && self.osc.utf8.continues(bytes, i) {
                    // Recompute from the tail; the counter is seeded only at a
                    // chunk end, so a sequence that both starts and splits
                    // inside one chunk would leave it at zero for the next one.
                    self.osc.utf8 = self.osc.utf8.owed_after(bytes, i);
                    if self.osc.buffer.is_deferred() {
                        self.osc_flush(bytes, i);
                    }
                    self.osc_extend(&[bytes[i]]);
                    return i + 1;
                }
                if self.osc.buffer.is_deferred() {
                    self.osc_flush(bytes, i);
                }
                self.advance_non_ground(p, bytes, i)
            }
        }
    }

    /// Records the start of the next OSC param. `;` separators are not buffered,
    /// so adjacent ranges merge; params past the 16th are dropped.
    #[inline]
    pub(super) const fn osc_param_boundary(&mut self, offset: u32) {
        if self.osc.num_starts > MAX_OSC_PARAMS {
            return;
        }
        self.osc.starts[self.osc.num_starts] = offset;
        self.osc.num_starts += 1;
    }

    /// Appends an OSC payload run, capping at [`OSC_CAP`] and flagging
    /// overflow when the run is truncated (or was already overflowed).
    #[inline(always)]
    pub(super) fn osc_extend(&mut self, run: &[u8]) {
        if self.osc.overflow {
            return;
        }
        let room = OSC_CAP.saturating_sub(self.osc.payload.len());
        let take = run.len().min(room);
        self.osc.payload.extend_from_slice_copy(&run[..take]);
        self.osc.overflow = take < run.len();
    }

    /// Dispatches the collected OSC command and resets the OSC state; an oversized
    /// payload is dropped whole.
    #[inline]
    pub(super) fn osc_end<P: Perform>(
        &mut self,
        p: &mut P,
        bell: bool,
        bytes: &[u8],
        end_pos: usize,
    ) {
        let n = self.osc.num_starts;
        // The cap counts `;`-free bytes; deferred input still holds its
        // `n - 1` separators.
        let payload_len = match self.osc.buffer {
            OscBuffer::Deferred { base } => end_pos - base - (n - 1),
            OscBuffer::Accumulated => self.osc.payload.len(),
        };
        if self.osc.overflow || payload_len > OSC_CAP {
            self.osc_reset();
            return;
        }
        // The two payload modes differ only by the held `;` separators, which
        // shift each offset by `k`.
        let (src, base, shift, last_end) = match self.osc.buffer {
            OscBuffer::Deferred { base } => (bytes, base, 1, end_pos),
            OscBuffer::Accumulated => (&self.osc.payload[..], 0, 0, self.osc.payload.len()),
        };
        let m = n.min(MAX_OSC_PARAMS);
        let mut params = [&[][..]; MAX_OSC_PARAMS];
        for (i, dst) in params.iter_mut().enumerate().take(m) {
            let start = base + self.osc.starts[i] as usize + i * shift;
            let end = if i + 1 < n {
                base + self.osc.starts[i + 1] as usize + i * shift
            } else {
                last_end
            };
            *dst = &src[start..end];
        }
        p.osc_dispatch(&params[..m], bell);
        self.osc_reset();
    }

    /// Resets the OSC accumulation, keeping the payload allocation.
    #[inline(always)]
    pub(super) fn osc_reset(&mut self) {
        self.osc.utf8 = OscUtf8::new();
        self.osc.payload.clear();
        self.osc.overflow = false;
        self.osc.num_starts = 0;
        self.osc.buffer = OscBuffer::Accumulated;
    }

    /// Copies a deferred OSC payload into `payload`.
    #[inline]
    pub(super) fn osc_flush(&mut self, bytes: &[u8], end_pos: usize) {
        let base = match self.osc.buffer {
            OscBuffer::Deferred { base } => base,
            OscBuffer::Accumulated => return, // nothing deferred to flush
        };
        // Bulk-copy the `;`-free segments rather than pushing per byte.
        for part in bytes[base..end_pos].split(|&b| b == 0x3b) {
            self.osc_extend(part);
        }
        self.osc.buffer = OscBuffer::Accumulated;
    }
}
