// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Parser end-to-end tests, ported from the old `vt` crate's suite.

use vtty::{Event, Parser, Perform};

#[derive(Default)]
#[allow(
    clippy::type_complexity,
    reason = "event vectors mirror the parser's callback signatures"
)]
struct Collecting {
    printed: String,
    executed: Vec<u8>,
    csi: Vec<(Vec<u16>, Vec<u8>, char, Vec<bool>)>,
    osc: Vec<Vec<Vec<u8>>>,
    esc: Vec<(Vec<u8>, u8)>,
}

impl Perform for Collecting {
    fn print(&mut self, c: char) {
        self.printed.push(c);
    }
    fn print_bytes(&mut self, s: &[u8]) {
        for &b in s {
            self.printed.push(b as char);
        }
    }
    fn execute(&mut self, b: u8) {
        self.executed.push(b);
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the -1 sentinel surfaces as u16::MAX"
    )]
    fn csi_dispatch(&mut self, params: &[i32], sep: u16, inters: &[u8], final_byte: u8) {
        // The `-1` empty-param sentinel surfaces as `u16::MAX` after the
        // `i32 → u16` cast (asserted by `csi_trailing_empty_param_is_sentinel`).
        let values: Vec<u16> = params.iter().map(|&p| p as u16).collect();
        // Bit `i` of `sep` marks param `i` as followed by a colon.
        let seps: Vec<bool> = (0..values.len())
            .map(|i| i < 16 && sep & (1 << i) != 0)
            .collect();
        self.csi
            .push((values, inters.to_vec(), final_byte as char, seps));
    }
    fn esc_dispatch(&mut self, inters: &[u8], b: u8) {
        self.esc.push((inters.to_vec(), b));
    }
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell: bool) {
        self.osc.push(params.iter().map(|p| p.to_vec()).collect());
    }
}

fn parse(bytes: &[u8]) -> Collecting {
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, bytes);
    c
}

#[test]
fn print_ascii_and_utf8() {
    let c = parse("aλ🚀\n".as_bytes());
    assert_eq!(c.printed, "aλ🚀");
    assert_eq!(c.executed, vec![b'\n']);
}

#[cfg(any(feature = "std", feature = "libm"))]
#[test]
fn simd_and_scalar_paths_agree() {
    // `Parser::new()` (scalar) and `Parser::with_simd()` must produce the
    // same event stream.
    let bytes = b"\x1b[31mred \xce\xbb \xf0\x9f\x9a\x80 \x1b[0mplain\n";

    let mut scalar = Parser::new();
    let mut a = Collecting::default();
    scalar.advance(&mut a, bytes);

    let mut simd = Parser::with_simd();
    let mut b = Collecting::default();
    simd.advance(&mut b, bytes);

    assert_eq!(a.printed, b.printed);
    assert_eq!(a.executed, b.executed);
    assert_eq!(a.csi, b.csi);
    assert_eq!(a.osc, b.osc);
    assert_eq!(a.esc, b.esc);
}

/// Records `print_codepoints` batches apart from lone `print` calls, so the
/// bulk non-ASCII path can be asserted.
#[cfg(any(feature = "std", feature = "libm"))]
#[derive(Default)]
struct CodepointBatches {
    batches: Vec<Vec<u32>>,
    executed: Vec<u8>,
}

#[cfg(any(feature = "std", feature = "libm"))]
impl Perform for CodepointBatches {
    fn print_codepoints(&mut self, codepoints: &[u32]) {
        self.batches.push(codepoints.to_vec());
    }
    fn print(&mut self, c: char) {
        self.batches.push(vec![c as u32]);
    }
    fn execute(&mut self, b: u8) {
        self.executed.push(b);
    }
}

