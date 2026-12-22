// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Incremental UTF-8 decoding for the byte parser.

use vtty_core::Perform;
use vtty_simd::Scanner;
#[cfg(all(feature = "simd", not(feature = "simd_transcode")))]
use vtty_simd::decode_utf8_n;
#[cfg(feature = "simd")]
use vtty_simd::fearless_simd::Simd;

use crate::limits::MAX_UTF8_CONTINUATIONS;

/// A partially-decoded UTF-8 code point carried across `advance` calls.
///
/// Multi-byte code points are decoded incrementally.
///
/// The lead byte at the end of one chunk, and any continuation bytes that
/// already arrived, are held here until the remaining continuation bytes
/// arrive in a later chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PartialUtf8 {
    /// The code point bits accumulated so far.
    cp: u32,
    /// Continuation bytes still needed to complete it (`0` = none pending).
    need: u8,
}

impl PartialUtf8 {
    /// An empty (idle) partial.
    pub(crate) const DEFAULT: Self = Self { cp: 0, need: 0 };

    /// Whether a code point is mid-decode.
    pub(crate) const fn pending(self) -> bool {
        self.need > 0
    }

    /// The accumulated code point (valid once [`Self::pending`] is `false`
    /// after a [`Self::feed`] that consumed a continuation byte).
    pub(crate) const fn codepoint(self) -> u32 {
        self.cp
    }

    /// Feeds one byte into the pending sequence. Returns `true` when the byte
    /// was consumed as a continuation (the sequence is then complete iff
    /// [`Self::pending`] is now `false`). Returns `false` when the byte was
    /// not a continuation: the partial is cleared and the caller must emit
    /// U+FFFD and reprocess the byte.
    #[inline(always)]
    #[must_use]
    pub(crate) const fn feed(&mut self, b: u8) -> bool {
        // `need > 0` rejects a stray continuation with no pending lead.
        if self.need > 0 && matches!(b, 0x80..0xc0) {
            // A code point needs at most 21 bits (3 lead + 3×6 continuation),
            // so `cp << 6` never overflows `u32`.
            self.cp = (self.cp << 6) | (b & 0x3f) as u32;
            self.need -= 1;
            true
        } else {
            self.need = 0;
            false
        }
    }

    /// Clears the pending partial, discarding any accumulated bits.
    pub(crate) const fn clear(&mut self) {
        self.need = 0;
    }
}

