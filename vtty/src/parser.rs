// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte-input VT500 parser.
//!
//! [`Perform`](crate::Perform) and the owned [`Event`](crate::Event) API come
//! from `vtty_core`; `utf8` holds the incremental decoder and `scan` the SWAR
//! byte scanners.

use alloc::vec::Vec;

use smallvec::SmallVec;

use vtty_core::set_param_colon_sep;
use vtty_core::{Event, Perform, Recording};

use crate::limits::{
    MAX_INTERMEDIATES, MAX_OSC_PARAMS, MAX_OSC_PAYLOAD, MAX_PARAM_COUNT, MAX_PARAM_VALUE,
};
use crate::scan::{
    first_dcs_boundary, first_non_printable, first_non_printable_word, first_osc_boundary,
};
use crate::table::transition;
use crate::table::{Action, ParseState};
use crate::utf8::PartialUtf8;
use crate::utf8::{decode_utf8, trailing_partial};

/// CSI/DCS parameter accumulator.
///
/// The current digit run, the collected params and the colon-separator bits.
#[derive(Debug, PartialEq, Eq)]
struct Params {
    /// Current parameter being accumulated.
    ///
    /// DEC's 16-bit range plus the `-1` empty-param sentinel.
    param: i32,
    /// True while the current parameter has no digits. A colon-empty param is `-1`,
    /// keeping SGR colon forms distinct from a literal `0`.
    empty: bool,
    /// Collected parameters, capped at [`MAX_PARAM_COUNT`]. A fixed array plus
    /// a separate length makes clearing O(1).
    values: [i32; MAX_PARAM_COUNT],
    len: usize,
    /// Colon separators.
    ///
    /// Bit `i` is set when parameter `i` was followed by `:` (rather than
    /// `;`). Only the first 16 params are tracked.
    sep: u16,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            param: 0,
            empty: true,
            values: [0; MAX_PARAM_COUNT],
            len: 0,
            sep: 0,
        }
    }
}

/// Collected CSI/DCS intermediates (private markers + `0x20..0x2f`). The DEC
/// spec caps these at two; extras are dropped.
#[derive(Debug, Default, PartialEq, Eq)]
struct Intermediates {
    bytes: [u8; MAX_INTERMEDIATES],
    len: usize,
}

/// OSC payload accumulator.
#[derive(Debug, Default, PartialEq, Eq)]
struct Osc {
    /// Accumulated payload bytes. Inline up to 56: nvim's longest OSC is 54
    /// bytes (clipboard base64), so common OSC payloads stay inline.
    payload: SmallVec<u8, 56>,
    /// Whether the payload overflowed the OSC cap; the whole OSC is
    /// then discarded.
    overflow: bool,
    /// Offset of each OSC parameter's start in `payload`; the extra slot holds the last
    /// end, so params past the cap are dropped.
    starts: [u32; MAX_OSC_PARAMS + 1],
    num_starts: usize,
    /// Where the current payload lives.
    ///
    /// Deferred in the `advance` input slice (no copy into `payload` yet) or
    /// accumulated.
    buffer: OscBuffer,
}

/// A byte-input VT500 parser.
///
/// UTF-8 decoding plus inline dispatch to a [`Perform`] sink.
///
/// All parsing state is inline, so construction never allocates; only an OSC
/// payload past 56 bytes grows the heap. [`Parser::advance`] feeds a sink
/// directly, [`Parser::parse_events`] collects `Vec<Event>` instead.
///
/// # Examples
///
/// ```
/// use vtty::{Parser, Perform};
///
/// struct Screen;
///
/// impl Perform for Screen {
///     fn print_bytes(&mut self, _s: &[u8]) {}
///     fn csi_dispatch(
///         &mut self,
///         _params: &[i32],
///         _sep: u16,
///         _intermediates: &[u8],
///         _final_byte: u8,
///     ) {}
/// }
///
/// let mut parser = Parser::new();
/// parser.advance(&mut Screen, b"\x1b[1;31mhello\x1b[0m");
/// ```
///
/// # Streaming
///
/// Chunks may split a code point or a sequence at any boundary; both are
/// reassembled. Call [`Parser::flush`] after the last chunk so a trailing
/// partial code point becomes `U+FFFD`.
///
/// # Panics
///
/// Never on untrusted input.
///
/// Truncated sequences, invalid UTF-8 and overlong payloads are handled by
/// maximal-subpart substitution and hard caps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Parser<const OSC_CAP: usize = MAX_OSC_PAYLOAD> {
    state: ParseState,
    params: Params,
    intermediates: Intermediates,
    osc: Osc,
    /// A UTF-8 code point split across `advance` calls (lead + already-arrived
    /// continuation bytes held until the rest arrive).
    partial: PartialUtf8,
    /// Continuation bytes owed to a sequence inside an OSC payload.
    ///
    /// `0x9c` is `ST`, but it is also the second byte of U+2700..=U+27BF.
    osc_utf8: u8,
    /// Runtime SIMD toggle for the printable-run scan and UTF-8 validation,
    /// present only with the `std` feature or `libm` feature.
    #[cfg(any(feature = "std", feature = "libm"))]
    simd: bool,
    /// Routes the escape states through the table instead of the inline
    /// handlers, so a test can differential the two. Test-only.
    #[cfg(test)]
    cold: bool,
}

/// Where the current OSC payload lives.
///
/// Still entirely within the current `advance` input slice (deferred, no
/// copy) or accumulated into `payload`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OscBuffer {
    Deferred {
        base: usize,
    },
    #[default]
    Accumulated,
}

impl OscBuffer {
    /// Whether the payload is deferred (still in the input slice).
    #[inline]
    const fn is_deferred(&self) -> bool {
        matches!(self, Self::Deferred { .. })
    }
}

impl Parser {
    /// Creates an empty parser in the ground state with the default OSC
    /// payload cap.
    ///
    /// Equivalent to [`DEFAULT`](Self::DEFAULT), and never allocates. Use
    /// `Parser::with_simd` for the SIMD fast paths.
    ///
    /// # Examples
    ///
    /// ```
    /// use vtty::Parser;
    ///
    /// let mut parser = Parser::new();
    /// parser.advance(&mut vtty::Recording::default(), b"hello");
    /// ```
    #[inline]
    pub const fn new() -> Self {
        Self::DEFAULT
    }

    /// Creates an empty parser with the SIMD fast paths enabled.
    ///
    /// The same as [`Parser::new`], except the printable-run scan and UTF-8
    /// validation use SIMD. Requires the `std` feature or `libm` feature.
    ///
    /// # Examples
    ///
    /// ```
    /// use vtty::Parser;
    ///
    /// let mut parser = Parser::with_simd();
    /// parser.advance(&mut vtty::Recording::default(), b"\x1b[0m");
    /// ```
    #[cfg(any(feature = "std", feature = "libm"))]
    #[cfg_attr(docsrs, doc(cfg(any(feature = "std", feature = "libm"))))]
    #[inline]
    pub const fn with_simd() -> Self {
        let mut p = Self::DEFAULT;
        p.simd = true;
        p
    }
}