#[cfg(any(feature = "std", feature = "libm"))]
#[test]
fn print_codepoints_batches_utf8_runs() {
    // 11 x 3 bytes of CJK, no ESC: long enough for the SIMD batch (32-byte
    // probe window).
    let text = "中中中中中中中中中中中";

    let mut p = Parser::with_simd();
    let mut sink = CodepointBatches::default();
    p.advance(&mut sink, text.as_bytes());

    let flat: Vec<u32> = sink.batches.iter().flatten().copied().collect();
    assert_eq!(flat, text.chars().map(|c| c as u32).collect::<Vec<_>>());
    #[cfg(any(feature = "std", feature = "libm"))]
    assert!(
        sink.batches.iter().any(|b| b.len() > 1),
        "SIMD path should batch code points, got {:?}",
        sink.batches
    );
}

#[test]
fn csi_no_params_is_empty() {
    // A param-less CSI (`CSI H`) dispatches with an empty param list (so
    // decoders can distinguish it from an explicit `CSI 0 …`).
    let c = parse(b"\x1b[H");
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0, vec![]);
    assert_eq!(c.csi[0].2, 'H');
}

#[test]
fn csi_semicolon_params() {
    let c = parse(b"\x1b[1;4H");
    assert_eq!(c.csi[0].0, vec![1, 4]);
    assert_eq!(c.csi[0].3, vec![false, false]);
}

#[test]
fn csi_trailing_empty_param_is_sentinel() {
    // ConPTY's trailing `;` must dispatch as the `-1` sentinel, not `0`
    // (a reset).
    let c = parse(b"\x1b[48;2;255;128;0;m");
    assert_eq!(c.csi[0].0, vec![48, 2, 255, 128, 0, u16::MAX]);
}

#[test]
fn csi_paramless_split_across_writes_is_empty() {
    // `CSI s` split across calls must still dispatch an empty param list, not
    // `[0]`.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, b"\x1b[");
    p.advance(&mut c, b"s");
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0, vec![]);
    assert_eq!(c.csi[0].2, 's');
}

#[test]
fn csi_colon_params() {
    let c = parse(b"\x1b[4:2m");
    assert_eq!(c.csi[0].0, vec![4, 2]);
    // param 0 (the 4) was followed by a colon.
    assert_eq!(c.csi[0].3, vec![true, false]);
}

#[test]
fn csi_colon_rgb() {
    let c = parse(b"\x1b[38:2:255:0:0m");
    assert_eq!(c.csi[0].0, vec![38, 2, 255, 0, 0]);
    assert_eq!(c.csi[0].3, vec![true, true, true, true, false]);
}

#[test]
fn csi_colon_empty_middle_param() {
    // nvim's `58:2::r:g:b` empty colorspace must surface as `-1`, not `0`.
    let c = parse(b"\x1b[58:2::255:0:0m");
    assert_eq!(c.csi[0].0, vec![58, 2, u16::MAX, 255, 0, 0]);
    assert_eq!(c.csi[0].3, vec![true, true, true, true, true, false]);
}

#[test]
fn csi_private_marker_intermediate() {
    let c = parse(b"\x1b[?25h");
    assert_eq!(c.csi[0].2, 'h');
    assert_eq!(c.csi[0].1, vec![b'?']);
    assert_eq!(c.csi[0].0, vec![25]);
}

#[test]
fn esc_dispatch_with_intermediate() {
    let c = parse(b"\x1b(0");
    assert_eq!(c.esc[0].0, vec![b'(']);
    assert_eq!(c.esc[0].1, b'0');
}

#[test]
fn osc_bel_terminated() {
    let c = parse(b"\x1b]0;title\x07");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"0".to_vec(), b"title".to_vec()]);
}

#[test]
fn osc_st_terminated() {
    let c = parse(b"\x1b]2;x\x1b\\");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"x".to_vec()]);
}

#[test]
fn osc_sixteen_params_across_multiple_parsers() {
    // A 16-param OSC: all 16 dispatch, and no slice leaks between parsers.
    let mut bytes = vec![0x1b, b']'];
    for i in 0..16 {
        if i > 0 {
            bytes.push(b';');
        }
        bytes.extend_from_slice(i.to_string().as_bytes());
    }
    bytes.push(0x07);

    for _ in 0..3 {
        let mut p = Parser::new();
        let mut c = Collecting::default();
        p.advance(&mut c, &bytes);
        assert_eq!(c.osc.len(), 1);
        assert_eq!(c.osc[0].len(), 16, "all 16 params must dispatch");
        for (i, param) in c.osc[0].iter().enumerate() {
            assert_eq!(param, i.to_string().as_bytes());
        }
    }
}