impl Default for PartialUtf8 {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Expected length and lead bits for a UTF-8 lead byte, from one range
/// dispatch; `expected_len` is `0` for invalid and continuation bytes.
#[inline]
const fn utf8_lead(lead: u8) -> (usize, u32) {
    match lead {
        0x00..=0x7f => (1, lead as u32),
        0xc2..=0xdf => (2, (lead & 0x1f) as u32),
        0xe0..=0xef => (3, (lead & 0x0f) as u32),
        0xf0..=0xf4 => (4, (lead & 0x07) as u32),
        _ => (0, 0),
    }
}

/// Whether `second` fits `lead`; the four constrained leads (`0xe0`, `0xed`,
/// `0xf0`, `0xf4`) reject the non-shortest and surrogate ranges.
#[inline]
const fn utf8_second_byte_valid(lead: u8, second: u8) -> bool {
    match lead {
        0xe0 => matches!(second, 0xa0..=0xbf),
        0xed => matches!(second, 0x80..=0x9f),
        0xf0 => matches!(second, 0x90..=0xbf),
        0xf4 => matches!(second, 0x80..=0x8f),
        _ => true,
    }
}

/// Walks back from `i` over continuation bytes to the lead, returning
/// `(back, need)`.
///
/// `back` is the continuations walked; `need` is the continuations the lead
/// requires (`0` when the byte before the walk is no lead). A lead outside the
/// slice reads as `back as usize == i`.
pub(crate) const fn utf8_lead_back(bytes: &[u8], i: usize) -> (u8, u8) {
    let mut back = 0_u8;
    let mut j = i;
    while j > 0 && back < 3 && matches!(bytes[j - 1], 0x80..=0xbf) {
        j -= 1;
        back += 1;
    }
    if j == 0 {
        return (back, 0);
    }
    let need = match bytes[j - 1] {
        0xc2..=0xdf => 1,
        0xe0..=0xef => 2,
        0xf0..=0xf4 => 3,
        _ => 0,
    };
    (back, need)
}

/// If `s` ends with a partial UTF-8 sequence, return the index where the
/// partial starts (the valid-prefix length) and the partial to carry into the
/// next call.
pub(crate) const fn trailing_partial(s: &[u8]) -> Option<(usize, PartialUtf8)> {
    let len = s.len();
    if len == 0 {
        return None;
    }
    let last = s[len - 1];
    if last < 0x80 {
        return None; // complete ASCII
    }
    if matches!(last, 0xc2..=0xf4) {
        // A lead byte at the very end.
        let (expected, cp) = utf8_lead(last);
        return Some((len - 1, PartialUtf8 { cp, need: (expected - 1) as u8 }));
    }
    // Not a valid lead nor a continuation; the main loop decodes it as U+FFFD.
    if !matches!(last, 0x80..0xc0) {
        return None;
    }
    // Walk back over continuation bytes to the lead byte.
    let mut back = 1;
    while back < MAX_UTF8_CONTINUATIONS && len > back {
        let b = s[len - 1 - back];
        if matches!(b, 0x80..0xc0) {
            back += 1;
        } else {
            break;
        }
    }
    // All continuation bytes and no lead byte is not a partial but invalid
    // UTF-8; the main loop decodes it as U+FFFD.
    if back >= len {
        return None;
    }
    let lead_idx = len - 1 - back;
    let lead = s[lead_idx];
    let (expected, lead_cp) = utf8_lead(lead);
    let have = back + 1;
    if expected == 0 || have >= expected {
        return None;
    }
    // An out-of-range second byte (`0xf4 0xad`, `0xe0 0x80`, …) is invalid
    // UTF-8, not a truncated partial; the main loop decodes it as U+FFFD.
    if have >= 2 && !utf8_second_byte_valid(lead, s[lead_idx + 1]) {
        return None;
    }
    let mut cp = lead_cp;
    let mut idx = lead_idx + 1;
    while idx < s.len() {
        cp = (cp << 6) | (s[idx] & 0x3f) as u32;
        idx += 1;
    }
    Some((lead_idx, PartialUtf8 { cp, need: (expected - have) as u8 }))
}

/// Flushes `buf[..n]` via `print_codepoints` if non-empty, resetting `n`.
#[inline(always)]
fn flush_cps<P: Perform>(p: &mut P, buf: &[u32], n: &mut usize) {
    if *n == 0 {
        return;
    }
    p.print_codepoints(&buf[..*n]);
    *n = 0;
}

/// Pushes one code point into the batch, flushing via `print_codepoints` when
/// the buffer fills.
#[inline(always)]
fn push_cp<P: Perform>(p: &mut P, buf: &mut [u32], n: &mut usize, cp: u32) {
    buf[*n] = cp;
    *n += 1;
    if *n == buf.len() {
        p.print_codepoints(&buf[..*n]);
        *n = 0;
    }
}

/// Scalar mixed-window loop.
///
/// ASCII runs via `print_bytes`, multi-byte via `print_codepoints`.
#[cfg(all(feature = "simd", not(feature = "simd_transcode")))]
#[inline(always)]
fn scalar_mixed_loop<S: Simd, P: Perform>(simd: S, p: &mut P, s: &[u8], buf: &mut [u32]) -> usize {
    let mut i = 0;
    let mut n = 0;

    while let Some(rem) = s.get(i..)
        && let Some(&b) = rem.first()
    {
        match b {
            // Flush pending code points and leave ESC for the state machine.
            0x1b => {
                flush_cps(p, buf, &mut n);
                return i;
            }
            // C0 control and DEL.
            0x00..=0x1f | 0x7f => {
                flush_cps(p, buf, &mut n);
                p.execute(b);
                i += 1;
            }
            // Printable ASCII run (0x20..=0x7e), SIMD-scanned, with print+LF fusion.
            0x20..=0x7e => {
                flush_cps(p, buf, &mut n);
                let run = vtty_simd::first_non_printable_ascii(simd, rem);
                let (line, rest) = rem.split_at(run);
                match rest {
                    [b'\r', b'\n', ..] => {
                        p.print_crlf_line(line);
                        i += run + 2;
                    }
                    [b'\n', ..] => {
                        p.print_line(line);
                        i += run + 1;
                    }
                    _ => {
                        p.print_bytes(line);
                        i += run;
                    }
                }
            }
            // 2-byte lead (may decode to a 2-byte C1 control U+0080..=U+009F).
            0xc2..=0xdf if let Some(chunk) = rem.first_chunk::<2>() => {
                // 8-wide SIMD batch fast path, tried only for 2-byte runs;
                // probing is slower than scalar for isolated code points.
                let batch = rem.len() >= 16 && matches!(rem[2], 0xc2..=0xdf);
                let (count, consumed) = if batch {
                    vtty_simd::decode_2byte_run(simd, rem, &mut buf[n..])
                } else {
                    (0, 0)
                };
                if count > 0 {
                    n += count;
                    i += consumed;
                    if n == buf.len() {
                        p.print_codepoints(buf);
                        n = 0;
                    }
                    continue;
                }
                let cp = decode_utf8_n(chunk);
                if cp <= 0x9f {
                    flush_cps(p, buf, &mut n);
                    p.execute(cp as u8);
                } else {
                    push_cp(p, buf, &mut n, cp);
                }
                i += 2;
            }
            // 3-byte lead (never C1): 4-wide SIMD batch fast path, then 3-byte fallback.
            0xe0..=0xef if let Some(chunk) = rem.first_chunk::<3>() => {
                let (count, consumed) = vtty_simd::decode_3byte_run(simd, rem, &mut buf[n..]);
                if count > 0 {
                    n += count;
                    i += consumed;
                    if n == buf.len() {
                        p.print_codepoints(buf);
                        n = 0;
                    }
                    continue;
                }
                push_cp(p, buf, &mut n, decode_utf8_n(chunk));
                i += 3;
            }
            // 4-byte lead (never C1).
            0xf0..=0xf4 if let Some(chunk) = rem.first_chunk::<4>() => {
                push_cp(p, buf, &mut n, decode_utf8_n(chunk));
                i += 4;
            }
            _ => break,
        }
    }

    flush_cps(p, buf, &mut n);
    i
}

/// Decodes validated UTF-8 in blocks, dispatching a control-free run with one call.
#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn transcode_dispatch<S: Simd, P: Perform>(simd: S, p: &mut P, s: &[u8], buf: &mut [u32]) -> usize {
    // A 64-byte block emits at most 54 code points; below that, `transcode_utf8`
    // stays on the scalar tail.
    let mut i = 0;
    while let Some(remainder) = s.get(i..)
        && !remainder.is_empty()
    {
        let (count, consumed) = vtty_simd::transcode_utf8(simd, remainder, buf);
        if consumed == 0 {
            break;
        }
        let Some(cps) = buf.get(..count) else { break };

        let mut rest = cps;
        while let Some(idx) = vtty_simd::first_control(simd, rest) {
            if idx > 0 {
                p.print_codepoints(&rest[..idx]);
            }
            p.execute(rest[idx] as u8);
            rest = &rest[idx + 1..];
        }
        if !rest.is_empty() {
            p.print_codepoints(rest);
        }
        i += consumed;
    }
    i
}

