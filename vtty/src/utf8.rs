// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Incremental UTF-8 decoding for the byte parser.

use vtty_core::Perform;

use crate::limits::MAX_UTF8_CONTINUATIONS;

use vtty_simd::Scanner;

#[cfg(feature = "simd")]
use vtty_simd::fearless_simd::Simd;

#[cfg(all(feature = "simd", not(feature = "simd_transcode")))]
use vtty_simd::decode_utf8_n;

/// A partially-decoded UTF-8 code point carried across `advance` calls.
///
/// Multi-byte code points are decoded incrementally.
///
/// A lead byte (plus any already-arrived continuation bytes) at the end of
/// one chunk is held here until the remaining continuation bytes arrive in a
/// later chunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PartialUtf8 {
    /// The code point bits accumulated so far.
    cp: u32,
    /// Continuation bytes still needed to complete it (`0` = none pending).
    need: u8,
}

impl PartialUtf8 {
    /// An empty (idle) partial.
    pub(crate) const fn new() -> Self {
        Self { cp: 0, need: 0 }
    }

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
    /// `U+FFFD` and reprocess the byte.
    #[inline(always)]
    pub(crate) const fn feed(&mut self, b: u8) -> bool {
        if matches!(b, 0x80..0xc0) {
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

    /// Clear the pending partial, discarding any accumulated bits.
    pub(crate) const fn clear(&mut self) {
        self.need = 0;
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

/// Whether `second` fits `lead`; the four constrained leads (`0xE0`, `0xED`,
/// `0xF0`, `0xF4`) reject the non-shortest and surrogate ranges.
#[inline]
const fn utf8_second_byte_valid(lead: u8, second: u8) -> bool {
    match lead {
        0xe0 => second >= 0xa0 && second <= 0xbf,
        0xed => second >= 0x80 && second <= 0x9f,
        0xf0 => second >= 0x90 && second <= 0xbf,
        0xf4 => second >= 0x80 && second <= 0x8f,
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

/// If `s` ends with a partial UTF-8 sequence, return its length and the
/// partial to carry into the next call.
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
        return Some((
            len - 1,
            PartialUtf8 {
                cp,
                need: (expected - 1) as u8,
            },
        ));
    }
    // Not a valid lead nor a continuation: the main loop decodes it as U+FFFD.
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
    // All continuation bytes and no lead byte → not a partial, but invalid
    // UTF-8; let the main loop decode it as U+FFFD.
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
    // An out-of-range second byte (`0xF4 0xAD`, `0xE0 0x80`, …) is invalid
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
    Some((
        lead_idx,
        PartialUtf8 {
            cp,
            need: (expected - have) as u8,
        },
    ))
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
fn scalar_mixed_loop<S: Simd, P: Perform>(simd: S, p: &mut P, s: &[u8]) -> usize {
    let mut i = 0;
    while let Some(rem) = s.get(i..)
        && let Some(&b) = rem.first()
    {
        match b {
            // ESC: leave it for the state-machine transition.
            0x1b => return i,
            // C0 control and DEL.
            0x00..=0x1f | 0x7f => {
                p.execute(b);
                i += 1;
            }
            // Printable ASCII run (0x20..=0x7e), SIMD-scanned, with the same
            // print+LF fusion as `advance_ground`.
            0x20..=0x7e => {
                let n = vtty_simd::first_non_printable_ascii(simd, rem);
                let Some((line, rest)) = rem.split_at_checked(n) else {
                    break;
                };
                match rest {
                    [b'\r', b'\n', ..] => {
                        p.print_crlf_line(line);
                        i += n + 2;
                    }
                    [b'\n', ..] => {
                        p.print_line(line);
                        i += n + 1;
                    }
                    _ => {
                        p.print_bytes(line);
                        i += n;
                    }
                }
            }
            // Validated multi-byte lead: batch a run of code points into one
            // `print_codepoints` call.
            _ => {
                const BATCH: usize = 64;
                let mut buf = [0_u32; BATCH];
                let mut n = 0;
                while let Some(mb_rem) = s.get(i..)
                    && let Some(&b0) = mb_rem.first()
                    && b0 >= 0x80
                {
                    match b0 {
                        // 3-byte lead, never C1; four in a row take simdutf's `0x924` path.
                        0xe0..=0xef => {
                            if let Some(dst_slice) = buf.get_mut(n..) {
                                let (count, consumed) =
                                    vtty_simd::decode_3byte_run(simd, mb_rem, dst_slice);
                                if count > 0 {
                                    n += count;
                                    i += consumed;
                                    if n == BATCH {
                                        p.print_codepoints(&buf);
                                        n = 0;
                                    }
                                    continue;
                                }
                            }
                            if let Some(chunk) = mb_rem.first_chunk::<3>() {
                                push_cp(p, &mut buf, &mut n, decode_utf8_n(chunk));
                                i += 3;
                            } else {
                                break;
                            }
                        }
                        // 2- or 4-byte lead.
                        0xc2..=0xdf | 0xf0..=0xf4 => {
                            let (cp, len) = match b0 {
                                0xc2..=0xdf if let Some(chunk) = mb_rem.first_chunk::<2>() => {
                                    (decode_utf8_n(chunk), 2)
                                }
                                0xf0..=0xf4 if let Some(chunk) = mb_rem.first_chunk::<4>() => {
                                    (decode_utf8_n(chunk), 4)
                                }
                                _ => break,
                            };
                            if cp <= 0x9f {
                                flush_cps(p, &buf, &mut n);
                                p.execute(cp as u8);
                            } else {
                                push_cp(p, &mut buf, &mut n, cp);
                            }
                            i += len;
                        }
                        _ => break,
                    }
                }
                flush_cps(p, &buf, &mut n);
            }
        }
    }
    i
}

/// Decode validated UTF-8 in blocks, dispatching a control-free run with one call.
#[cfg(feature = "simd_transcode")]
#[inline(always)]
fn transcode_dispatch<const BATCH: usize, S: Simd, P: Perform>(
    simd: S,
    p: &mut P,
    s: &[u8],
) -> usize {
    // A 64-byte block emits at most 54 code points; below that, `transcode_utf8`
    // stays on the scalar tail.
    let mut buf = [0_u32; BATCH];
    let mut i = 0;
    while let Some(remainder) = s.get(i..)
        && !remainder.is_empty()
    {
        let (count, consumed) = vtty_simd::transcode_utf8(simd, remainder, &mut buf);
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

/// The SIMD decode window, `Some(bytes_consumed)` on success or `None` to
/// fall through to the scalar path (invalid UTF-8).
#[cfg(feature = "simd")]
fn decode_utf8_simd<const BATCH: usize, S: Simd, P: Perform>(
    simd: S,
    p: &mut P,
    bytes: &[u8],
    valid: usize,
    pos: usize,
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
        while end > pos && (bytes[end] & 0xC0) == 0x80 {
            end -= 1;
        }
        if end == pos {
            end = start;
        }
    }
    let s = simdutf8::basic::from_utf8(bytes.get(pos..end)?).ok()?;
    Some(
        cfg_select! {
            feature = "simd_transcode" => transcode_dispatch::<BATCH, S, P>(simd, p, s.as_bytes()),
            _ => scalar_mixed_loop(simd, p, s.as_bytes()),
        }
        .max(1),
    )
}

/// Decode multi-byte UTF-8 starting at `bytes[pos]` (a lead byte `>= 0xA0`),
/// returning bytes consumed (at least 1).
///
/// With `simd`, a window is validated by `simdutf8` and dispatched in bulk;
/// scalar decodes one code point at a time. The window ends at the next `ESC`,
/// which is never a continuation byte, so the escape state always sees it.
///
/// Both paths follow W3C "Substitution of Maximal Subparts".
///
/// A truncated or ill-formed sequence yields one U+FFFD, and a standalone C1
/// byte (`0x80..=0x9f`) dispatches through [`Perform::execute`].
#[inline(always)]
pub(crate) fn decode_utf8<const BATCH: usize, P: Perform>(
    scanner: Scanner,
    p: &mut P,
    bytes: &[u8],
    valid: usize,
    pos: usize,
) -> usize {
    #[cfg(feature = "simd")]
    {
        if let Some(n) = vtty_simd::dispatch!(scanner.level, simd => decode_utf8_simd::<BATCH, _, P>(simd, p, bytes, valid, pos))
        {
            return n;
        }
    }
    // Scalar: batch consecutive non-ASCII code points into one
    // `print_codepoints`; stop below `0xa0` for the caller's dispatch.
    let Some(window) = bytes.get(pos..valid) else {
        return 1;
    };
    const SCALAR_BATCH: usize = 32;
    let mut buf = [0_u32; SCALAR_BATCH];
    let mut n = 0;
    let mut consumed = 0;
    // Valid chars, then one `U+FFFD` per invalid maximal subpart, as
    // `(code point, byte length)` pairs.
    let cps = window.utf8_chunks().flat_map(|chunk| {
        chunk
            .valid()
            .chars()
            .map(|c| (u32::from(c), c.len_utf8()))
            .chain(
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
        // 0xE0: only 0xA0..=0xBF (no overlong).
        assert!(!utf8_second_byte_valid(0xe0, 0x9f));
        assert!(utf8_second_byte_valid(0xe0, 0xa0));
        assert!(utf8_second_byte_valid(0xe0, 0xbf));
        assert!(!utf8_second_byte_valid(0xe0, 0xc0));
        // 0xED: only 0x80..=0x9F (no surrogates).
        assert!(!utf8_second_byte_valid(0xed, 0x7f));
        assert!(utf8_second_byte_valid(0xed, 0x80));
        assert!(utf8_second_byte_valid(0xed, 0x9f));
        assert!(!utf8_second_byte_valid(0xed, 0xa0));
        // 0xF0: only 0x90..=0xBF (no overlong).
        assert!(!utf8_second_byte_valid(0xf0, 0x8f));
        assert!(utf8_second_byte_valid(0xf0, 0x90));
        assert!(utf8_second_byte_valid(0xf0, 0xbf));
        // 0xF4: only 0x80..=0x8F (no > U+10FFFF).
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
        assert_eq!(
            trailing_partial(b"ab\xe4"),
            Some((2, PartialUtf8 { cp: 0x04, need: 2 }))
        );
        // Invalid and overlong bytes are not partials.
        assert_eq!(trailing_partial(b"a\xff"), None);
        assert_eq!(trailing_partial(b"a\xc0"), None);
        assert_eq!(trailing_partial(b"\xc0\x80"), None);
        // All continuations and no lead is not a partial.
        assert_eq!(trailing_partial(b"\x80\x80"), None);
        assert_eq!(trailing_partial(b"\x80\x80\x80\x80"), None);
        // A truncated 3-byte sequence carries its code point forward.
        assert_eq!(
            trailing_partial(b"\xe4\xb8"),
            Some((0, PartialUtf8 { cp: 0x138, need: 1 }))
        );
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
        let input = "日本語 🚀 ".as_bytes();
        let mut sink = Sink {
            cps: vec![],
            calls: 0,
            bytes: vec![],
            execs: vec![],
        };
        let consumed = decode_utf8::<256, _>(Scanner::new(), &mut sink, input, input.len(), 0);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.calls, 1, "one batched print_codepoints");
        let expected: Vec<u32> = "日本語 🚀 ".chars().map(|c| c as u32).collect();
        assert_eq!(sink.cps, expected);
        assert!(sink.execs.is_empty());
        assert!(sink.bytes.is_empty());

        // An ESC inside the probe window bounds the decode, leaving the ESC for the
        // state machine.
        let mut input = "日本語 🚀 ".as_bytes().to_vec();
        input.extend_from_slice(b"\x1b[31m");
        let mut sink = Sink {
            cps: vec![],
            calls: 0,
            bytes: vec![],
            execs: vec![],
        };
        let consumed = decode_utf8::<128, _>(Scanner::new(), &mut sink, &input, input.len(), 0);
        assert_eq!(consumed, "日本語 🚀 ".len());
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
            assert_eq!(
                sink.cps.len(),
                expected_len,
                "split {split}: got {} cps",
                sink.cps.len()
            );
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
        // The Pi UI's vertical borders: U+2502 and U+2503 (and the rest of the
        // box-drawing block) in a long mixed run.
        let unit = "\u{2502}\u{2503}\u{2500}\u{2580}\u{2588} ";
        let mut input = Vec::new();
        for _ in 0..20 {
            input.extend_from_slice(unit.as_bytes());
        }
        let expected: Vec<u32> = input
            .chunks_exact(unit.len())
            .flat_map(|_| unit.chars().map(|c| c as u32))
            .collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed = decode_utf8::<76, _>(Scanner::new(), &mut sink, &input, input.len(), 0);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps, expected,);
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
                decode_utf8::<1024, _>(Scanner::new(), &mut sink, &input, input.len(), 0);
            assert_eq!(consumed, input.len(), "consumed at offset {off}");
            let rocket = sink.cps.iter().position(|&c| c == 0x1F680);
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
        let expected: Vec<u32> = input
            .chunks_exact(unit.len())
            .flat_map(|_| unit.chars().map(|c| c as u32))
            .collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed = decode_utf8::<512, _>(Scanner::new(), &mut sink, &input, input.len(), 0);
        assert_eq!(consumed, input.len());
        assert_eq!(
            sink.cps, expected,
            "long mixed CJK + emoji decodes to the right codepoints"
        );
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
        let expected: Vec<u32> = "\u{65e5}\u{672c}\u{8a9e} \u{1F680} "
            .chars()
            .map(|c| c as u32)
            .collect();
        let mut sink = Sink { cps: Vec::new() };
        let consumed = decode_utf8::<128, _>(Scanner::new(), &mut sink, input, input.len(), 0);
        assert_eq!(consumed, input.len());
        assert_eq!(
            sink.cps, expected,
            "mixed CJK + emoji decodes to the right codepoints"
        );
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
        // A long run of U+2500 (─, 3 bytes each) — the Pi separator line.
        let mut input = Vec::new();
        for _ in 0..200 {
            input.extend_from_slice("\u{2500}".as_bytes());
        }
        let mut sink = Sink { cps: Vec::new() };
        let consumed = decode_utf8::<76, _>(Scanner::new(), &mut sink, &input, input.len(), 0);
        assert_eq!(consumed, input.len());
        assert_eq!(sink.cps.len(), 200, "all 200 box-drawing chars decoded");
        assert!(sink.cps.iter().all(|&c| c == 0x2500), "no U+FFFD");
    }
}
