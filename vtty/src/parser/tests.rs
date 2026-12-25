// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parser tests.

use alloc::vec;
use alloc::vec::Vec;

use smallvec::SmallVec;

use super::Parser;
use crate::limits::MAX_OSC_PAYLOAD;
use crate::table::{Action, ParseState};
use crate::{Event, Recording};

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
        b"\x1b[1;31;44;m",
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
    let seq = input.escape_ascii();
    assert_eq!(
        events_bytes(&hot),
        events_bytes(&cold),
        "hot/cold divergence for `{seq}`\nhot:  {hot:?}\ncold: {cold:?}"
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
        let input: Vec<u8> =
            (0..len).map(|_| alphabet[(next() as usize) % alphabet.len()]).collect();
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

            assert_eq!(hot, cold, "hot/cold divergence for {state:?} + 0x{byte:02x}");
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
        let oscs = events.iter().filter(|e| matches!(e, Event::OscDispatch { .. })).count();
        assert_eq!(oscs, 1, "C1 0x{b:02x} interrupting OSC must dispatch exactly once: {events:?}");
        let execs = events.iter().filter(|e| matches!(e, Event::Execute(_))).count();
        assert_eq!(execs, executes(b), "C1 0x{b:02x} execute count: {events:?}");
    }

    // Each C1 interrupting DCS unhooks it exactly once, then executes.
    for b in 0x80..=0x9f {
        let events = Parser::new().parse_events(&[0x1b, b'P', b'q', b'x', b'y', b]);
        let unhooks = events.iter().filter(|e| matches!(e, Event::DcsUnhook)).count();
        assert_eq!(
            unhooks, 1,
            "C1 0x{b:02x} interrupting DCS must unhook exactly once: {events:?}"
        );
        let execs = events.iter().filter(|e| matches!(e, Event::Execute(_))).count();
        assert_eq!(execs, executes(b), "C1 0x{b:02x} execute count: {events:?}");
    }
}

#[test]
fn empty_input_returns_no_events() {
    assert!(Parser::new().parse_events(b"").is_empty());
}

#[test]
fn osc_param_overflow_drops_excess() {
    let events =
        Parser::new().parse_events(b"\x1b]0;1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19\x07");
    assert!(!events.is_empty());
}

#[test]
fn c1_utf8_flushes_as_execute() {
    // U+0080 (C2 80) is a C1 control, dispatched as `execute`, not print.
    assert_eq!(Parser::new().parse_events(b"\xc2\x80"), vec![Event::Execute(0x80)]);
}

#[test]
fn c0_controls_in_escape_state_execute() {
    // NUL stays in escape; CAN/SUB also return to ground.
    assert_eq!(Parser::new().parse_events(b"\x1b\x00"), vec![Event::Execute(0x00)]);
    assert_eq!(Parser::new().parse_events(b"\x1b\x18"), vec![Event::Execute(0x18)]);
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
    p.advance(&mut rec, &[0xe6]);
    p.advance(&mut rec, &[0xb3, 0xb3]); // 泳
    assert_eq!(rec.events, vec![Event::Print('泳')]);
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
    let Event::CsiDispatch { params, sep, intermediates, final_byte } = &events[0] else {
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
    sgrs_batch: Vec<(Vec<Vec<i32>>, Vec<u8>)>,
    csi: usize,
    printed: usize,
}

impl crate::Perform for CupSink {
    fn print_cup(&mut self, params: &[i32], final_byte: u8, bytes: &[u8]) {
        self.cups.push((params.to_vec(), final_byte, bytes.to_vec()));
    }

    fn print_sgr(&mut self, params: &[i32], bytes: &[u8]) {
        self.sgrs.push((params.to_vec(), bytes.to_vec()));
    }

    fn print_sgrs(&mut self, params: &[i32], ends: &[usize], bytes: &[u8]) {
        let groups = ends.windows(2).map(|w| params[w[0]..w[1]].to_vec()).collect();
        self.sgrs_batch.push((groups, bytes.to_vec()));
    }

    fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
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

#[test]
fn bare_sgr_fuses_following_printable_run() {
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    p.advance(&mut sink, b"\x1b[mword ");
    assert_eq!(sink.sgrs, vec![(vec![], b"word ".to_vec())]);
    assert_eq!(sink.csi, 0);
    assert_eq!(sink.printed, 0);
}

#[test]
fn bare_cup_fuses_following_printable_run() {
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    p.advance(&mut sink, b"\x1b[Hhome");
    assert_eq!(sink.cups, vec![(vec![], b'H', b"home".to_vec())]);
    assert_eq!(sink.csi, 0);
}

#[test]
fn consecutive_sgr_folds_into_one_print_sgrs() {
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    p.advance(&mut sink, b"\x1b[38;5;1m\x1b[48;5;2mword");
    assert_eq!(sink.sgrs_batch, vec![(vec![vec![38, 5, 1], vec![48, 5, 2]], b"word".to_vec())]);
    assert!(sink.sgrs.is_empty());
    assert_eq!(sink.csi, 0);
    assert_eq!(sink.printed, 0);
}

#[test]
fn consecutive_sgr_without_text_dispatches_in_order() {
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    p.advance(&mut sink, b"\x1b[1m\x1b[31m");
    assert!(sink.sgrs_batch.is_empty());
    // Two standalone `csi_dispatch` calls, one per SGR.
    assert_eq!(sink.csi, 2);
}

#[test]
fn consecutive_sgr_stops_at_a_non_sgr_csi() {
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    p.advance(&mut sink, b"\x1b[38;5;1m\x1b[2J");
    assert!(sink.sgrs_batch.is_empty());
    assert_eq!(sink.csi, 2);
}

#[test]
fn consecutive_sgr_params_capped_at_max_param_count() {
    // 16 + 16 + 1 params across three back-to-back SGRs exceed
    // `MAX_PARAM_COUNT` (32); the fold must stop instead of writing past the
    // flattened buffer.
    let mut p = Parser::new();
    let mut sink = CupSink::default();
    let mut input = Vec::new();
    input.extend_from_slice(b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16m");
    input.extend_from_slice(b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16m");
    input.extend_from_slice(b"\x1b[1m");
    p.advance(&mut sink, &input);
    // The two full SGRs fold and dispatch as groups; the third is standalone.
    assert_eq!(sink.csi, 3);
}