/// Returns the SIMD decode window's bytes consumed, or `None` to fall through
/// to the scalar path (invalid UTF-8).
#[cfg(feature = "simd")]
#[inline(always)]
fn decode_utf8_simd<S: Simd, P: Perform>(
    simd: S,
    p: &mut P,
    bytes: &[u8],
    valid: usize,
    pos: usize,
    buf: &mut [u32],
) -> Option<usize> {
    // The window ends at the next ESC (it must reach the escape state, not
    // `execute`) or at the input end; long windows cap at 4096.
    let mut end = (pos + crate::limits::SIMD_UTF8_CHUNK).min(valid);
    let rel = vtty_simd::first_esc(simd, bytes.get(pos..end)?);
    if rel < end - pos {
        end = pos + rel;
    }
    if end < valid {
        // Back off to a UTF-8 char boundary so a sequence is never split.
        let start = end;
        while end > pos && (bytes[end] & 0xc0) == 0x80 {
            end -= 1;
        }
        if end == pos {
            end = start;
        }
    }
    let s = simdutf8::basic::from_utf8(bytes.get(pos..end)?).ok()?;
    Some(
        cfg_select! {
            feature = "simd_transcode" => transcode_dispatch(simd, p, s.as_bytes(), buf),
            _ => scalar_mixed_loop(simd, p, s.as_bytes(), buf),
        }
        .max(1),
    )
}