#[test]
fn osc_payload_over_limit_is_discarded() {
    // A payload at/under the cap dispatches; one byte over is dropped whole.
    let mut under = Parser::new();
    let mut c = Collecting::default();
    under.advance(&mut c, b"\x1b]52;c;");
    under.advance(&mut c, &vec![b'a'; 1024]);
    under.advance(&mut c, b"\x07");
    assert_eq!(c.osc.len(), 1, "small OSC must dispatch");

    let mut over = Parser::new();
    let mut c = Collecting::default();
    over.advance(&mut c, b"\x1b]52;c;");
    over.advance(&mut c, &vec![b'a'; 1_048_577]); // MAX_OSC_PAYLOAD + 1
    over.advance(&mut c, b"\x07");
    assert!(c.osc.is_empty(), "oversized OSC must be discarded");

    // A parser that saw an oversized OSC still parses the next one cleanly.
    over.advance(&mut c, b"\x1b]0;ok\x07");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"0".to_vec(), b"ok".to_vec()]);
}

#[test]
fn osc_single_call_payload_over_limit_is_discarded() {
    // A single `advance` call (deferred path) must still cap the payload.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    let mut buf = b"\x1b]0;".to_vec();
    buf.extend_from_slice(&vec![b'a'; 1_048_577]); // MAX_OSC_PAYLOAD + 1
    buf.push(0x07);
    p.advance(&mut c, &buf);
    assert!(
        c.osc.is_empty(),
        "single-call oversized OSC must be discarded"
    );

    // The parser still works afterward.
    p.advance(&mut c, b"\x1b]0;ok\x07");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"0".to_vec(), b"ok".to_vec()]);
}

#[test]
fn osc_payload_keeps_a_split_utf8_sequence() {
    // A raw-C1 OSC followed by a 4-byte lead and two of its continuations: the
    // bytes are payload, not a ground-state code point, so nothing is printed
    // or executed and the payload keeps them.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0x04, 0x9d, 0xff, 0xf1, 0x8a, 0x87, 0x07]);
    assert_eq!(c.executed, vec![0x04]);
    assert!(
        c.printed.is_empty(),
        "a payload byte must not reach the screen"
    );
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0][0], vec![0xff, 0xf1, 0x8a, 0x87]);
}

#[test]
fn utf8_split_across_chunks() {
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0xce]); // first byte of λ
    assert!(c.printed.is_empty());
    p.advance(&mut c, &[0xbb]); // second byte
    assert_eq!(c.printed, "λ");
}

#[test]
fn utf8_partial_abort_emits_single_replacement() {
    // A 3-byte lead then a non-continuation byte emits one U+FFFD, then
    // decodes the byte.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0xe4]); // partial lead, 2 continuations expected
    assert!(c.printed.is_empty());
    p.advance(&mut c, b"X");
    assert_eq!(c.printed, "\u{FFFD}X");
    assert!(
        c.executed.is_empty(),
        "aborted partial must not emit a control: {:?}",
        c.executed
    );
}

#[test]
fn utf8_partial_abort_after_continuation_emits_single_replacement() {
    // A partial that consumes a continuation byte and then aborts still emits
    // one U+FFFD.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0xe4]); // partial lead, 2 continuations expected
    assert!(c.printed.is_empty());
    p.advance(&mut c, &[0x80, b'X']); // one continuation, then non-continuation
    assert_eq!(c.printed, "\u{FFFD}X");
    assert!(c.executed.is_empty());
}

#[test]
fn utf8_flush_emits_pending_partial_as_replacement() {
    // A trailing partial at end-of-stream becomes one U+FFFD (W3C), and a
    // second flush is a no-op.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0xe4]); // 3-byte lead, 2 continuations expected
    assert!(c.printed.is_empty());
    p.flush(&mut c);
    assert_eq!(c.printed, "\u{FFFD}");
    p.flush(&mut c);
    assert_eq!(c.printed, "\u{FFFD}");
}