impl<const OSC_CAP: usize> Parser<OSC_CAP> {
    /// An empty parser in the ground state, usable in a `const` context.
    pub const DEFAULT: Self = Self {
        state: ParseState::Ground,
        params: Params {
            param: 0,
            empty: true,
            values: [0; MAX_PARAM_COUNT],
            len: 0,
            sep: 0,
        },
        intermediates: Intermediates {
            bytes: [0; MAX_INTERMEDIATES],
            len: 0,
        },
        osc: Osc {
            payload: SmallVec::new(),
            overflow: false,
            starts: [0; MAX_OSC_PARAMS + 1],
            num_starts: 0,
            buffer: OscBuffer::Accumulated,
        },
        partial: PartialUtf8::new(),
        osc_utf8: 0,
        #[cfg(any(feature = "std", feature = "libm"))]
        simd: false,
        #[cfg(test)]
        cold: false,
    };

    /// Whether the SIMD fast paths are enabled for this parser. Always `false`
    /// when neither `std` nor `libm` is enabled.
    #[inline]
    const fn simd_enabled(&self) -> bool {
        cfg_select! {
            any(feature = "std", feature = "libm") => self.simd,
            _ => false,
        }
    }

    /// Whether the inline hot-path handlers are disabled (test-only cold
    /// mode). Always `false` outside `cfg(test)`.
    #[inline]
    const fn force_cold(&self) -> bool {
        cfg_select! {
            test => self.cold,
            _ => false,
        }
    }

    /// Parses `bytes`, collecting every dispatch into a `Vec<Event>`.
    ///
    /// The trait-free form.
    ///
    /// It wraps a [`Recording`] sink and returns the events. One [`Event`] is
    /// allocated per dispatch, so prefer [`Parser::advance`] on the hot path.
    ///
    /// # Examples
    ///
    /// ```
    /// use vtty::{Event, Parser};
    ///
    /// let mut parser = Parser::new();
    /// let events = parser.parse_events(b"\x1b[31mhi\x1b[0m");
    ///
    /// assert_eq!(events.len(), 3);
    /// assert_eq!(events[1], Event::PrintBytes(b"hi".to_vec()));
    /// ```
    #[must_use]
    pub fn parse_events(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut c = Recording::default();
        self.advance(&mut c, bytes);
        c.events
    }