/// Decodes multi-byte UTF-8 starting at `bytes[pos]` (a lead byte `>= 0xa0`),
/// returning bytes consumed (at least 1).
///
/// With `simd`, a window is validated by `simdutf8` and dispatched in bulk;
/// scalar decodes one code point at a time. The window ends at the next `ESC`,
/// which is never a continuation byte.
///
/// Both paths follow W3C "Substitution of Maximal Subparts".
///
/// A truncated or ill-formed sequence yields one U+FFFD, and a standalone C1
/// byte (`0x80..=0x9f`) dispatches through [`Perform::execute`].
#[inline(always)]
pub(crate) fn decode_utf8<P: Perform>(
    scanner: Scanner,
    p: &mut P,
    bytes: &[u8],
    valid: usize,
    pos: usize,
    #[cfg(feature = "simd")] buf: &mut [u32],
) -> usize {
    #[cfg(feature = "simd")]
    if let Some(n) = vtty_simd::dispatch!(scanner.level, simd => decode_utf8_simd(simd, p, bytes, valid, pos, buf))
    {
        return n;
    }
    #[cfg(not(feature = "simd"))]
    let _ = &scanner;
    scalar_decode_utf8(p, bytes, valid, pos)
}

/// The scalar fallback: batches consecutive non-ASCII code points into one
/// `print_codepoints`; stops below `0xa0` for the caller's dispatch.
#[inline(always)]
fn scalar_decode_utf8<P: Perform>(p: &mut P, bytes: &[u8], valid: usize, pos: usize) -> usize {
    // Batch consecutive non-ASCII code points into one `print_codepoints`;
    // stop below `0xa0` for the caller's dispatch.
    let Some(window) = bytes.get(pos..valid) else {
        return 1;
    };
    const SCALAR_BATCH: usize = 32;
    let mut buf = [0_u32; SCALAR_BATCH];
    let mut n = 0;
    let mut consumed = 0;
    // Valid chars, then one U+FFFD per invalid maximal subpart, as
    // `(code point, byte length)` pairs.
    let cps = window.utf8_chunks().flat_map(|chunk| {
        chunk.valid().chars().map(|c| (u32::from(c), c.len_utf8())).chain(
            (!chunk.invalid().is_empty())
                .then_some((char::REPLACEMENT_CHARACTER as u32, chunk.invalid().len())),
        )
    });
    for (cp, len) in cps {
        if cp < 0xa0 {
            // A C1 control (U+0080..=U+009F) decoded from its 2-byte form.
            flush_cps(p, &buf, &mut n);
            p.execute(cp as u8);
        } else {
            push_cp(p, &mut buf, &mut n, cp);
        }
        consumed += len;
        if matches!(window.get(consumed), None | Some(..0xa0)) {
            break;
        }
    }
    flush_cps(p, &buf, &mut n);
    consumed.max(1)
}

#[cfg(test)]
mod utf8_tests {
    use super::*;

    #[test]
    fn utf8_lead_lengths_and_bits() {
        assert_eq!(utf8_lead(0x00), (1, 0x00));
        assert_eq!(utf8_lead(0x7f), (1, 0x7f));
        assert_eq!(utf8_lead(0xc2), (2, 0x02));
        assert_eq!(utf8_lead(0xdf), (2, 0x1f));
        assert_eq!(utf8_lead(0xe0), (3, 0x00));
        assert_eq!(utf8_lead(0xef), (3, 0x0f));
        assert_eq!(utf8_lead(0xf0), (4, 0x00));
        assert_eq!(utf8_lead(0xf4), (4, 0x04));
        // Continuation, overlong, and out-of-range bytes are invalid leads.
        assert_eq!(utf8_lead(0x80), (0, 0));
        assert_eq!(utf8_lead(0xbf), (0, 0));
        assert_eq!(utf8_lead(0xc0), (0, 0));
        assert_eq!(utf8_lead(0xc1), (0, 0));
        assert_eq!(utf8_lead(0xf5), (0, 0));
        assert_eq!(utf8_lead(0xff), (0, 0));
    }

