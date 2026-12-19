// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Round-trip and error-path tests.

use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use smallvec::SmallVec;
use vtty_core::{
    Charset, Charsets, ColorId, ColorSpec, CursorStyle, Event, KittyFlags, MouseButton,
    MouseTracking, Perform, Recording, Sgr, SgrEffect, SgrFlags, State, StyleFlags, TermFlags,
    UnderlineStyle,
};
use vtty_status::{ProgramStatus, StatusKind, StatusState};

use super::*;

fn ok<T, E: core::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => unreachable!("unexpected error: {error:?}"),
    }
}

fn roundtrip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + core::fmt::Debug,
{
    let bytes = ok(encode_to_vec(value));
    ok(decode_from_slice(&bytes))
}

#[test]
fn integers_roundtrip() {
    assert_eq!(roundtrip(&0_u8), 0_u8);
    assert_eq!(roundtrip(&u8::MAX), u8::MAX);
    assert_eq!(roundtrip(&0x1234_u16), 0x1234_u16);
    assert_eq!(roundtrip(&0x1234_5678_u32), 0x1234_5678_u32);
    assert_eq!(roundtrip(&u64::MAX), u64::MAX);
    assert_eq!(roundtrip(&-42_i32), -42_i32);
    assert_eq!(roundtrip(&usize::MAX), usize::MAX);
}

#[test]
fn floats_roundtrip() {
    for value in [0.0_f32, -0.0_f32, 1.5_f32, f32::MIN_POSITIVE, f32::MAX, f32::INFINITY, f32::NAN]
    {
        let decoded = ok(decode_from_slice::<f32>(&ok(encode_to_vec(&value))));
        assert_eq!(decoded.to_bits(), value.to_bits(), "f32 {value:?}");
    }
    for value in [0.0_f64, -0.0_f64, 1.5_f64, f64::MIN_POSITIVE, f64::MAX, f64::INFINITY, f64::NAN]
    {
        let decoded = ok(decode_from_slice::<f64>(&ok(encode_to_vec(&value))));
        assert_eq!(decoded.to_bits(), value.to_bits(), "f64 {value:?}");
    }
}

#[test]
fn scalar_roundtrip() {
    assert_eq!(roundtrip(&()), ());
    assert!(ok(encode_to_vec(&())).is_empty());
    assert!(roundtrip(&true));
    assert!(!roundtrip(&false));
    assert_eq!(roundtrip(&'λ'), 'λ');
}

#[test]
fn option_roundtrip() {
    assert_eq!(roundtrip(&None::<u32>), None);
    assert_eq!(roundtrip(&Some(42_u32)), Some(42));
}

#[test]
fn sequences_roundtrip() {
    assert_eq!(roundtrip(&Vec::<u8>::new()), Vec::<u8>::new());
    assert_eq!(roundtrip(&vec![1_u8, 2, 3]), vec![1, 2, 3]);
    assert_eq!(roundtrip(&"".to_string()), "");
    assert_eq!(roundtrip(&"hello".to_string()), "hello");
    assert_eq!(roundtrip(&"泳🚀".to_string()), "泳🚀");
    assert_eq!(
        roundtrip(&vec!["a".to_string(), "泳".to_string()]),
        vec!["a".to_string(), "泳".to_string()]
    );
}

#[test]
fn event_roundtrip() {
    let events = vec![
        Event::Print('λ'),
        Event::PrintBytes(b"hello".to_vec()),
        Event::Execute(0x1b),
        Event::CsiDispatch {
            params: SmallVec::from([1, 31]),
            sep: 0,
            intermediates: SmallVec::from(*b" "),
            final_byte: b'm',
        },
        Event::EscDispatch { intermediates: SmallVec::new(), byte: b'7' },
        Event::DcsHook {
            params: SmallVec::new(),
            intermediates: SmallVec::new(),
            final_byte: b'q',
        },
        Event::DcsPut(b'x'),
        Event::DcsUnhook,
        Event::OscDispatch {
            params: SmallVec::from([b"0".to_vec(), b"title".to_vec()]),
            bell_terminated: false,
        },
    ];
    assert_eq!(roundtrip(&events), events);
}

#[test]
fn recording_roundtrip() {
    let recording = Recording { events: vec![Event::Print('a'), Event::Execute(b'\n')] };
    assert_eq!(roundtrip(&recording), recording);
}

#[test]
fn invalid_event_tag() {
    // A `u32` variant index of 255 (varint) is not a known `Event` variant.
    let bad = [0xff, 0x01];
    assert_eq!(decode_from_slice::<Event>(&bad), Err(DecodeError::InvalidValue));
}