    /// Feeds one chunk of `bytes` to the parser, dispatching to `p`.
    ///
    /// Nothing is materialized as [`Event`]; [`Parser::parse_events`] is the
    /// owned alternative. Chunks may split a code point or a sequence at any
    /// boundary; call [`Parser::flush`] after the last chunk so a trailing
    /// partial code point becomes `U+FFFD`.
    ///
    /// # Examples
    ///
    /// A CSI sequence split across two calls is still one dispatch:
    ///
    /// ```
    /// use vtty::{Event, Parser, Recording};
    ///
    /// let mut parser = Parser::new();
    /// let mut events = Recording::default();
    /// parser.advance(&mut events, b"\x1b[3"); // CSI split here…
    /// parser.advance(&mut events, b"1mhi");   // …and completed here
    ///
    /// assert_eq!(events.events.len(), 2); // one CSI dispatch, one print run
    /// assert_eq!(events.events[1], Event::PrintBytes(b"hi".to_vec()));
    /// ```
    #[inline]
    pub fn advance<P: Perform>(&mut self, p: &mut P, bytes: &[u8]) {
        // An empty chunk neither completes a partial nor dispatches.
        if bytes.is_empty() {
            return;
        }
        let mut i = 0;

        // Payload bytes stay raw, split UTF-8 included; the partial carry-over
        // is ground-only.
        let ground = self.state == ParseState::Ground;

        // Complete a carried-over partial code point.
        if ground && self.partial.pending() {
            // A continuation advances the sequence; any other byte drops it and
            // prints `U+FFFD`.
            while i < bytes.len() {
                if !self.partial.feed(bytes[i]) {
                    p.print(char::REPLACEMENT_CHARACTER);
                    break;
                }
                i += 1;
                if self.partial.pending() {
                    continue;
                }
                // Check the numeric value first: control ranges need no `char`, so only
                // the print branch converts.
                let cp = self.partial.codepoint();
                if matches!(cp, 0x00..=0x1f | 0x7f | 0x80..=0x9f) {
                    p.execute(cp as u8);
                } else {
                    p.print(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                break;
            }
        }

        // Only string payloads skip the scan: a chunk may start mid-CSI and
        // reach ground before its tail.
        let payload = matches!(
            self.state,
            ParseState::OscString | ParseState::DcsPassthrough | ParseState::SosPmApcString
        );

        // One detection per chunk; the ground loop takes the prefix length.
        let valid_end = match (!payload).then(|| trailing_partial(bytes)).flatten() {
            Some((v, partial)) => {
                self.partial = partial;
                v
            }
            None => bytes.len(),
        };

        let force_cold = self.force_cold();

        while i < bytes.len() {
            match (self.state, force_cold) {
                (ParseState::Ground, _) => {
                    i = self.advance_ground(p, bytes, i, valid_end);
                }
                (ParseState::OscString, false) => {
                    i = self.advance_osc_run(p, bytes, i);
                }
                (ParseState::DcsPassthrough, false) => {
                    i = self.advance_dcs_run(p, bytes, i);
                }
                (ParseState::Escape, false) => {
                    i = self.advance_escape_byte(p, bytes, i);
                }
                (ParseState::DcsEntry, false) => {
                    i = self.advance_dcs_entry_byte(p, bytes, i);
                }
                (ParseState::CsiParam | ParseState::DcsParam, false) => {
                    i = self.advance_param_run(p, bytes, i);
                }
                _ => i = self.advance_non_ground(p, bytes, i),
            }
        }

        // Un-terminated OSC payload flushes into `payload`, so the next
        // `advance` continues it.
        if self.state == ParseState::OscString && self.osc.buffer.is_deferred() {
            self.osc_flush(bytes, bytes.len());
        }
    }

    /// Returns to the ground state, dropping any partial code point and OSC
    /// payload without allocating.
    ///
    /// Reuse a parser for a new stream without leaking a half-assembled
    /// sequence into it. The SIMD toggle set by `Parser::with_simd` survives.
    ///
    /// # Examples
    ///
    /// ```
    /// use vtty::{Event, Parser, Recording};
    ///
    /// let mut parser = Parser::new();
    /// let mut events = Recording::default();
    /// parser.advance(&mut events, b"\x1b[31"); // incomplete CSI
    /// parser.reset();
    /// parser.advance(&mut events, b"x");
    ///
    /// assert_eq!(events.events, vec![Event::PrintBytes(b"x".to_vec())]);
    /// ```
    #[inline]
    pub fn reset(&mut self) {
        // The SIMD toggle is configuration, not parsing state.
        #[cfg(any(feature = "std", feature = "libm"))]
        let simd = self.simd;
        *self = Self::DEFAULT;
        #[cfg(any(feature = "std", feature = "libm"))]
        {
            self.simd = simd;
        }
    }

    /// Emits a pending partial code point as `U+FFFD` (W3C substitution).
    ///
    /// Call once after the final [`Parser::advance`].
    ///
    /// # Examples
    ///
    /// A complete multi-byte code point followed by an incomplete one:
    ///
    /// ```
    /// use vtty::{Event, Parser, Recording};
    ///
    /// let mut parser = Parser::new();
    /// let mut events = Recording::default();
    /// parser.advance(&mut events, &[0xE2, 0x82, 0xAC]); // U+20AC, complete
    /// parser.advance(&mut events, &[0xF0, 0x9F]);       // U+1F600, incomplete
    /// parser.flush(&mut events);
    ///
    /// assert_eq!(
    ///     events.events,
    ///     vec![Event::Print('\u{20AC}'), Event::Print('\u{FFFD}')],
    /// );
    /// ```
    #[inline]
    pub fn flush<P: Perform>(&mut self, p: &mut P) {
        if !self.partial.pending() {
            return;
        }
        self.partial.clear();
        p.print(char::REPLACEMENT_CHARACTER);
    }

    /// Ground state.
    ///
    /// Scan the printable run, then dispatch it in bulk.
    #[inline(always)]
    fn advance_ground<P: Perform>(
        &mut self,
        p: &mut P,
        bytes: &[u8],
        i: usize,
        valid_end: usize,
    ) -> usize {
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
            // SIMD: take the leading printable-ASCII run.
            let n = first_non_printable(&run[pos..valid], self.simd_enabled());
            if n > 0 {
                // Control and high-bit bytes are already rejected, so this run needs
                // no UTF-8 check.
                let mut end = pos + n;
                // Fused print+LF: a trailing `\n` or `\r\n` is one
                // `print_line`/`print_crlf_line` call.
                if end < valid && run[end] == b'\n' {
                    p.print_line(&run[pos..end]);
                    pos = end + 1;
                    continue;
                }
                if end + 1 < valid && run[end] == b'\r' && run[end + 1] == b'\n' {
                    // CRLF storm: one SWAR word per line, dispatched without re-entering
                    // the loop.
                    loop {
                        p.print_crlf_line(&run[pos..end]);
                        pos = end + 2;
                        if pos >= valid {
                            break;
                        }
                        let Some(n) = first_non_printable_word(&run[pos..valid]) else {
                            break; // run longer than one word (or no full word)
                        };
                        if n == 0 {
                            break; // non-printable at `pos`: general path
                        }
                        let next_end = pos + n;
                        if next_end + 1 >= valid
                            || run[next_end] != b'\r'
                            || run[next_end + 1] != b'\n'
                        {
                            // Not a CRLF line: dispatch the bytes, then fall back.
                            p.print_bytes(&run[pos..next_end]);
                            pos = next_end;
                            break;
                        }
                        end = next_end;
                    }
                    continue;
                }
                p.print_bytes(&run[pos..end]);
                pos = end;
            }
            if pos >= valid {
                break;
            }
            let mut b = run[pos];
            // Bulk CSI: final byte and params (plus a private marker) in one
            // pass; anything else bails.
            if !self.force_cold() && b == 0x1b && matches!(run.get(pos + 1), Some(&b'[')) {
                // CSI storm: dispatch consecutive `ESC [ …` without a rescan per
                // sequence; the general `match` below takes the rest.
                while pos + 1 < valid && run[pos] == 0x1b && run[pos + 1] == b'[' {
                    let Some(consumed) = self.try_dispatch_csi(p, &run[pos + 2..valid]) else {
                        break;
                    };
                    pos += 2 + consumed;
                }
                if pos + 1 >= valid || run[pos] != 0x1b || run[pos + 1] != b'[' {
                    continue;
                }
            }
            match b {
                0x1b => {
                    // ESC: enter the escape state; the byte is consumed.
                    self.clear_seq_state();
                    self.state = ParseState::Escape;
                    return i + pos + 1;
                }
                0x00..=0x1f | 0x7f => {
                    // C0 cluster (`\r\n`, `\t\t`): one loop; ESC breaks out.
                    loop {
                        p.execute(b);
                        pos += 1;
                        if pos >= valid {
                            break;
                        }
                        b = run[pos];
                        if b == 0x1b || !matches!(b, 0x7f | ..0x20) {
                            break;
                        }
                    }
                }
                0x80..=0x9f => {
                    // Raw 8-bit C1: introducers start a sequence, ST is a
                    // no-op, other controls execute.
                    let (action, next) = Self::c1_transition(b);
                    self.apply(p, action, b);
                    if next != ParseState::Ground {
                        self.state = next;
                        return i + pos + 1;
                    }
                    pos += 1;
                }
                _ => {
                    // Multi-byte sequence start: a byte `>= 0xa0`.
                    pos += decode_utf8(p, run, valid, pos, self.simd_enabled());
                }
            }
        }
        // Consume the run, carried-over partial bytes included.
        i + run.len()
    }

    /// Dispatches `CSI a;b;c… m`, three or more parameters. `k` points at the `;`
    /// after `second`; returns the bytes consumed, or `None` to fall back.
    #[inline(always)]
    fn dispatch_param_list<P: Perform>(
        &mut self,
        p: &mut P,
        seq: &[u8],
        mut k: usize,
        first: i32,
        second: i32,
    ) -> Option<usize> {
        self.params.values[0] = first;
        self.params.values[1] = second;
        let mut n = 2;
        while n < MAX_PARAM_COUNT && seq.get(k) == Some(&b';') {
            let mut next = k + 1;
            if !seq.get(next).is_some_and(u8::is_ascii_digit) {
                break;
            }
            self.params.values[n] = param_at(seq, &mut next);
            n += 1;
            k = next;
        }
        if seq.get(k) != Some(&b'm') {
            return None;
        }
        // Fuse the following run into `print_sgr`, as `dispatch_final` does
        // for 1-2 params.
        if let Some(end) = printable_ascii_run(seq, k + 1) {
            p.print_sgr(&self.params.values[..n], &seq[k + 1..end]);
            self.params.len = 0;
            return Some(end);
        }
        p.csi_dispatch(&self.params.values[..n], 0, &[], b'm');
        // Dispatch is the last step here, so clearing the length restores the
        // ground invariant.
        self.params.len = 0;
        Some(k + 1)
    }

    /// Dispatches a complete CSI from the printable run after `ESC [` and
    /// returns the bytes consumed. `None` hands the shape to the state machine:
    /// an intermediate, a marker, C0/DEL, a high byte, or an end past this run.
    #[inline(always)]
    fn try_dispatch_csi<P: Perform>(&mut self, p: &mut P, seq: &[u8]) -> Option<usize> {
        let &first = seq.first()?;

        if first == b'?'
            && let Some(consumed) = self.dispatch_dec_mode(p, seq)
        {
            return Some(consumed);
        } else if first.is_ascii_digit()
            && let Some(consumed) = self.dispatch_params(p, seq)
        {
            return Some(consumed);
        } else if matches!(first, 0x40..=0x7e) {
            // `CSI <final>`: no params or intermediates, so no accumulator to
            // touch.
            p.csi_dispatch(&[], 0, &[], first);
            return Some(1);
        }

        self.dispatch_csi_loop(p, seq, 0)
    }

    /// `CSI ? <digits> h|l`: the private-mode shape shells and TUIs emit.
    #[inline(always)]
    fn dispatch_dec_mode<P: Perform>(&self, p: &mut P, seq: &[u8]) -> Option<usize> {
        let mut i = 1;
        if !seq.get(i).is_some_and(u8::is_ascii_digit) {
            return None;
        }
        let mode = param_at(seq, &mut i);
        match seq.get(i) {
            Some(&next @ (b'h' | b'l')) => {
                p.csi_dispatch(&[mode], 0, b"?", next);
                Some(i + 1)
            }
            _ => None,
        }
    }

    /// One param, two params, or a longer `;`-list, all ending in one final
    /// byte. On failure the accumulator is primed for [`Self::dispatch_csi_loop`].
    #[inline(always)]
    fn dispatch_params<P: Perform>(&mut self, p: &mut P, seq: &[u8]) -> Option<usize> {
        let mut i = 0;
        let first = param_at(seq, &mut i);

        if let Some(&next) = seq.get(i) {
            if matches!(next, 0x40..=0x7e) {
                return Some(dispatch_final(p, &[first], seq, i));
            }
            if next == b';' {
                let mut j = i + 1;
                let second = param_at(seq, &mut j);
                // A second param needs a digit; `CSI r;H` reports the `-1` the loop
                // would push.
                if j > i + 1 && matches!(seq.get(j), Some(0x40..=0x7e)) {
                    return Some(dispatch_final(p, &[first, second], seq, j));
                }
                if seq.get(j) == Some(&b';')
                    && let Some(consumed) = self.dispatch_param_list(p, seq, j, first, second)
                {
                    return Some(consumed);
                }
            }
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
    fn dispatch_csi_loop<P: Perform>(
        &mut self,
        p: &mut P,
        seq: &[u8],
        mut i: usize,
    ) -> Option<usize> {
        while i < seq.len() {
            if self.param_byte(seq[i]) {
                i += 1;
                continue;
            }
            match seq[i] {
                0x3c..=0x3f => {
                    // A private marker is only valid as a prefix; after params, bail to
                    // the cold path.
                    if self.params.len != 0 || !self.params.empty || self.intermediates.len != 0 {
                        return None;
                    }
                    self.push_intermediate(seq[i]);
                    i += 1;
                }
                0x40..=0x7e => {
                    // Param-less CSI dispatches `[]`; a trailing empty param (ConPTY's
                    // `SGR …;m`) is `-1`.
                    self.dispatch_csi(p, seq[i]);
                    return Some(i + 1);
                }
                _ => return None,
            }
        }
        None
    }

    /// Raw 8-bit C1 → (action, next state).
    ///
    /// An introducer starts its sequence, `ST` (`0x9c`) is a no-op, and any
    /// other control executes and returns to ground.
    ///
    /// [DEC parser state diagram]: https://vt100.net/emu/dec_ansi_parser
    #[inline]
    const fn c1_transition(b: u8) -> (Action, ParseState) {
        match b {
            0x90 => (Action::NONE, ParseState::DcsEntry), // DCS
            0x98 => (Action::NONE, ParseState::SosPmApcString), // SOS
            0x9b => (Action::NONE, ParseState::CsiEntry), // CSI
            0x9c => (Action::NONE, ParseState::Ground),   // ST
            0x9d => (Action::OSC_START, ParseState::OscString), // OSC
            0x9e | 0x9f => (Action::NONE, ParseState::SosPmApcString), // PM/APC
            _ => (Action::EXECUTE, ParseState::Ground),   // other C1
        }
    }

    /// Escape-sequence states, kept cold and out of the hot loop.
    #[inline(never)]
    fn advance_non_ground<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        let b = bytes[i];
        let state = self.state;

        // ESC aborts the sequence and starts over.
        if b == 0x1b {
            self.clear_seq_state();
        }

        // 8-bit C1 (DEC "anywhere"): the string exit fires first, then
        // execute or re-enter.
        if matches!(b, 0x80..=0x9f) {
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

        // Rare bytes only: the common shapes dispatch inline in `advance`. A
        // `Csi*` final byte always dispatches, so skip the table lookup.
        if !self.force_cold()
            && matches!(b, 0x40..=0x7e)
            && matches!(
                state,
                ParseState::CsiEntry | ParseState::CsiParam | ParseState::CsiIntermediate
            )
        {
            // Same trailing-empty sentinel as the bulk/apply CSI paths.
            self.dispatch_csi(p, b);
            self.state = ParseState::Ground;
            return i + 1;
        }

        // Parameter / intermediate accumulation for CSI, DCS and ESC states.
        match state {
            ParseState::CsiEntry
            | ParseState::CsiParam
            | ParseState::CsiIntermediate
            | ParseState::DcsEntry
            | ParseState::DcsParam
            | ParseState::DcsIntermediate => match b {
                0x20..=0x2f => {
                    self.push_intermediate(b);
                }
                b'0'..=b'9' => self.param_digit(b),
                b':' => self.param_colon(),
                b';' => self.param_semicolon(),
                b'<' | b'=' | b'>' | b'?' => {
                    self.push_intermediate(b);
                }
                _ => {}
            },
            ParseState::Escape | ParseState::EscapeIntermediate if matches!(b, 0x20..=0x2f) => {
                self.push_intermediate(b);
            }
            _ => {}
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
    fn advance_escape_byte<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        match bytes[i] {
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
            // `ESC <intermediate> <final>`: charset, DECALN, UTF-8 select; the
            // table costs ~4 ns more.
            0x20..=0x2f if matches!(bytes.get(i + 1), Some(0x30..=0x7e)) => {
                p.esc_dispatch(&bytes[i..i + 1], bytes[i + 1]);
                self.state = ParseState::Ground;
                i + 2
            }
            0x20..=0x2f => {
                self.push_intermediate(bytes[i]);
                self.state = ParseState::EscapeIntermediate;
                i + 1
            }
            // ESC finals (`esc_dispatch`) are disjoint from introducers, so arm
            // order is free.
            0x30..=0x4f | 0x51..=0x57 | 0x59 | 0x5a | 0x5c | 0x60..=0x7e => {
                self.dispatch_esc(p, bytes[i]);
                self.state = ParseState::Ground;
                i + 1
            }
            0x00..=0x17 | 0x19 | 0x1c..=0x1f => {
                p.execute(bytes[i]);
                i + 1
            }
            0x18 | 0x1a => {
                p.execute(bytes[i]);
                self.state = ParseState::Ground;
                i + 1
            }
            _ => self.advance_non_ground(p, bytes, i),
        }
    }

    /// `DcsEntry` dispatch: a final byte hooks inline, anything else takes the
    /// cold table.
    #[inline(always)]
    fn advance_dcs_entry_byte<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        let b = bytes[i];
        if matches!(b, 0x40..=0x7e) {
            // As in `apply(HOOK)`: a param-less DCS hooks with `[]`, not `[0]`.
            self.dispatch_hook(p, b);
            self.state = ParseState::DcsPassthrough;
            return i + 1;
        }
        self.advance_non_ground(p, bytes, i)
    }

    /// OSC bulk run.
    ///
    /// Append everything up to the next C0/C1 boundary in one copy.
    #[inline]
    fn advance_osc_run<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        let run = &bytes[i..];
        let n = first_osc_boundary(run, self.simd_enabled());
        if n > 0 {
            if !self.osc.buffer.is_deferred() {
                self.osc_extend(&run[..n]);
            }
            // Only a run reaching the end of the input can split a sequence: a
            // boundary byte ends the run, and UTF-8 never contains one.
            if i + n == bytes.len() {
                self.osc_utf8 = pending_continuations(&run[..n]);
            }
            return i + n;
        }
        // Boundary byte: common terminators and separators dispatch inline.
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
                // Offsets are `;`-free: subtract the separators seen so both buffer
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
                if matches!(bytes[i], 0x80..=0x9f) && osc_continues(bytes, i, self.osc_utf8) {
                    // Recompute from the tail: the counter is seeded only at a
                    // chunk end, so a sequence that both starts and splits
                    // inside one chunk would leave it at zero for the next one.
                    self.osc_utf8 = osc_owed_after(bytes, i, self.osc_utf8);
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

    /// DCS bulk run.
    ///
    /// Everything up to the next passthrough boundary, in one call.
    #[inline]
    fn advance_dcs_run<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        let run = &bytes[i..];
        let n = first_dcs_boundary(run, self.simd_enabled());
        if n > 0 {
            p.put_slice(&run[..n]);
            return i + n;
        }
        // Boundary byte: dispatch the common DCS terminator (ESC) inline.
        if bytes[i] == 0x1b {
            self.clear_seq_state();
            p.unhook();
            self.state = ParseState::Escape;
            return i + 1;
        }
        self.advance_non_ground(p, bytes, i)
    }

    /// CSI/DCS parameter run.
    ///
    /// Digits, `;` and `:` never dispatch, so one loop consumes them.
    #[inline(always)]
    fn advance_param_run<P: Perform>(&mut self, p: &mut P, bytes: &[u8], i: usize) -> usize {
        let mut j = i;
        while j < bytes.len() && self.param_byte(bytes[j]) {
            j += 1;
        }
        if j > i {
            return j;
        }
        self.advance_non_ground(p, bytes, i)
    }

    /// Records the start of the next OSC param. `;` separators are not buffered,
    /// so adjacent ranges merge; params past the 16th are dropped.
    #[inline]
    const fn osc_param_boundary(&mut self, offset: u32) {
        if self.osc.num_starts > MAX_OSC_PARAMS {
            return;
        }
        self.osc.starts[self.osc.num_starts] = offset;
        self.osc.num_starts += 1;
    }

    /// Append an OSC payload run, capping at [`OSC_CAP`] and flagging
    /// overflow when the run is truncated (or was already overflowed).
    #[inline(always)]
    fn osc_extend(&mut self, run: &[u8]) {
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
    fn osc_end<P: Perform>(&mut self, p: &mut P, bell: bool, bytes: &[u8], end_pos: usize) {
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
    fn osc_reset(&mut self) {
        self.osc_utf8 = 0;
        self.osc.payload.clear();
        self.osc.overflow = false;
        self.osc.num_starts = 0;
        self.osc.buffer = OscBuffer::Accumulated;
    }

    /// Copies a deferred OSC payload into `payload`.
    #[inline]
    fn osc_flush(&mut self, bytes: &[u8], end_pos: usize) {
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

    #[inline(always)]
    fn apply<P: Perform>(&mut self, p: &mut P, action: Action, byte: u8) {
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
        // Execute last: CAN/SUB also end a string, so the string dispatches
        // before the control.
        if action.contains(Action::EXECUTE) {
            p.execute(byte);
        }
    }

    const fn clear_seq_state(&mut self) {
        self.params.len = 0;
        self.params.sep = 0;
        self.params.param = 0;
        self.params.empty = true;
        self.intermediates.len = 0;
    }

    const fn push_intermediate(&mut self, b: u8) {
        if self.intermediates.len >= self.intermediates.bytes.len() {
            return;
        }
        self.intermediates.bytes[self.intermediates.len] = b;
        self.intermediates.len += 1;
    }

    /// Pushes a CSI/DCS parameter, capping at [`MAX_PARAM_COUNT`]. Past the
    /// cap, params are dropped; vte and rio-vt both use 32.
    #[inline]
    const fn push_param(&mut self, value: i32) {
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
    const fn param_digit(&mut self, b: u8) {
        let param = self.params.param * 10 + (b - b'0') as i32;
        self.params.param = if param < MAX_PARAM_VALUE {
            param
        } else {
            MAX_PARAM_VALUE
        };
        self.params.empty = false;
    }

    /// End a parameter on a `:` separator, pushing it (empty becomes `-1`) and
    /// marking the `sep` bit so `4:2` stays distinct from `4;2`.
    #[inline(always)]
    const fn param_colon(&mut self) {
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
    const fn param_semicolon(&mut self) {
        self.push_param(if self.params.empty {
            -2
        } else {
            self.params.param
        });
        self.params.param = 0;
        self.params.empty = true;
    }

    /// Accumulate one CSI/DCS param byte (digit/`:`/`;`). Returns `false` for
    /// any other byte so the caller can handle it.
    #[inline(always)]
    const fn param_byte(&mut self, b: u8) -> bool {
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

    /// Pushes the trailing parameter before a dispatch. A trailing empty becomes
    /// `-1` for CSI (SGR ignores it) but stays raw for DCS.
    #[inline]
    const fn push_trailing_param(&mut self, sentinel: bool) {
        if !self.params.empty || self.params.len != 0 {
            self.push_param(if sentinel && self.params.empty {
                -1
            } else {
                self.params.param
            });
        }
    }

    /// The collected CSI/DCS parameters.
    #[inline]
    fn params(&self) -> &[i32] {
        &self.params.values[..self.params.len]
    }

    /// The collected CSI/DCS/ESC intermediates.
    #[inline]
    fn intermediates(&self) -> &[u8] {
        &self.intermediates.bytes[..self.intermediates.len]
    }

    fn dispatch_csi<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        self.push_trailing_param(true);
        p.csi_dispatch(
            self.params(),
            self.params.sep,
            self.intermediates(),
            final_byte,
        );
        self.clear_seq_state();
    }

    /// Dispatches a DCS hook with the collected params/intermediates.
    #[inline]
    fn dispatch_hook<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        self.push_trailing_param(false);
        p.hook(self.params(), self.intermediates(), final_byte);
        self.clear_seq_state();
    }

    /// Dispatches an `ESC` sequence with the collected intermediates (empty in the
    /// plain Escape state, where no intermediate byte has been seen yet).
    #[inline]
    fn dispatch_esc<P: Perform>(&mut self, p: &mut P, final_byte: u8) {
        p.esc_dispatch(self.intermediates(), final_byte);
        self.clear_seq_state();
    }
}

/// Parses one decimal CSI parameter at `*i`, clamped to [`MAX_PARAM_VALUE`].
/// Absent digits read as `0`.
#[inline(always)]
const fn param_at(seq: &[u8], i: &mut usize) -> i32 {
    let mut v = 0_i32;
    while *i < seq.len() {
        let d = seq[*i];
        if !d.is_ascii_digit() {
            break;
        }
        v = v * 10 + (d - b'0') as i32;
        if v > MAX_PARAM_VALUE {
            v = MAX_PARAM_VALUE;
        }
        *i += 1;
    }
    v
}

/// Returns the lead owning position `i`.
///
/// The continuations already walked (`back`) and the length it needs (`need`,
/// `0` when the byte before the walk is no lead). A lead outside the slice
/// reads as `back as usize == i`.
const fn utf8_lead_back(bytes: &[u8], i: usize) -> (u8, u8) {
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

/// Returns whether the C1 byte at `i` continues a sequence.
///
/// The lead is looked for in this slice; only a lead carried in from an earlier
/// chunk falls back to `owed`.
const fn osc_continues(bytes: &[u8], i: usize, owed: u8) -> bool {
    let (back, need) = utf8_lead_back(bytes, i);
    if back as usize == i {
        // The lead came in an earlier chunk.
        return owed > 0;
    }
    need > 0 && back < need
}

/// Returns the continuations still owed after consuming the payload byte at
/// `i`, given `owed_in` from the previous chunk.
///
/// Differs from [`pending_continuations`] when the lead predates this slice:
/// there the carried count is authoritative, and consuming one byte decrements
/// it.
const fn osc_owed_after(bytes: &[u8], i: usize, owed_in: u8) -> u8 {
    let (back, need) = utf8_lead_back(bytes, i);
    if back as usize == i {
        // The lead predates this slice.
        return owed_in.saturating_sub(1);
    }
    need.saturating_sub(back)
}

/// Returns the continuations still owed by the tail of a run just stored as OSC
/// payload. A lead from an earlier run is already counted.
const fn pending_continuations(run: &[u8]) -> u8 {
    let (back, need) = utf8_lead_back(run, run.len());
    if back as usize == run.len() {
        // The lead is in an earlier run; the counter already covers it.
        return 0;
    }
    need.saturating_sub(back)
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

/// Dispatches a parsed CSI ending at `final_pos` and returns the bytes consumed.
///
/// A following printable run is fused into [`Perform::print_cup`] (CUP/HVP) or
/// [`Perform::print_sgr`] (SGR).
#[inline(always)]
fn dispatch_final<P: Perform>(p: &mut P, params: &[i32], seq: &[u8], final_pos: usize) -> usize {
    let final_byte = seq[final_pos];
    if let Some(end) = fusion_end(seq, final_pos) {
        match final_byte {
            b'H' | b'f' => p.print_cup(params, final_byte, &seq[final_pos + 1..end]),
            _ => p.print_sgr(params, &seq[final_pos + 1..end]),
        }
        return end;
    }
    p.csi_dispatch(params, 0, &[], final_byte);
    final_pos + 1
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;
    use smallvec::SmallVec;

    use super::Parser;
    use crate::Event;
    use crate::Recording;
    use crate::limits::MAX_OSC_PAYLOAD;
    use crate::table::{Action, ParseState};

    /// Canonical wire bytes of an event stream (concatenated `write_bytes`).
    fn events_bytes(events: &[Event]) -> Vec<u8> {
        let mut out = SmallVec::<u8, 64>::new();
        for event in events {
            event.write_bytes(&mut out);
        }
        out.to_vec()
    }

    /// The inline handlers re-implement `transition()` rows; [`Parser::force_cold`]
    /// must produce identical events.
    #[test]
    fn hot_and_cold_paths_agree() {
        let corpus: &[&[u8]] = &[
            b"\x1b[31m",
            b"\x1b[38;2;255;0;128m",
            b"\x1b[38:2::255;0;128m",
            b"\x1b[?25l",
            b"\x1b[?1049h",
            b"\x1b[2;4r",
            b"\x1b[1 2m",
            b"\x1b[1;31;44m",
            b"\x1b[H\x1b[2J",
            b"\x1bP1;2qpayload\x1b\\",
            b"\x1b_Gkitty\x1b\\",
            b"\x1b#8",
            b"\x1b7\x1b8",
            b"\x1b(0",
            b"\x1bD\x1bM\x1bE",
            b"text\x1b[31mred\x1b[0mmore",
            b"\x9b31m",
            b"\x1b]title\x07",
            b"\x1b[1;H",
            b"\x1b[12;H",
            b"\x1b[1;2H",
            b"\x1b[1:2H",
            b"\x1b[3;4;H",
            b"\x1b[;5H",
            b"\x1b[99999999999999m",
            b"\x1b[65536;1H",
            b"\x1b[0;0H",
            b"\x1b[;m",
            b"\x1b[;;m",
            b"\x1b[:m",
            b"\x1b[1:2:3m",
            b"\x1b[?1;2H",
            b"\x1b[1 H",
            b"\x1b[1\x7f",
            b"\x9b5A",
            b"\x1b[2147483648;1H",
            b"\x1b[1;2147483648H",
            b"\x1b[58;5;220m",
            b"\x1b[58:2::1;2;3m",
            b"\x1b[58m",
            b"\x1b[58H",
        ];
        for input in corpus {
            assert_agrees(input);
        }
    }

    /// Assert that the bulk CSI path and the state machine agree on `input`.
    fn assert_agrees(input: &[u8]) {
        let hot = Parser::new().parse_events(input);
        let mut cold_parser = Parser::new();
        cold_parser.cold = true;
        let cold = cold_parser.parse_events(input);
        assert_eq!(
            events_bytes(&hot),
            events_bytes(&cold),
            "hot/cold divergence for {input:?}\nhot:  {hot:?}\ncold: {cold:?}"
        );
    }

    /// Systematic form.
    ///
    /// Every combination of digits, separators, the private marker, an
    /// intermediate and a final byte, over 1..=4-byte runs.
    #[test]
    fn hot_and_cold_paths_agree_systematic() {
        let alphabet = b"018;:Hm ?fJ";
        for len in 1..=4 {
            let mut idx = vec![0_usize; len];
            loop {
                let params: Vec<u8> = idx.iter().map(|&k| alphabet[k]).collect();
                for tail in [&b""[..], &b"Z"[..]] {
                    let mut input = b"\x1b[".to_vec();
                    input.extend_from_slice(&params);
                    input.extend_from_slice(tail);
                    assert_agrees(&input);
                }
                let mut p = 0;
                while p < len && idx[p] + 1 == alphabet.len() {
                    idx[p] = 0;
                    p += 1;
                }
                if p == len {
                    break;
                }
                idx[p] += 1;
            }
        }
    }

    /// Random form across the escape alphabet, plus chunk invariance against one
    /// `parse_events` call.
    #[test]
    fn hot_and_cold_paths_agree_random() {
        let alphabet = b"0123456789;:?>=< HfmrAJKhl\x00\x7f\x9b\x1b[";
        let mut state = 0x243f_6a88_85a3_08d3_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..200_000 {
            let len = (next() % 14) as usize;
            let input: Vec<u8> = (0..len)
                .map(|_| alphabet[(next() as usize) % alphabet.len()])
                .collect();
            assert_agrees(&input);

            let mut sink = Recording::default();
            let mut parser = Parser::new();
            for chunk in input.chunks(3) {
                parser.advance(&mut sink, chunk);
            }
            parser.flush(&mut sink);
            assert_eq!(
                events_bytes(&sink.events),
                events_bytes(&Parser::new().parse_events(&input)),
                "chunked/whole divergence for {input:?}"
            );
        }
    }

    /// Exhaustive form.
    ///
    /// Every state with a hot handler and a cold row, over every byte.
    /// `Ground` is hot-only.
    #[test]
    fn hot_and_cold_paths_agree_exhaustive() {
        let states = [
            ParseState::Escape,
            ParseState::DcsEntry,
            ParseState::OscString,
            ParseState::DcsPassthrough,
            ParseState::CsiParam,
            ParseState::DcsParam,
        ];
        for state in states {
            for byte in 0..=255_u8 {
                let mut hot = Parser::new();
                hot.state = state;
                let hot = events_bytes(&hot.parse_events(&[byte]));

                let mut cold = Parser::new();
                cold.cold = true;
                cold.state = state;
                let cold = events_bytes(&cold.parse_events(&[byte]));

                assert_eq!(
                    hot, cold,
                    "hot/cold divergence for {state:?} + 0x{byte:02x}"
                );
            }
        }
    }

    /// DEC's anywhere rule.
    ///
    /// An introducer re-enters, `ST` is a no-op, and any other C1 control
    /// executes and returns to ground.
    ///
    /// [DEC parser state diagram]: https://vt100.net/emu/dec_ansi_parser
    #[test]
    fn c1_transition_matches_dec_anywhere() {
        for b in 0x80..=0x9f {
            let (action, next) = Parser::<MAX_OSC_PAYLOAD>::c1_transition(b);
            let expected = match b {
                0x90 => (Action::NONE, ParseState::DcsEntry), // DCS
                0x98 => (Action::NONE, ParseState::SosPmApcString), // SOS
                0x9b => (Action::NONE, ParseState::CsiEntry), // CSI
                0x9c => (Action::NONE, ParseState::Ground),   // ST
                0x9d => (Action::OSC_START, ParseState::OscString), // OSC
                0x9e | 0x9f => (Action::NONE, ParseState::SosPmApcString), // PM/APC
                _ => (Action::EXECUTE, ParseState::Ground),
            };
            assert_eq!(
                (action, next),
                expected,
                "byte=0x{b:02x}: c1_transition={action:?},{next:?} expected={expected:?}"
            );
        }
    }

    /// A C1 control interrupting an OSC or DCS string fires the exit action first.
    /// Regression: only `ST` did.
    #[test]
    fn c1_interrupt_fires_string_exit_action() {
        use crate::Event;

        // Non-introducer C1 controls execute and return to ground.
        fn executes(b: u8) -> usize {
            usize::from(matches!(b, 0x80..=0x8f | 0x91..=0x97 | 0x99 | 0x9a))
        }

        // Each C1 interrupting OSC dispatches it exactly once, then executes.
        for b in 0x80..=0x9f {
            let events = Parser::new().parse_events(&[0x1b, b']', b'0', b';', b'x', b]);
            let oscs = events
                .iter()
                .filter(|e| matches!(e, Event::OscDispatch { .. }))
                .count();
            assert_eq!(
                oscs, 1,
                "C1 0x{b:02x} interrupting OSC must dispatch exactly once: {events:?}"
            );
            let execs = events
                .iter()
                .filter(|e| matches!(e, Event::Execute(_)))
                .count();
            assert_eq!(execs, executes(b), "C1 0x{b:02x} execute count: {events:?}");
        }

        // Each C1 interrupting DCS unhooks it exactly once, then executes.
        for b in 0x80..=0x9f {
            let events = Parser::new().parse_events(&[0x1b, b'P', b'q', b'x', b'y', b]);
            let unhooks = events
                .iter()
                .filter(|e| matches!(e, Event::DcsUnhook))
                .count();
            assert_eq!(
                unhooks, 1,
                "C1 0x{b:02x} interrupting DCS must unhook exactly once: {events:?}"
            );
            let execs = events
                .iter()
                .filter(|e| matches!(e, Event::Execute(_)))
                .count();
            assert_eq!(execs, executes(b), "C1 0x{b:02x} execute count: {events:?}");
        }
    }

    #[test]
    fn reset_preserves_simd_config() {
        let mut p = Parser::new();
        assert!(!p.simd_enabled());
        p.reset();
        assert!(!p.simd_enabled());

        #[cfg(any(feature = "std", feature = "libm"))]
        {
            let mut q = Parser::with_simd();
            assert!(q.simd_enabled());
            q.reset();
            assert!(q.simd_enabled(), "reset must preserve the SIMD config");
        }
    }

    #[test]
    fn empty_input_returns_no_events() {
        assert!(Parser::new().parse_events(b"").is_empty());
    }

    #[test]
    fn osc_param_overflow_drops_excess() {
        let events = Parser::new()
            .parse_events(b"\x1b]0;1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19\x07");
        assert!(!events.is_empty());
    }

    #[test]
    fn c1_utf8_flushes_as_execute() {
        // U+0080 (C2 80) is a C1 control, dispatched as `execute`, not print.
        assert_eq!(
            Parser::new().parse_events(b"\xc2\x80"),
            vec![Event::Execute(0x80)]
        );
    }

    #[test]
    fn c0_controls_in_escape_state_execute() {
        // NUL stays in escape; CAN/SUB also return to ground.
        assert_eq!(
            Parser::new().parse_events(b"\x1b\x00"),
            vec![Event::Execute(0x00)]
        );
        assert_eq!(
            Parser::new().parse_events(b"\x1b\x18"),
            vec![Event::Execute(0x18)]
        );
    }

    #[test]
    fn c1_utf8_split_across_chunks_executes() {
        let mut p = Parser::new();
        let mut rec = Recording::new();
        p.advance(&mut rec, &[0xc2]);
        p.advance(&mut rec, &[0x80]);
        assert_eq!(rec.events, vec![Event::Execute(0x80)]);
    }

    #[test]
    fn multibyte_split_across_chunks_prints() {
        let mut p = Parser::new();
        let mut rec = Recording::new();
        p.advance(&mut rec, &[0xe4]);
        p.advance(&mut rec, &[0xb8, 0xad]); // 中
        assert_eq!(rec.events, vec![Event::Print('中')]);
    }

    #[test]
    fn dcs_dispatches_hook_put_unhook() {
        let events = Parser::new().parse_events(b"\x1bP1;2qab\x1b\\");
        // DcsHook, DcsPut(a), DcsPut(b), DcsUnhook, then EscDispatch for the ST final.
        assert_eq!(events.len(), 5);
    }

    #[test]
    fn csi_with_middle_intermediate_is_ignored() {
        // A middle intermediate pushes the CSI into ignore mode (DEC CsiIgnore).
        assert!(Parser::new().parse_events(b"\x1b[1 2m").is_empty());
    }

    #[test]
    fn ignored_csi_clears_state_before_next_sequence() {
        // A dropped CSI must not leak its intermediates into the next dispatch.
        let events = Parser::new().parse_events(b"\x1b[?)5h\x1b[1;1H");
        assert_eq!(events.len(), 1, "{events:?}");
        let Event::CsiDispatch {
            params,
            sep,
            intermediates,
            final_byte,
        } = &events[0]
        else {
            unreachable!("length asserted as 1 above");
        };
        assert_eq!(params.len(), 2);
        assert_eq!(params[0], 1);
        assert_eq!(params[1], 1);
        assert_eq!(*sep, 0);
        assert!(intermediates.is_empty(), "{intermediates:?}");
        assert_eq!(*final_byte, b'H');
    }

    #[test]
    fn osc_payload_overflow_is_capped() {
        // A payload past MAX_OSC_PAYLOAD is capped and flagged, never panics.
        let mut input = Vec::with_capacity(MAX_OSC_PAYLOAD + 16);
        input.extend_from_slice(b"\x1b]0;");
        input.extend(core::iter::repeat_n(b'a', MAX_OSC_PAYLOAD + 1));
        input.push(0x07);
        let events = Parser::new().parse_events(&input);
        // An over-limit OSC is dropped wholesale, so it yields no events.
        assert!(events.is_empty());
    }

    /// A sink recording fused `print_cup`/`print_sgr` calls and the split
    /// `csi_dispatch`/`print_bytes` fallbacks.
    #[derive(Default)]
    struct CupSink {
        cups: Vec<(Vec<i32>, u8, Vec<u8>)>,
        sgrs: Vec<(Vec<i32>, Vec<u8>)>,
        csi: usize,
        printed: usize,
    }

    impl crate::Perform for CupSink {
        fn print_cup(&mut self, params: &[i32], final_byte: u8, bytes: &[u8]) {
            self.cups
                .push((params.to_vec(), final_byte, bytes.to_vec()));
        }

        fn print_sgr(&mut self, params: &[i32], bytes: &[u8]) {
            self.sgrs.push((params.to_vec(), bytes.to_vec()));
        }

        fn csi_dispatch(
            &mut self,
            _params: &[i32],
            _sep: u16,
            _intermediates: &[u8],
            _final_byte: u8,
        ) {
            self.csi += 1;
        }

        fn print_bytes(&mut self, _s: &[u8]) {
            self.printed += 1;
        }
    }

    #[test]
    fn cup_fuses_following_printable_run() {
        let mut p = Parser::new();
        let mut sink = CupSink::default();
        p.advance(&mut sink, b"\x1b[1;2Hhello");
        assert_eq!(sink.cups, vec![(vec![1, 2], b'H', b"hello".to_vec())]);
        assert_eq!(sink.csi, 0);
        assert_eq!(sink.printed, 0);
    }

    #[test]
    fn cup_without_following_printable_stays_split() {
        let mut p = Parser::new();
        let mut sink = CupSink::default();
        p.advance(&mut sink, b"\x1b[1;2H");
        assert!(sink.cups.is_empty());
        assert_eq!(sink.csi, 1);
    }

    #[test]
    fn sgr_fuses_following_printable_run() {
        let mut p = Parser::new();
        let mut sink = CupSink::default();
        p.advance(&mut sink, b"\x1b[31mred");
        assert_eq!(sink.sgrs, vec![(vec![31], b"red".to_vec())]);
        assert_eq!(sink.csi, 0);
        assert_eq!(sink.printed, 0);
    }

    #[test]
    fn sgr_three_params_fuses_following_printable_run() {
        let mut p = Parser::new();
        let mut sink = CupSink::default();
        p.advance(&mut sink, b"\x1b[38;5;220mX");
        assert_eq!(sink.sgrs, vec![(vec![38, 5, 220], b"X".to_vec())]);
        assert_eq!(sink.csi, 0);
    }

    #[test]
    fn sgr_without_following_printable_stays_split() {
        let mut p = Parser::new();
        let mut sink = CupSink::default();
        p.advance(&mut sink, b"\x1b[31m");
        assert!(sink.sgrs.is_empty());
        assert_eq!(sink.csi, 1);
    }
}