    #[test]
    fn utf8_second_byte_constraints() {
        // 0xe0: only 0xa0..=0xbf (no overlong).
        assert!(!utf8_second_byte_valid(0xe0, 0x9f));
        assert!(utf8_second_byte_valid(0xe0, 0xa0));
        assert!(utf8_second_byte_valid(0xe0, 0xbf));
        assert!(!utf8_second_byte_valid(0xe0, 0xc0));
        // 0xed: only 0x80..=0x9f (no surrogates).
        assert!(!utf8_second_byte_valid(0xed, 0x7f));
        assert!(utf8_second_byte_valid(0xed, 0x80));
        assert!(utf8_second_byte_valid(0xed, 0x9f));
        assert!(!utf8_second_byte_valid(0xed, 0xa0));
        // 0xf0: only 0x90..=0xbf (no overlong).
        assert!(!utf8_second_byte_valid(0xf0, 0x8f));
        assert!(utf8_second_byte_valid(0xf0, 0x90));
        assert!(utf8_second_byte_valid(0xf0, 0xbf));
        // 0xf4: only 0x80..=0x8f (no > U+10FFFF).
        assert!(utf8_second_byte_valid(0xf4, 0x80));
        assert!(utf8_second_byte_valid(0xf4, 0x8f));
        assert!(!utf8_second_byte_valid(0xf4, 0x90));
        // Unconstrained leads accept any continuation.
        assert!(utf8_second_byte_valid(0xe1, 0x80));
        assert!(utf8_second_byte_valid(0xc2, 0x80));
    }

    #[test]
    fn trailing_partial_detects_truncation() {
        // Empty and ASCII tails have no partial.
        assert_eq!(trailing_partial(b""), None);
        assert_eq!(trailing_partial(b"abc"), None);
        // A lead byte at the very end is a partial.
        assert_eq!(trailing_partial(b"ab\xe4"), Some((2, PartialUtf8 { cp: 0x04, need: 2 })));
        // Invalid and overlong bytes are not partials.
        assert_eq!(trailing_partial(b"a\xff"), None);
        assert_eq!(trailing_partial(b"a\xc0"), None);
        assert_eq!(trailing_partial(b"\xc0\x80"), None);
        // All continuations and no lead is not a partial.
        assert_eq!(trailing_partial(b"\x80\x80"), None);
        assert_eq!(trailing_partial(b"\x80\x80\x80\x80"), None);
        // A truncated 3-byte sequence carries its code point forward.
        assert_eq!(trailing_partial(b"\xe4\xb8"), Some((0, PartialUtf8 { cp: 0x138, need: 1 })));
        // A truncated 4-byte sequence (the first three bytes of U+1F600).
        assert_eq!(
            trailing_partial(b"\xf0\x9f\x98"),
            Some((0, PartialUtf8 { cp: 0x7d8, need: 1 }))
        );
        // A complete sequence is not a partial.
        assert_eq!(trailing_partial(b"\xe4\xb8\x80"), None);
        // Out-of-range second bytes are invalid, not partial.
        assert_eq!(trailing_partial(b"\xf4\x90\x80"), None);
        assert_eq!(trailing_partial(b"\xe0\x80"), None);
    }

    /// `decode_utf8` batches consecutive 2-byte code points through
    /// `decode_2byte_run` on the default `simd` path, and routes a C1 control
    /// through `execute` rather than `print_codepoints`.
    #[cfg(all(feature = "simd", not(feature = "simd_transcode")))]
    #[test]
    fn decode_utf8_batches_two_byte_runs() {
        struct Sink {
            cps: alloc::vec::Vec<u32>,
            execs: alloc::vec::Vec<u8>,
        }
        impl Perform for Sink {
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, b: u8) {
                self.execs.push(b);
            }
        }

