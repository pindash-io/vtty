// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CSI, DCS, and ESC dispatch into the `Perform` sink.

use vtty_core::Perform;

use super::Parser;
use crate::limits::{MAX_PARAM_COUNT, MAX_PARAM_VALUE, MAX_SGR_GROUPS};

impl<const BATCH: usize, const OSC_CAP: usize> Parser<BATCH, OSC_CAP> {
    /// Dispatches `CSI a;b;c… m`, three or more parameters. `k` points at the `;`
    /// after `second`; returns the bytes consumed, or `None` to fall back.
    #[inline(always)]
    pub(super) fn dispatch_param_list<P: Perform>(
        &mut self,
        p: &mut P,
        seq: &[u8],
        k: usize,
        first: i32,
        second: i32,
    ) -> Option<usize> {
        self.params.values[0] = first;
        self.params.values[1] = second;
        let (n, m) = self.parse_sgr_tail(seq, k, 2)?;
        // Fuse the following run into `print_sgr`, as `dispatch_final` does
        // for 1-2 params.
        if let Some(end) = printable_ascii_run(seq, m + 1) {
            p.print_sgr(&self.params.values[..n], &seq[m + 1..end]);
            self.params.len = 0;
            return Some(end);
        }
        // No text follows: fold consecutive `CSI … m` into one `print_sgrs`.
        Some(self.fuse_sgr(p, seq, m, n))
    }

    /// Dispatches a complete CSI from the run after `ESC [`, returning the bytes
    /// consumed, or `None` to fall back to the state machine.
    #[inline(always)]
    pub(super) fn try_dispatch_csi<P: Perform>(&mut self, p: &mut P, seq: &[u8]) -> Option<usize> {
        match seq.first()? {
            b'?' if let Some(consumed) = self.dispatch_dec_mode(p, seq) => Some(consumed),
            b'0'..=b'9' if let Some(consumed) = self.dispatch_params(p, seq) => Some(consumed),
            // Bare `m`/`H`/`f` fuse a following printable run, like `dispatch_final`.
            b'm' if let Some(end) = printable_ascii_run(seq, 1) => {
                p.print_sgr(&[], &seq[1..end]);
                Some(end)
            }
            &b @ (b'H' | b'f') if let Some(end) = printable_ascii_run(seq, 1) => {
                p.print_cup(&[], b, &seq[1..end]);
                Some(end)
            }
            &b @ 0x40..=0x7e => {
                // `CSI <final>`: no params or intermediates, so no accumulator to
                // touch.
                p.csi_dispatch(&[], 0, &[], b);
                Some(1)
            }
            _ => self.dispatch_csi_loop(p, seq, 0),
        }
    }

    /// `CSI ? <digits> h|l`: the private-mode shape shells and TUIs emit.
    #[inline(always)]
    pub(super) fn dispatch_dec_mode<P: Perform>(&self, p: &mut P, seq: &[u8]) -> Option<usize> {
        let mut i = 1;
        if !matches!(seq.get(i), Some(b'0'..=b'9')) {
            return None;
        }
        let mode = param_at(seq, &mut i);
        let &next @ (b'h' | b'l') = seq.get(i)? else {
            return None;
        };
        p.csi_dispatch(&[mode], 0, b"?", next);
        Some(i + 1)
    }