#[test]
fn sequence_primitives_roundtrip() {
    assert_eq!(roundtrip(&ColorId(0)), ColorId(0));
    assert_eq!(
        roundtrip(&(SgrFlags::BOLD | SgrFlags::UNDERLINE)),
        SgrFlags::BOLD | SgrFlags::UNDERLINE
    );
    assert_eq!(roundtrip(&StyleFlags::all()), StyleFlags::all());
    assert_eq!(roundtrip(&TermFlags::ALT_SCREEN), TermFlags::ALT_SCREEN);
    assert_eq!(roundtrip(&KittyFlags::all()), KittyFlags::all());
    assert_eq!(roundtrip(&MouseTracking::SGR), MouseTracking::SGR);
    assert_eq!(roundtrip(&CursorStyle::Bar), CursorStyle::Bar);
    assert_eq!(roundtrip(&UnderlineStyle::Curly), UnderlineStyle::Curly);
    assert_eq!(roundtrip(&MouseButton::WheelRight), MouseButton::WheelRight);
    assert_eq!(roundtrip(&Charset::Dec), Charset::Dec);

    let mut charsets = Charsets::ascii();
    charsets.designate(1, Charset::Dec);
    assert_eq!(roundtrip(&charsets), charsets);
}

#[test]
fn invalid_enum_tag() {
    assert_eq!(decode_from_slice::<CursorStyle>(&[0xff]), Err(DecodeError::InvalidValue));
    assert_eq!(decode_from_slice::<Charset>(&[9]), Err(DecodeError::InvalidValue));
}

#[test]
fn state_roundtrip() {
    let mut s = State::new();
    s.print('泳');
    s.execute(b'\n');
    s.print_bytes(b"ab");

    assert_eq!(ok(decode_from_slice::<State>(&ok(encode_to_vec(&s)))), s);
}

#[test]
fn state_decode_rejects_invalid_offsets() {
    // `text = "a"` (len 1), `cursor = 0`, `line_start = 1` is inconsistent.
    let bytes = ok(encode_to_vec(&("a", 0_usize, 1_usize)));
    assert_eq!(decode_from_slice::<State>(&bytes), Err(DecodeError::InvalidValue));
}

#[test]
fn program_status_roundtrip() {
    let status = ProgramStatus {
        state: StatusState::Blocked,
        id: Some("build/test".into()),
        kind: Some(StatusKind::Permission),
        progress: Some(40),
        app: Some("terraform".into()),
        title: Some("US East".into()),
        msg: Some("Deploying v2".into()),
    };
    assert_eq!(roundtrip(&status), status);
}

#[test]
fn colorspec_roundtrip() {
    assert_eq!(roundtrip(&ColorSpec::Default), ColorSpec::Default);
    assert_eq!(roundtrip(&ColorSpec::Ansi(7)), ColorSpec::Ansi(7));
    assert_eq!(roundtrip(&ColorSpec::Indexed(196)), ColorSpec::Indexed(196));
    assert_eq!(roundtrip(&ColorSpec::Rgb(0x112233)), ColorSpec::Rgb(0x112233));
    assert_eq!(decode_from_slice::<ColorSpec>(&[4]), Err(DecodeError::InvalidValue));
}

#[test]
fn sgr_effect_roundtrip() {
    assert_eq!(roundtrip(&SgrEffect::Reset), SgrEffect::Reset);
    assert_eq!(roundtrip(&SgrEffect::Set(SgrFlags::BOLD)), SgrEffect::Set(SgrFlags::BOLD));
    assert_eq!(roundtrip(&SgrEffect::Clear(SgrFlags::ITALIC)), SgrEffect::Clear(SgrFlags::ITALIC));
    assert_eq!(
        roundtrip(&SgrEffect::Underline(UnderlineStyle::Dotted)),
        SgrEffect::Underline(UnderlineStyle::Dotted)
    );
    assert_eq!(roundtrip(&SgrEffect::Fg(ColorSpec::Ansi(3))), SgrEffect::Fg(ColorSpec::Ansi(3)));
    assert_eq!(
        roundtrip(&SgrEffect::Bg(ColorSpec::Rgb(0x010203))),
        SgrEffect::Bg(ColorSpec::Rgb(0x010203))
    );
    assert_eq!(
        roundtrip(&SgrEffect::UnderlineColor(ColorSpec::Indexed(5))),
        SgrEffect::UnderlineColor(ColorSpec::Indexed(5))
    );
    assert_eq!(roundtrip(&SgrEffect::ClearUnderlineColor), SgrEffect::ClearUnderlineColor);
}

#[test]
fn sgr_roundtrip() {
    let sgr = Sgr::new(SmallVec::from([38, 2, -1, 1, 2, 3]), 0b0010);
    assert_eq!(roundtrip(&sgr), sgr);
}

#[test]
fn status_enums_roundtrip() {
    for state in [
        StatusState::Idle,
        StatusState::Working,
        StatusState::Done,
        StatusState::Blocked,
        StatusState::Error,
        StatusState::Clear,
    ] {
        assert_eq!(roundtrip(&state), state);
    }
    for kind in [StatusKind::Permission, StatusKind::Question, StatusKind::Auth] {
        assert_eq!(roundtrip(&kind), kind);
    }
}

#[test]
fn decode_iter_events() {
    let events = vec![Event::Print('a'), Event::Execute(b'\n'), Event::Print('λ')];
    let mut bytes = Vec::new();
    for event in &events {
        bytes.extend_from_slice(&ok(encode_to_vec(event)));
    }
    let decoded: Vec<Event> = decode_iter(&bytes).map(ok).collect();
    assert_eq!(decoded, events);
}