#[test]
fn parser_reset_clears_state_and_partial() {
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, &[0xe4]); // pending partial
    p.reset();
    p.flush(&mut c);
    assert!(c.printed.is_empty(), "reset must clear the pending partial");
}

#[test]
fn paramless_csi_after_aborted_csi_dispatches_empty() {
    // A digit-only `CSI 1` then `ESC [ H` resets the partial parameter, so
    // `CSI H` dispatches `[]`.
    let mut p = Parser::new();
    let mut c = Collecting::default();
    p.advance(&mut c, b"\x1b[1");
    p.advance(&mut c, b"\x1b[H");
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0, Vec::<u16>::new());
    assert_eq!(c.csi[0].2, 'H');
}

#[test]
fn standalone_c1_control_executes() {
    // 0x9b (CSI) standalone byte → enters CSI entry (8-bit form); no final
    // byte arrives, so nothing is dispatched or executed.
    let c = parse(&[0x9b]);
    assert!(c.executed.is_empty());
    assert!(c.csi.is_empty());
}

#[test]
fn event_collector_api() {
    let mut p = Parser::new();
    let events = p.parse_events(b"\x1b[31mX");
    assert_eq!(
        events,
        vec![
            Event::CsiDispatch {
                params: vec![31].into_iter().collect(),
                sep: 0,
                intermediates: Vec::new().into_iter().collect(),
                final_byte: b'm',
            },
            Event::PrintBytes(b"X".to_vec()),
        ]
    );
}

#[test]
fn dcs_hook_put_unhook() {
    let mut p = Parser::new();
    let events = p.parse_events(b"\x1bP1;2$rpayload\x1b\\");
    assert_eq!(
        events[0],
        Event::DcsHook {
            params: vec![1, 2].into_iter().collect(),
            intermediates: vec![b'$'].into_iter().collect(),
            final_byte: b'r',
        }
    );
    let puts: Vec<u8> = events[1..8]
        .iter()
        .map(|e| match e {
            Event::DcsPut(b) => *b,
            other => panic!("expected DcsPut, got {other:?}"),
        })
        .collect();
    assert_eq!(puts, b"payload");
    assert_eq!(events[8], Event::DcsUnhook);
    // The `\` of the `ESC \` ST terminator dispatches as an escape final,
    // matching vte (the differential baseline).
    assert_eq!(
        events[9],
        Event::EscDispatch {
            intermediates: Vec::new().into_iter().collect(),
            byte: b'\\'
        }
    );
}

#[test]
fn ris_esc_dispatch_empty_intermediates() {
    let c = parse(b"\x1bc");
    assert_eq!(c.esc, vec![(Vec::new(), b'c')]);
}

#[test]
fn dcs_no_params_is_empty() {
    let mut p = Parser::new();
    let events = p.parse_events(b"\x1bPqpayload\x1b\\");
    assert_eq!(
        events[0],
        Event::DcsHook {
            params: Vec::new().into_iter().collect(),
            intermediates: Vec::new().into_iter().collect(),
            final_byte: b'q',
        }
    );
}

#[test]
fn multiple_csi_params() {
    let c = parse(b"\x1b[1;2;3m");
    assert_eq!(c.csi[0].0, vec![1, 2, 3]);
    assert_eq!(c.csi[0].2, 'm');
}

#[test]
fn csi_params_capped_at_32() {
    // A malicious stream with thousands of `;` must not grow the param
    // vector unboundedly; only the first 32 are kept (vte/rio-vt cap).
    let mut seq = vec![0x1b, b'['];
    for _ in 0..1000 {
        seq.push(b'7');
        seq.push(b';');
    }
    seq.push(b'm');
    let c = parse(&seq);
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0.len(), 32);
    assert_eq!(c.csi[0].2, 'm');
}

// 8-bit C1 handling (DEC "anywhere" transitions)

#[test]
fn c1_csi_introducer_starts_sequence() {
    // 0x9b is the 8-bit form of CSI.
    let c = parse(b"\x9b1;2H");
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0, vec![1, 2]);
    assert_eq!(c.csi[0].2, 'H');
}

