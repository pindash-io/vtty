// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ground-state dispatch, covering printable runs, CSI storms, and C0/C1.

use vtty_core::Perform;
use vtty_simd::Scanner;

use super::Parser;
use crate::table::ParseState;
use crate::utf8::decode_utf8;

impl<const BATCH: usize, const OSC_CAP: usize> Parser<BATCH, OSC_CAP> {
    /// Ground state.
    ///
    /// Scan the printable run, then dispatch it in bulk.
    #[inline(always)]
    pub(super) fn advance_ground<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
        valid_end: usize,
    ) -> usize {
        let force_cold = self.force_cold();
        let run = &bytes[i..];
        // An escape sequence can consume past `valid_end`, leaving a stale partial
        // that the next ground pass clears.
        let valid = if i <= valid_end {
            valid_end - i
        } else {
            self.partial.clear();
            run.len()
        };
        let mut pos = 0;
        while pos < valid {
            pos = self.print_ascii_runs(p, run, pos, valid);
            if pos >= valid {
                break;
            }
            let b = run[pos];
            // Dispatch the final byte and params in one pass; otherwise fall
            // through to the match below.
            if !force_cold {
                // Dispatch consecutive `ESC [ …` without a rescan per
                // sequence; the match below takes the rest.
                let mut dispatched = false;
                while let Some(&[0x1b, b'[', ref seq @ ..]) = run.get(pos..valid)
                    && let Some(consumed) = self.try_dispatch_csi(p, seq)
                {
                    pos += 2 + consumed;
                    dispatched = true;
                }
                if dispatched && !matches!(run.get(pos..valid), Some([0x1b, b'[', ..])) {
                    continue;
                }
            }
            match b {
                0x1b => {
                    // Enter the escape state; the byte is consumed.
                    self.clear_seq_state();
                    self.state = ParseState::Escape;
                    return i + pos + 1;
                }
                0x00..=0x1f | 0x7f => {
                    // Execute consecutive C0 controls in one loop; ESC breaks out.
                    for &next in &run[pos..valid] {
                        if matches!(next, 0x1b | 0x20..=0x7e | 0x80..) {
                            break;
                        }
                        p.execute(next);
                        pos += 1;
                    }
                }
                0x80..=0x9f => {
                    // Introducers start a sequence, `ST` is a no-op, other C1
                    // controls execute.
                    let (action, next) = Self::c1_transition(b);
                    self.apply(p, action, b);
                    if next != ParseState::Ground {
                        self.state = next;
                        return i + pos + 1;
                    }
                    pos += 1;
                }
                _ => {
                    // A byte `>= 0xa0` starts a multi-byte UTF-8 sequence.
                    pos += decode_utf8(
                        self.scanner,
                        p,
                        run,
                        valid,
                        pos,
                        #[cfg(feature = "simd")]
                        &mut self.decode_buf,
                    );
                }
            }
        }
        // Consume the run, carried-over partial bytes included.
        i + run.len()
    }

    /// Consumes consecutive printable-ASCII runs, fusing `\n` and `\r\n` line
    /// endings.
    ///
    /// Returns the position of the first non-printable byte, or `valid` when
    /// the run is exhausted.
    #[inline(always)]
    fn print_ascii_runs<P: Perform>(
        &self,
        p: &mut P,
        run: &[u8],
        mut pos: usize,
        valid: usize,
    ) -> usize {
        loop {
            let Some(rem @ [_, ..]) = run.get(pos..valid) else {
                return pos;
            };
            let n = self.scanner.first_non_printable_ascii(rem);
            if n == 0 {
                return pos;
            }
            let (printable, rest) = rem.split_at(n);
            match rest {
                [b'\r', b'\n', next @ ..] => {
                    p.print_crlf_line(printable);
                    pos += n + 2;
                    let Some(next_pos) = scan_ascii_lines_swar(p, next, pos) else {
                        return valid;
                    };
                    pos = next_pos;
                }
                [b'\n', next @ ..] => {
                    p.print_line(printable);
                    pos += n + 1;
                    let Some(next_pos) = scan_ascii_lines_swar(p, next, pos) else {
                        return valid;
                    };
                    pos = next_pos;
                }
                _ => {
                    p.print_bytes(printable);
                    return pos + n;
                }
            }
        }
    }
}

/// Scans subsequent short lines one SWAR word at a time.
///
/// Returns `None` when `tail` is completely consumed (`pos == valid`).
#[inline]
fn scan_ascii_lines_swar<P: Perform>(p: &mut P, mut tail: &[u8], mut pos: usize) -> Option<usize> {
    while !tail.is_empty() {
        let Some(m) = Scanner::first_non_printable_ascii_word(tail) else {
            return Some(pos); // Shorter than one word; let SIMD handle the tail
        };
        if m == 0 {
            return Some(pos);
        }
        let (printable, rest) = tail.split_at(m);
        match rest {
            [b'\r', b'\n', next @ ..] => {
                p.print_crlf_line(printable);
                pos += m + 2;
                tail = next;
            }
            [b'\n', next @ ..] => {
                p.print_line(printable);
                pos += m + 1;
                tail = next;
            }
            _ => {
                p.print_bytes(printable);
                return Some(pos + m);
            }
        }
    }
    None
}