        // Cyrillic with a C1 control (U+0085) in the middle.
        let text =
            "\u{041f}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442}\u{0085}\u{041f}\u{0440}\u{0438}";
        let bytes = text.as_bytes();
        let expected: alloc::vec::Vec<u32> =
            text.chars().filter(|&c| c != '\u{0085}').map(|c| c as u32).collect();

        let mut sink = Sink { cps: alloc::vec::Vec::new(), execs: alloc::vec::Vec::new() };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, bytes, bytes.len(), 0, &mut [0_u32; 256]);
        assert_eq!(consumed, bytes.len());
        assert_eq!(sink.cps, expected, "2-byte code points batched, C1 filtered");
        assert_eq!(sink.execs, alloc::vec![0x85], "C1 dispatched via execute");
    }

    /// A pure run of 2-byte code points decodes in full via the SIMD batch.
    #[cfg(all(feature = "simd", not(feature = "simd_transcode")))]
    #[test]
    fn decode_utf8_batches_pure_two_byte_run() {
        struct Sink {
            cps: alloc::vec::Vec<u32>,
        }
        impl Perform for Sink {
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }

        // "ПриветПриветПривет": 18 Cyrillic code points, 36 bytes.
        let text = "ПриветПриветПривет";
        let expected: alloc::vec::Vec<u32> = text.chars().map(|c| c as u32).collect();
        let mut sink = Sink { cps: alloc::vec::Vec::new() };
        let consumed = decode_utf8(
            Scanner::new(),
            &mut sink,
            text.as_bytes(),
            text.len(),
            0,
            &mut [0_u32; 256],
        );
        assert_eq!(consumed, text.len());
        assert_eq!(sink.cps, expected);
    }
}