#[test]
fn c1_osc_introducer_and_st_terminator() {
    // 0x9d = OSC, 0x9c = ST (8-bit).
    let c = parse(b"\x9d0;title\x9c");
    assert_eq!(c.osc, vec![vec![b"0".to_vec(), b"title".to_vec()]]);
}

#[test]
fn c1_aborts_in_progress_csi() {
    // A raw CSI (0x9b) inside a 7-bit CSI aborts it and starts fresh.
    let c = parse(b"\x1b[1;\x9b2;3m");
    assert_eq!(c.csi.len(), 1);
    assert_eq!(c.csi[0].0, vec![2, 3]);
    assert_eq!(c.csi[0].2, 'm');
}

#[test]
fn c1_st_is_noop_terminator() {
    // 0x9c (ST) inside a CSI is a no-op and returns to ground; a following
    // printable char is printed.
    let c = parse(b"\x1b[1\x9cX");
    assert!(c.csi.is_empty());
    assert_eq!(c.printed, "X");
}

#[test]
fn c1_other_controls_execute_and_cancel() {
    // 0x84 (IND, a non-introducer C1) inside CSI executes and cancels it.
    let c = parse(b"\x1b[1\x84");
    assert!(c.csi.is_empty());
    assert_eq!(c.executed, vec![0x84]);
}

#[test]
fn event_to_bytes_round_trips_the_parser() {
    use smallvec::SmallVec;

    let cases: &[(&[u8], Event)] = &[
        (b"X", Event::PrintBytes(b"X".to_vec())),
        (
            b"\x1b[1;31m",
            Event::CsiDispatch {
                params: SmallVec::from([1, 31]),
                sep: 0,
                intermediates: SmallVec::new(),
                final_byte: b'm',
            },
        ),
        (
            b"\x1b[4:2m",
            Event::CsiDispatch {
                params: SmallVec::from([4, 2]),
                sep: 0b01,
                intermediates: SmallVec::new(),
                final_byte: b'm',
            },
        ),
        // Empty params keep their `-1` / `-2` sentinels through a write.
        (
            b"\x1b[1;m",
            Event::CsiDispatch {
                params: SmallVec::from([1, -1]),
                sep: 0,
                intermediates: SmallVec::new(),
                final_byte: b'm',
            },
        ),
        (
            b"\x1b[;1m",
            Event::CsiDispatch {
                params: SmallVec::from([-2, 1]),
                sep: 0,
                intermediates: SmallVec::new(),
                final_byte: b'm',
            },
        ),
        (
            b"\x1b[;;m",
            Event::CsiDispatch {
                params: SmallVec::from([-2, -2, -1]),
                sep: 0,
                intermediates: SmallVec::new(),
                final_byte: b'm',
            },
        ),
        (
            b"\x1b7",
            Event::EscDispatch {
                intermediates: SmallVec::new(),
                byte: b'7',
            },
        ),
        // BEL-terminated OSC: avoids the extra `EscDispatch` an ST emits.
        (
            b"\x1b]0;title\x07",
            Event::OscDispatch {
                params: SmallVec::from([b"0".to_vec(), b"title".to_vec()]),
                bell_terminated: true,
            },
        ),
    ];

    // Single events encode to their canonical bytes and parse back to the
    // same event.
    for (bytes, event) in cases {
        let mut out = SmallVec::<u8, 16>::new();
        event.write_bytes(&mut out);
        assert_eq!(out.as_ref(), *bytes);
        let mut parser = Parser::new();
        let events = parser.parse_events(bytes);
        assert_eq!(events.len(), 1);
        assert_eq!(&events[0], event);
    }
}

#[test]
fn event_to_bytes_dcs_hook_put_unhook() {
    use smallvec::SmallVec;

    let mut out = SmallVec::<u8, 16>::new();
    Event::DcsHook {
        params: SmallVec::new(),
        intermediates: SmallVec::from(*b"$"),
        final_byte: b'q',
    }
    .write_bytes(&mut out);
    assert_eq!(out.as_ref(), b"\x1bP$q");

    out.clear();
    Event::DcsPut(b'r').write_bytes(&mut out);
    assert_eq!(out.as_ref(), b"r");

    out.clear();
    Event::DcsUnhook.write_bytes(&mut out);
    assert_eq!(out.as_ref(), b"\x1b\\");
}

