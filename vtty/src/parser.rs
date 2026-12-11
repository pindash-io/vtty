// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Byte-input VT500 parser.
//!
//! [`Perform`](crate::Perform) and the owned [`Event`](crate::Event) API come
//! from `vtty_core`. The parser is split by concern: `ground`, `dispatch`,
//! `osc`, `dcs`, `escape`, and `accum` hold the state handlers, `state` the
//! accumulator structs, and `table`/`utf8` the DEC table and UTF-8 decoder.

use alloc::vec::Vec;

use smallvec::SmallVec;

use vtty_core::{Event, Perform, Recording};
use vtty_simd::Scanner;

use crate::limits::{
    DEFAULT_BATCH, MAX_INTERMEDIATES, MAX_OSC_PARAMS, MAX_OSC_PAYLOAD, MAX_PARAM_COUNT,
};
use crate::table::ParseState;
use crate::utf8::{PartialUtf8, trailing_partial};

mod accum;
mod dcs;
mod dispatch;
mod escape;
mod ground;
mod osc;
mod state;
#[cfg(test)]
mod tests;

use state::{Intermediates, Osc, OscBuffer, Params};

/// A byte-input VT500 parser.
///
/// UTF-8 decoding plus inline dispatch to a [`Perform`] sink.
///
/// All parsing state is inline, so construction never allocates; only an OSC
/// payload past 56 bytes grows the heap. [`Parser::advance`] feeds a sink
/// directly, [`Parser::parse_events`] collects `Vec<Event>` instead.
///
/// # Type parameters
///
/// - `OSC_CAP`: maximum bytes kept for one OSC payload, before it overflows.
/// - `BATCH`: number of codepoints in the SIMD decode buffer.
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
#[derive(Debug)]
pub struct Parser<const OSC_CAP: usize = MAX_OSC_PAYLOAD, const BATCH: usize = DEFAULT_BATCH> {
    state: ParseState,
    /// Byte scanners bound to one SIMD level.
    scanner: Scanner,
    /// Reused UTF-8 decode output, zeroed once per parser.
    #[cfg(feature = "simd")]
    decode_buf: [u32; BATCH],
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
    /// Routes the escape states through the table instead of the inline
    /// handlers, so a test can differential the two. Test-only.
    #[cfg(test)]
    cold: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    /// Creates an empty parser in the ground state at the best SIMD level
    /// available on the CPU, with the default capacities.
    ///
    /// Never allocates. With the `simd` feature (default), the scans and
    /// UTF-8 validation use that level.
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
    pub fn new() -> Self {
        Self {
            scanner: Scanner::new(),
            ..Self::DEFAULT
        }
    }

    /// Creates an empty parser at the strongest statically supported SIMD
    /// level.
    ///
    /// Unlike [`Parser::new`], this is `const` and uses [`Scanner::DEFAULT`]
    /// instead of runtime detection.
    #[inline]
    pub const fn with_baseline() -> Self {
        Self::DEFAULT
    }
}

impl<const OSC_CAP: usize, const BATCH: usize> Parser<OSC_CAP, BATCH> {
    /// An empty parser in the ground state, usable in a `const` context.
    pub const DEFAULT: Self = Self {
        state: ParseState::Ground,
        scanner: Scanner::DEFAULT,
        #[cfg(feature = "simd")]
        decode_buf: [0; BATCH],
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
        #[cfg(test)]
        cold: false,
    };

    /// Creates an empty parser with this type's capacities at the best SIMD
    /// level available on the CPU.
    ///
    /// Like [`DEFAULT`](Self::DEFAULT) but with runtime detection instead of
    /// the strongest statically supported level.
    #[inline]
    pub fn with_capacities() -> Self {
        Self {
            scanner: Scanner::new(),
            ..Self::DEFAULT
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

        // Complete a carried-over partial code point (ground-only; payload
        // bytes keep split UTF-8 raw).
        if self.state == ParseState::Ground && self.partial.pending() {
            i = self.complete_partial(p, bytes, i);
        }

        // Only string payloads skip the scan; a chunk may start mid-CSI and
        // reach ground before its tail.
        let payload = matches!(
            self.state,
            ParseState::OscString | ParseState::DcsPassthrough | ParseState::SosPmApcString
        );

        // One detection per chunk; the ground loop takes the prefix length.
        let valid_end = if payload {
            bytes.len()
        } else if let Some((v, partial)) = trailing_partial(&bytes[i..]) {
            self.partial = partial;
            i + v
        } else {
            bytes.len()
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

    /// Completes a carried-over partial code point, advancing `i` past its
    /// continuation bytes.
    ///
    /// A non-continuation byte drops the partial and prints `U+FFFD`; that
    /// byte is then re-processed by the main loop.
    #[inline]
    fn complete_partial<P: Perform>(&mut self, p: &mut P, bytes: &[u8], mut i: usize) -> usize {
        while i < bytes.len() {
            if !self.partial.feed(bytes[i]) {
                p.print(char::REPLACEMENT_CHARACTER);
                break;
            }
            i += 1;
            if self.partial.pending() {
                continue;
            }
            // Check the numeric value first; control ranges need no `char`, so only
            // the print branch converts.
            let cp = self.partial.codepoint();
            if matches!(cp, 0x00..=0x1f | 0x7f..=0x9f) {
                p.execute(cp as u8);
            } else {
                p.print(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            break;
        }
        i
    }

    /// Returns to the ground state, dropping any partial code point and OSC
    /// payload without allocating.
    ///
    /// Reuse a parser for a new stream without leaking a half-assembled
    /// sequence into it.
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
        *self = Self {
            scanner: self.scanner,
            ..Self::DEFAULT
        };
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
}