#[cfg(test)]
#[cfg(feature = "simd_transcode")]
mod decode_utf8_tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn decode_utf8_batches_short_mixed_window() {
        struct Sink {
            cps: Vec<u32>,
            calls: usize,
            bytes: Vec<u8>,
            execs: Vec<u8>,
        }
        impl Perform for Sink {
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
                self.calls += 1;
            }
            fn print_bytes(&mut self, s: &[u8]) {
                self.bytes.extend_from_slice(s);
            }
            fn execute(&mut self, b: u8) {
                self.execs.push(b);
            }
        }

        // A short mixed window decodes into one print_codepoints run
        // (ASCII + CJK + emoji together), not per-boundary callbacks.
        let input = "詠泳咏永水 🚀 ".as_bytes();
        let mut sink = Sink { cps: vec![], calls: 0, bytes: vec![], execs: vec![] };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, input, input.len(), 0, &mut [0_u32; 256]);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.calls, 1, "one batched print_codepoints");
        let expected: Vec<u32> = "詠泳咏永水 🚀 ".chars().map(|c| c as u32).collect();
        assert_eq!(sink.cps, expected);
        assert!(sink.execs.is_empty());
        assert!(sink.bytes.is_empty());

        // An ESC inside the probe window bounds the decode, leaving the ESC for the
        // state machine.
        let mut input = "詠泳咏永水 🚀 ".as_bytes().to_vec();
        input.extend_from_slice(b"\x1b[31m");
        let mut sink = Sink { cps: vec![], calls: 0, bytes: vec![], execs: vec![] };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, &input, input.len(), 0, &mut [0_u32; 128]);
        assert_eq!(consumed, "詠泳咏永水 🚀 ".len());
        assert_eq!(sink.cps, expected);
    }

    #[test]
    fn decode_utf8_split_box_run_never_emits_fffd() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        // The Pi separator is a long ─ run split across two chunks at an
        // arbitrary byte. Feed every split of a mixed run (ESC + ─ + •).
        let mut full = Vec::new();
        full.extend_from_slice(b"\x1b[0m");
        for _ in 0..80 {
            full.extend_from_slice("\u{2500}".as_bytes());
        }
        full.extend_from_slice("\u{2022}".as_bytes());
        let expected_len = 80 + 1;
        for split in 0..=full.len() {
            let mut sink = Sink { cps: Vec::new() };
            let mut parser = crate::Parser::new();
            parser.advance(&mut sink, &full[..split]);
            parser.advance(&mut sink, &full[split..]);
            assert_eq!(sink.cps.len(), expected_len, "split {split}: got {} cps", sink.cps.len());
        }
    }

    #[test]
    fn decode_utf8_box_drawing_verticals() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        // A long mixed run of the Pi UI's vertical borders (U+2502, U+2503,
        // and the rest of the box-drawing block).
        let unit = "\u{2502}\u{2503}\u{2500}\u{2580}\u{2588} ";
        let mut input = Vec::new();
        for _ in 0..20 {
            input.extend_from_slice(unit.as_bytes());
        }
        let expected: Vec<u32> =
            input.chunks_exact(unit.len()).flat_map(|_| unit.chars().map(|c| c as u32)).collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, &input, input.len(), 0, &mut [0_u32; 76]);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps, expected);
    }

    #[test]
    fn decode_utf8_emoji_at_every_offset() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        // A 4-byte emoji at every offset in a long ASCII run exercises the
        // case1234 table path across every 12-byte chunk boundary.
        for off in 0..80 {
            let mut input = Vec::new();
            input.extend(std::iter::repeat_n(b'a', off));
            input.extend_from_slice("\u{1F680}".as_bytes());
            input.extend(std::iter::repeat_n(b'b', 80 - off));
            let expected: Vec<u32> = input.iter().map(|_| 0_u32).collect();
            let _ = expected;
            let mut sink = Sink { cps: Vec::new() };
            let consumed =
                decode_utf8(Scanner::new(), &mut sink, &input, input.len(), 0, &mut [0_u32; 1024]);
            assert_eq!(consumed, input.len(), "consumed at offset {off}");
            let rocket = sink.cps.iter().position(|&c| c == 0x1f680);
            assert_eq!(rocket, Some(off), "rocket position at offset {off}");
        }
    }

    #[test]
    fn decode_utf8_long_mixed_cjk_emoji() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        // Long enough to force the SIMD 64-byte block transcode (>= 76 bytes),
        // with a 4-byte emoji that exercises the case1234 table path.
        let unit = "\u{65e5}\u{672c}\u{8a9e} \u{1F680} ";
        let mut input = Vec::new();
        for _ in 0..8 {
            input.extend_from_slice(unit.as_bytes());
        }
        let expected: Vec<u32> =
            input.chunks_exact(unit.len()).flat_map(|_| unit.chars().map(|c| c as u32)).collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, &input, input.len(), 0, &mut [0_u32; 512]);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps, expected, "long mixed CJK + emoji decodes to the right codepoints");
    }

    #[test]
    fn decode_utf8_mixed_cjk_emoji() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        let input = "\u{65e5}\u{672c}\u{8a9e} \u{1F680} ".as_bytes();
        let expected: Vec<u32> =
            "\u{65e5}\u{672c}\u{8a9e} \u{1F680} ".chars().map(|c| c as u32).collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, input, input.len(), 0, &mut [0_u32; 128]);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps, expected, "mixed CJK + emoji decodes to the right codepoints");
    }

    #[test]
    fn decode_utf8_long_box_drawing_run() {
        struct Sink {
            cps: Vec<u32>,
        }
        impl Perform for Sink {
            fn print(&mut self, c: char) {
                self.cps.push(u32::from(c));
            }
            fn print_codepoints(&mut self, cps: &[u32]) {
                self.cps.extend_from_slice(cps);
            }
            fn print_bytes(&mut self, _s: &[u8]) {}
            fn execute(&mut self, _b: u8) {}
        }
        // A long run of U+2500 (─, 3 bytes each); the Pi separator line.
        let mut input = Vec::new();
        for _ in 0..200 {
            input.extend_from_slice("\u{2500}".as_bytes());
        }
        let mut sink = Sink { cps: Vec::new() };
        let consumed =
            decode_utf8(Scanner::new(), &mut sink, &input, input.len(), 0, &mut [0_u32; 76]);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps.len(), 200, "all 200 box-drawing chars decoded");
        assert!(sink.cps.iter().all(|&c| c == 0x2500), "no U+FFFD");
    }
}