#[test]
fn osc_payload_with_more_continuations_than_the_lead_needs_does_not_underflow() {
    // `d0` needs one continuation; the two after it oversatisfy it. The
    // counter must saturate, not underflow (differential-simd found this).
    let c = parse(b"\x1b]2;a\xd0\xa2\xb7b\x1b\\");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"a\xd0\xa2\xb7b".to_vec()]);
}

#[test]
fn osc_payload_keeps_a_0x9c_continuation_byte() {
    // U+2733 is E2 9C B3. 0x9C is ST in an 8-bit stream, but inside a UTF-8
    // sequence it is payload: ending the string there truncates every title,
    // URI and clipboard entry carrying a code point from U+2700..=U+27BF.
    let c = parse(b"\x1b]2;a\xe2\x9c\xb3b\x1b\\");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"a\xe2\x9c\xb3b".to_vec()]);

    // The sequence may be the third byte as well (U+121C, E1 88 9C).
    let c = parse(b"\x1b]2;\xe1\x88\x9c\x1b\\");
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"\xe1\x88\x9c".to_vec()]);
}

#[test]
fn osc_payload_keeps_a_0x9c_continuation_across_chunks() {
    // The lead byte arrives in one chunk, the continuation in the next.
    let mut parser = Parser::new();
    let mut c = Collecting::default();
    parser.advance(&mut c, b"\x1b]2;a\xe2");
    parser.advance(&mut c, b"\x9c\xb3b\x1b\\");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"a\xe2\x9c\xb3b".to_vec()]);
    assert!(c.printed.is_empty(), "the glyph must not reach the screen");
}

#[test]
fn osc_standalone_0x9c_still_terminates() {
    // Outside a sequence 0x9C is an 8-bit ST and still ends the string.
    let c = parse(b"\x1b]2;x\x9cy");
    assert_eq!(c.osc.len(), 1);
    assert_eq!(c.osc[0], vec![b"2".to_vec(), b"x".to_vec()]);
}

#[test]
fn text_after_an_osc_terminator_prints() {
    // The byte after the terminator is text, not part of the string: a sink
    // that loses it truncates the next prompt line. All three terminators end
    // the string and hand the parser back to ground.
    for (terminator, bytes) in [
        ("BEL", &b"\x1b]2;x\x07y"[..]),
        ("ST", b"\x1b]2;x\x1b\\y"),
        ("8-bit ST", b"\x1b]2;x\x9cy"),
    ] {
        let c = parse(bytes);
        assert_eq!(c.osc.len(), 1, "{terminator}: one dispatch");
        assert_eq!(c.osc[0], vec![b"2".to_vec(), b"x".to_vec()], "{terminator}");
        assert_eq!(c.printed, "y", "{terminator}: the text after it prints");
    }
}

#[test]
fn osc8_uri_with_multibyte_survives_any_split() {
    // An OSC 8 hyperlink URI carrying 3- and 4-byte characters, split at
    // every byte boundary. The payload must arrive byte-for-byte.
    let uri = "https://星.com/\u{2500}\u{03c0}\u{1f680}";
    let mut input = b"\x1b]8;;".to_vec();
    input.extend_from_slice(uri.as_bytes());
    input.extend_from_slice(b"\x1b\\");
    for split in 0..=input.len() {
        let mut parser = Parser::new();
        let mut c = Collecting::default();
        parser.advance(&mut c, &input[..split]);
        parser.advance(&mut c, &input[split..]);
        assert_eq!(
            c.osc.len(),
            1,
            "split {split}: one dispatch, got {:?}",
            c.osc
        );
        assert_eq!(
            c.osc[0],
            vec![b"8".to_vec(), b"".to_vec(), uri.as_bytes().to_vec()],
            "split {split}"
        );
    }
}