    /// One param, two params, or a longer `;`-list, all ending in one final
    /// byte. On failure the accumulator is primed for [`Self::dispatch_csi_loop`].
    #[inline(always)]
    pub(super) fn dispatch_params<P: Perform>(&mut self, p: &mut P, seq: &[u8]) -> Option<usize> {
        let mut i = 0;
        let first = param_at(seq, &mut i);

        match seq.get(i) {
            Some(&(0x40..=0x7e)) => return Some(self.dispatch_final(p, &[first], seq, i)),
            Some(&b';') => {
                let mut j = i + 1;
                let second = param_at(seq, &mut j);
                // A second param needs a digit; `CSI r;H` reports the `-1` the loop
                // would push.
                match seq.get(j) {
                    Some(&(0x40..=0x7e)) if j > i + 1 => {
                        return Some(self.dispatch_final(p, &[first, second], seq, j));
                    }
                    Some(&b';')
                        if let Some(consumed) =
                            self.dispatch_param_list(p, seq, j, first, second) =>
                    {
                        return Some(consumed);
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        self.params.param = first;
        self.params.empty = false;
        self.dispatch_csi_loop(p, seq, i)
    }

    /// The general CSI byte loop, resuming at `i`.
    ///
    /// Intermediates, a private marker that is only valid before any param,
    /// then the final byte.
    #[inline(always)]
    pub(super) fn dispatch_csi_loop<P: Perform>(
        &mut self,
        p: &mut P,
        seq: &[u8],
        mut i: usize,
    ) -> Option<usize> {
        while let Some(&b) = seq.get(i) {
            if self.param_byte(b) {
                i += 1;
                continue;
            }
            match b {
                0x3c..=0x3f => {
                    // A private marker is only valid as a prefix; after params, bail to
                    // the cold path.
                    if self.params.len != 0 || !self.params.empty || self.intermediates.len != 0 {
                        return None;
                    }
                    self.push_intermediate(b);
                    i += 1;
                }
                0x40..=0x7e => {
                    // Param-less CSI dispatches `[]`; a trailing empty param (ConPTY's
                    // `SGR …;m`) is `-1`.
                    self.dispatch_csi(p, b);
                    return Some(i + 1);
                }
                _ => return None,
            }
        }
        None
    }
    pub(super) fn dispatch_csi<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        self.push_trailing_param(true);
        p.csi_dispatch(self.params(), self.params.sep, self.intermediates(), final_byte);
        self.clear_seq_state();
    }

    /// Dispatches a DCS hook with the collected params/intermediates.
    #[inline]
    pub(super) fn dispatch_hook<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        self.push_trailing_param(false);
        p.hook(self.params(), self.intermediates(), final_byte);
        self.clear_seq_state();
    }

    /// Dispatches an `ESC` sequence with the collected intermediates (empty in the
    /// plain Escape state, where no intermediate byte has been seen yet).
    #[inline]
    pub(super) fn dispatch_esc<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        p.esc_dispatch(self.intermediates(), final_byte);
        self.clear_seq_state();
    }

    /// Dispatches a CSI ending at `final_pos`: fuses a following printable run
    /// into `print_cup`/`print_sgr`, or folds consecutive SGRs for a bare `m`.
    /// Returns the bytes consumed.
    #[inline(always)]
    fn dispatch_final<P: Perform>(
        &mut self,
        p: &mut P,
        params: &[i32],
        seq: &[u8],
        final_pos: usize,
    ) -> usize {
        let final_byte = seq[final_pos];
        if let Some(end) = fusion_end(seq, final_pos) {
            match final_byte {
                b'H' | b'f' => p.print_cup(params, final_byte, &seq[final_pos + 1..end]),
                _ => p.print_sgr(params, &seq[final_pos + 1..end]),
            }
            return end;
        }
        if final_byte == b'm' {
            let n = params.len();
            self.params.values[..n].copy_from_slice(params);
            return self.fuse_sgr(p, seq, final_pos, n);
        }
        p.csi_dispatch(params, 0, &[], final_byte);
        final_pos + 1
    }

    /// Folds the SGR at `final_pos` (params in `values[..n]`) with consecutive
    /// `CSI … m` and the following printable run into one dispatch. Returns the
    /// bytes consumed.
    #[inline]
    fn fuse_sgr<P: Perform>(&mut self, p: &mut P, seq: &[u8], final_pos: usize, n: usize) -> usize {
        let (ends, count, pos) = self.accumulate_sgr(seq, final_pos, n);

        let end = match printable_ascii_run(seq, pos) {
            Some(end) => {
                p.print_sgrs(
                    &self.params.values[..ends[count]],
                    &ends[..count + 1],
                    &seq[pos..end],
                );
                end
            }
            None => {
                for i in 0..count {
                    p.csi_dispatch(&self.params.values[ends[i]..ends[i + 1]], 0, &[], b'm');
                }
                pos
            }
        };
        self.params.len = 0;
        end
    }

    /// Accumulates consecutive SGRs after `final_pos` into `values`, returning
    /// the group ends, the count, and the position after the last SGR.
    #[inline]
    fn accumulate_sgr(
        &mut self,
        seq: &[u8],
        final_pos: usize,
        n: usize,
    ) -> ([usize; MAX_SGR_GROUPS + 1], usize, usize) {
        let mut ends = [0_usize; MAX_SGR_GROUPS + 1];
        let mut count = 1;
        let mut pos = final_pos + 1;

        ends[count] = n;

        while count < MAX_SGR_GROUPS
            && matches!(seq.get(pos..pos + 3), Some([b'\x1b', b'[', b'0'..=b'9']))
            && let Some((end, m)) = self.parse_sgr(seq, pos + 2, ends[count])
        {
            count += 1;
            pos = m + 1;
            ends[count] = end;
        }
        (ends, count, pos)
    }

    /// Parses the `;`-separated tail into `values[n..]`, returning
    /// `(params_end, m)` — the params end and `m` offset — or `None`.
    #[inline(always)]
    fn parse_sgr_tail(&mut self, seq: &[u8], mut k: usize, mut n: usize) -> Option<(usize, usize)> {
        while n < MAX_PARAM_COUNT && matches!(seq.get(k..k + 2), Some([b';', b'0'..=b'9'])) {
            let mut next = k + 1;
            self.params.values[n] = param_at(seq, &mut next);
            n += 1;
            k = next;
        }
        matches!(seq.get(k), Some(b'm')).then_some((n, k))
    }

    /// Parses one SGR from `seq[start..]` into `values[base..]`, returning
    /// `(params_end, m)`, or `None` for a non-`;`-separated shape or when the
    /// buffer is full.
    #[inline(always)]
    fn parse_sgr(&mut self, seq: &[u8], start: usize, base: usize) -> Option<(usize, usize)> {
        if base >= MAX_PARAM_COUNT {
            return None;
        }
        let mut i = start;
        self.params.values[base] = param_at(seq, &mut i);
        self.parse_sgr_tail(seq, i, base + 1)
    }
}

const _: () = assert!(
    MAX_PARAM_VALUE >= 0 && MAX_PARAM_VALUE <= (i32::MAX - 9) / 10,
    "MAX_PARAM_VALUE must allow `v * 10 + digit` without i32 overflow in param_at"
);

/// Parses one decimal CSI parameter at `*i`, clamped to [`MAX_PARAM_VALUE`].
/// Absent digits read as `0`.
#[inline(always)]
const fn param_at(seq: &[u8], i: &mut usize) -> i32 {
    let mut v = 0_i32;
    let mut idx = *i;
    while idx < seq.len() {
        let mul = v.wrapping_mul(10);
        let digit = seq[idx].wrapping_sub(b'0');
        if digit > 9 {
            break;
        }
        let next = mul + digit as i32;
        v = if next > MAX_PARAM_VALUE { MAX_PARAM_VALUE } else { next };
        idx += 1;
    }
    *i = idx;
    v
}

/// Exclusive end of the printable-ASCII run at `i`, or `None` when `i` is
/// past the end or the byte there is not printable (`0x20..=0x7e`).
#[inline(always)]
const fn printable_ascii_run(seq: &[u8], mut i: usize) -> Option<usize> {
    let start = i;
    while i < seq.len() && matches!(seq[i], 0x20..=0x7e) {
        i += 1;
    }
    if i > start {
        return Some(i);
    }
    None
}

/// Exclusive end of the printable run a CUP/HVP (`H`/`f`) or SGR (`m`) final
/// byte fuses, or `None` when the final byte does not fuse a following run.
#[inline(always)]
const fn fusion_end(seq: &[u8], final_pos: usize) -> Option<usize> {
    if matches!(seq[final_pos], b'H' | b'f' | b'm') {
        printable_ascii_run(seq, final_pos + 1)
    } else {
        None
    }
}
