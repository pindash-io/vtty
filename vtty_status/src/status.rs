// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Program Status Protocol (`OSC 7501`).
//!
//! Parse and encode.
//!
//! A program reports its state (idle, working, done, blocked, error) to
//! the terminal, or clears a previously reported status:
//!
//! ```text
//! ESC ] 7501 ; state=working:app=brew:msg=<base64> ESC \
//! ```
//!
//! The on-wire form is `ESC ] 7501 ; body ESC \`:
//! - `ESC ]` (`0x1b 0x5d`): the OSC introducer.
//! - `7501`: the program-status protocol number.
//! - `;`: the OSC parameter separator.
//! - `body`: `key=value` pairs joined by `:`.
//! - `ESC \` (`0x1b 0x5c`): the string terminator.
//!
//! [`ProgramStatus`] parses the body into a typed record;
//! [`ProgramStatus::write_osc`] encodes one back into the full escape sequence.
//!
//! See <https://www.superlogical.com/rex/docs/build/program-status>.

use alloc::vec::Vec;

use bases::{Base64, Base64Unpadded};
use compact_str::CompactString;

use vtty_core::Perform;

/// Report body limit, bytes.
const MAX_SEQUENCE: usize = 4096;

/// Key limit, bytes.
const MAX_KEY: usize = 16;

/// Message limits.
///
/// Base64 on the wire, then decoded.
const MAX_MSG_ENCODED: usize = 2732;

const MAX_MSG_DECODED: usize = 2048;

/// Title limits.
///
/// Base64 on the wire, then decoded.
const MAX_TITLE_ENCODED: usize = 256;

const MAX_TITLE_DECODED: usize = 192;

/// App name limit, bytes.
const MAX_APP: usize = 32;

/// Id limits.
///
/// Total, per segment, and depth.
const MAX_ID: usize = 128;

const MAX_ID_SEGMENT: usize = 32;

const MAX_ID_DEPTH: usize = 8;

/// The protocol's OSC number.
const OSC_NUM: &[u8] = b"7501";

/// OSC introducer (`ESC ]`).
const SEQ_OSC: &[u8] = b"\x1b]";

/// String terminator (`ESC \`).
const SEQ_ST: &[u8] = b"\x1b\\";

/// Implements `parse` (name → variant) and `as_bytes` (variant → name) for a
/// fieldless enum whose variants each have a fixed lowercase protocol name.
macro_rules! named_bytes {
    ($ty:ident, $($variant:ident => $name:literal),+ $(,)?) => {
        impl $ty {
            #[must_use]
            #[inline]
            const fn parse(value: &[u8]) -> Option<Self> {
                Some(match value {
                    $($name => Self::$variant),+,
                    _ => return None,
                })
            }

            #[inline]
            const fn as_bytes(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }
    };
}

/// Extension for [`Perform`] sinks that want typed `OSC 7501` reports.
pub trait PerformProgramStatus: Perform {
    /// Called with each valid `OSC 7501` report.
    fn program_status(&mut self, _status: ProgramStatus) {}

    /// Routes one OSC dispatch.
    ///
    /// Call this first in [`Perform::osc_dispatch`]. Returns `true` when the
    /// params were a valid `OSC 7501` report (and [`Self::program_status`] was
    /// called).
    fn route_osc_7501(&mut self, params: &[&[u8]]) -> bool {
        let Some(status) = ProgramStatus::from_osc_params(params) else {
            return false;
        };
        self.program_status(status);
        true
    }
}

/// The state a program reports.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatusState {
    /// At rest.
    #[default]
    Idle = 0,
    /// Running, may carry progress.
    Working = 1,
    /// Finished successfully.
    Done = 2,
    /// Waiting on the user.
    Blocked = 3,
    /// Failed.
    Error = 4,
    /// Clears the addressed record.
    Clear = 5,
}

named_bytes!(
    StatusState,
    Idle => b"idle",
    Working => b"working",
    Done => b"done",
    Blocked => b"blocked",
    Error => b"error",
    Clear => b"clear",
);

/// What a `blocked` program is waiting for.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatusKind {
    /// Approval needed.
    #[default]
    Permission = 0,
    /// An answer is needed.
    Question = 1,
    /// A login or credential.
    Auth = 2,
}

named_bytes!(
    StatusKind,
    Permission => b"permission",
    Question => b"question",
    Auth => b"auth",
);

/// A parsed `OSC 7501` report. No `id` addresses the root; each report
/// replaces its record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramStatus {
    /// The reported state. Required by the protocol.
    pub state: StatusState,
    /// Optional record path (`a/b/c`); absent means the root record.
    pub id: Option<CompactString>,
    /// Why the program is `blocked`; ignored for other states.
    pub kind: Option<StatusKind>,
    /// Progress in `0..=100`; absent means indeterminate.
    pub progress: Option<u8>,
    /// Stable program identifier (`cargo`, `terraform`, …).
    pub app: Option<CompactString>,
    /// Short human-readable label.
    pub title: Option<CompactString>,
    /// One human-readable line about what the record is doing.
    pub msg: Option<CompactString>,
}

impl ProgramStatus {
    /// Feature-detection query.
    ///
    /// `ESC ] 7501 ; ? ESC \`, where `?` asks the terminal whether it
    /// supports the protocol.
    pub const QUERY: &[u8] = b"\x1b]7501;?\x1b\\";

    /// Feature-detection reply.
    ///
    /// `ESC ] 7501 ; ? : states=… : kinds=… ESC \`. vtty supports exactly the
    /// five states and three kinds the protocol defines, so the reply lists
    /// them.
    pub const DETECTION_REPLY: &[u8] =
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

    /// Whether `params` are the feature-detection query (`["7501", "?"]`).
    #[must_use]
    pub const fn is_query(params: &[&[u8]]) -> bool {
        matches!(params, [first, second] if matches!(*first, OSC_NUM) && matches!(*second, b"?"))
    }

    /// Parses an `OSC 7501` report body (the `key=value` pairs).
    ///
    /// Returns `None` when the report is invalid: a missing or unparsable
    /// `state`, a malformed `id`, a size limit exceeded, bad base64, or control
    /// chars in a decoded `msg` or `title`.
    #[must_use]
    pub fn parse(payload: &[u8]) -> Option<Self> {
        if payload.len() > MAX_SEQUENCE {
            return None;
        }
        let mut state = None;
        let mut id = None;
        let mut kind = None;
        let mut progress = None;
        let mut app = None;
        let mut title = None;
        let mut msg = None;

        // Malformed pairs are skipped (`split_pair` → `None`); a hard error in
        // a recognized field (`?`/`return None`) discards the whole report.
        for (key, value) in payload.split(|&b| b == b':').filter_map(split_pair) {
            match key {
                b"state" => state = StatusState::parse(value),
                b"id" => id = Some(parse_id(value)?),
                b"kind" => kind = StatusKind::parse(value),
                b"progress" => progress = parse_progress(value),
                b"app" => {
                    if value.is_empty() || value.iter().any(|&b| !is_ident_byte(b)) {
                        app = None; // outside the character set: treated as absent
                    } else if value.len() > MAX_APP {
                        return None; // limit exceeded
                    } else {
                        app = CompactString::from_utf8(value).ok();
                    }
                }
                b"title" => {
                    title = Some(parse_text(value, MAX_TITLE_ENCODED, MAX_TITLE_DECODED)?);
                }
                b"msg" => {
                    msg = Some(parse_text(value, MAX_MSG_ENCODED, MAX_MSG_DECODED)?);
                }
                _ => {} // unknown key
            }
        }

        let state = state?;
        let kind = kind.filter(|_| carries_kind(state));
        let progress = progress.filter(|_| carries_progress(state));

        Some(Self {
            state,
            id,
            kind,
            progress,
            app,
            title,
            msg,
        })
    }

    /// Parses a report from an OSC dispatch's params (`params[0] == "7501"`).
    #[must_use]
    pub fn from_osc_params(params: &[&[u8]]) -> Option<Self> {
        match *params.first()? {
            OSC_NUM if let Some(payload) = params.get(1) => Self::parse(payload),
            _ => None,
        }
    }

    /// The full `OSC 7501 ; pairs ST` sequence.
    #[must_use]
    pub fn to_osc(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_osc(&mut out);
        out
    }

    /// Appends the full `OSC 7501 ; pairs ST` sequence to `out`.
    pub fn write_osc(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(SEQ_OSC);
        out.extend_from_slice(OSC_NUM);
        out.push(b';'); // OSC parameter separator
        push_field(out, b"state", self.state.as_bytes());
        push_opt_field(out, b"id", self.id.as_ref().map(CompactString::as_bytes));
        push_opt_field(
            out,
            b"kind",
            self.kind
                .filter(|_| carries_kind(self.state))
                .map(StatusKind::as_bytes),
        );
        if let Some(progress) = self.progress.filter(|_| carries_progress(self.state)) {
            let mut buf = [0_u8; 3];
            push_field(out, b"progress", write_decimal(progress, &mut buf));
        }
        push_opt_field(out, b"app", self.app.as_ref().map(CompactString::as_bytes));
        push_base64_field(out, b"title", self.title.as_ref());
        push_base64_field(out, b"msg", self.msg.as_ref());
        out.extend_from_slice(SEQ_ST);
    }
}

/// Whether `state` carries a `kind` field, which only `blocked` does.
const fn carries_kind(state: StatusState) -> bool {
    matches!(state, StatusState::Blocked)
}

/// Whether `state` carries a `progress` field, which `working` and `blocked` do.
const fn carries_progress(state: StatusState) -> bool {
    matches!(state, StatusState::Working | StatusState::Blocked)
}

/// Whether `c` is a control character.
///
/// C0 (`U+0000..=U+001F`), DEL (`U+007F`), or C1 (`U+0080..=U+009F`).
const fn is_control_char(c: char) -> bool {
    matches!(c as u32, 0x00..=0x1f | 0x7f..=0x9f)
}

/// A byte allowed in an `app` or `id` segment (`[A-Za-z0-9_.+-]`).
const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-')
}

/// A byte allowed in a `value` (`[A-Za-z0-9_.,+/=-]`).
///
/// The ident set plus `,`/`/`/`=`.
const fn is_value_byte(b: u8) -> bool {
    is_ident_byte(b) || matches!(b, b',' | b'/' | b'=')
}

/// Splits a `key=value` pair at the first `=`; `None` for a malformed pair.
fn split_pair(pair: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut kv = pair.splitn(2, |&b| b == b'=');
    let key = kv.next()?;
    let value = kv.next()?;
    if key.is_empty() || key.len() > MAX_KEY {
        return None;
    }
    if key.iter().any(|b| !b.is_ascii_lowercase()) {
        return None;
    }
    if value.iter().any(|&b| !is_value_byte(b)) {
        return None;
    }
    Some((key, value))
}

/// Parses a decimal `progress` value in `0..=100`.
fn parse_progress(value: &[u8]) -> Option<u8> {
    if value.is_empty() || value.len() > 3 || value.iter().any(|b| !b.is_ascii_digit()) {
        return None;
    }
    // `value` is all ASCII digits (guarded above), so parse the decimal directly
    // and let `checked_*` reject overflow like `parse::<u8>`.
    let n = value
        .iter()
        .try_fold(0_u8, |acc, &b| acc.checked_mul(10)?.checked_add(b - b'0'))?;
    (n <= 100).then_some(n)
}

/// Parses an `id` path (`a/b/c`), enforcing the length, segment and depth
/// limits.
fn parse_id(value: &[u8]) -> Option<CompactString> {
    if value.is_empty() || value.len() > MAX_ID {
        return None;
    }
    let depth = value.iter().filter(|&&b| b == b'/').count() + 1;
    if depth > MAX_ID_DEPTH {
        return None;
    }
    for segment in value.split(|&b| b == b'/') {
        if segment.is_empty() || segment.len() > MAX_ID_SEGMENT {
            return None;
        }
        if segment.iter().any(|&b| !is_ident_byte(b)) {
            return None;
        }
    }
    CompactString::from_utf8(value).ok()
}

/// Decodes a base64 `title`/`msg` value, enforcing the encoded/decoded limits
/// and rejecting control characters.
fn parse_text(value: &[u8], max_encoded: usize, max_decoded: usize) -> Option<CompactString> {
    if value.len() > max_encoded {
        return None;
    }
    // The protocol allows title/msg padding to be omitted.
    let decoded = Base64::decode(value)
        .or_else(|_| Base64Unpadded::decode(value))
        .ok()?;
    if decoded.len() > max_decoded {
        return None;
    }
    let text = CompactString::from_utf8(&decoded).ok()?;
    // Refuse control characters (C0, DEL, C1).
    if text.chars().any(is_control_char) {
        return None;
    }
    Some(text)
}

/// Append `:key=value` to `out`.
fn push_field(out: &mut Vec<u8>, key: &[u8], value: &[u8]) {
    out.push(b':');
    out.extend_from_slice(key);
    out.push(b'=');
    out.extend_from_slice(value);
}

/// Writes `n` (`0..=255`) as decimal into `buf`, returning the written digits.
#[inline]
fn write_decimal(n: u8, buf: &mut [u8; 3]) -> &[u8] {
    vtty_core::write_decimal(u32::from(n), buf)
}

/// Append `:key=value` when `value` is `Some`.
fn push_opt_field(out: &mut Vec<u8>, key: &[u8], value: Option<&[u8]>) {
    let Some(value) = value else {
        return;
    };
    push_field(out, key, value);
}

/// Append `:key=<base64>` when `value` is `Some`.
fn push_base64_field(out: &mut Vec<u8>, key: &[u8], value: Option<&CompactString>) {
    let Some(value) = value else {
        return;
    };
    push_field(out, key, Base64::encode(value.as_bytes()).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(payload: &[u8]) -> ProgramStatus {
        match ProgramStatus::parse(payload) {
            Some(status) => status,
            None => unreachable!("failed to parse"),
        }
    }

    #[test]
    fn parse_minimal() {
        let status = parsed(b"state=working");
        assert_eq!(status.state, StatusState::Working);
        assert_eq!(status.id, None);
        assert_eq!(status.kind, None);
        assert_eq!(status.progress, None);
        assert_eq!(status.app, None);
        assert_eq!(status.title, None);
        assert_eq!(status.msg, None);
    }

    #[test]
    fn parse_full() {
        let status = parsed(
            b"state=blocked:kind=permission:id=build/test:progress=40:app=terraform:title=SGVsbG8=:msg=QXBwcm92ZQ==",
        );
        assert_eq!(status.state, StatusState::Blocked);
        assert_eq!(status.kind, Some(StatusKind::Permission));
        assert_eq!(status.id.as_deref(), Some("build/test"));
        assert_eq!(status.progress, Some(40));
        assert_eq!(status.app.as_deref(), Some("terraform"));
        assert_eq!(status.title.as_deref(), Some("Hello"));
        assert_eq!(status.msg.as_deref(), Some("Approve"));
    }

    #[test]
    fn parse_msg_accepts_unpadded() {
        let status = parsed(b"state=done:msg=QXBwcm92ZQ");
        assert_eq!(status.msg.as_deref(), Some("Approve"));
    }

    #[test]
    fn parse_requires_state() {
        assert_eq!(ProgramStatus::parse(b"app=brew"), None);
    }

    #[test]
    fn parse_invalid_state() {
        assert_eq!(ProgramStatus::parse(b"state=bogus"), None);
    }

    #[test]
    fn parse_skips_malformed_and_unknown() {
        let status = parsed(b"state=idle:=bad:unknown=1:app=brew");
        assert_eq!(status.state, StatusState::Idle);
        assert_eq!(status.app.as_deref(), Some("brew"));
    }

    #[test]
    fn parse_repeated_key_last_wins() {
        let status = parsed(b"state=working:state=done");
        assert_eq!(status.state, StatusState::Done);
    }

    #[test]
    fn parse_kind_ignored_without_blocked() {
        let status = parsed(b"state=working:kind=auth");
        assert_eq!(status.kind, None);
    }

    #[test]
    fn parse_progress_out_of_range() {
        let status = parsed(b"state=working:progress=101");
        assert_eq!(status.progress, None);
    }

    #[test]
    fn parse_id_invalid_discards_report() {
        assert_eq!(ProgramStatus::parse(b"state=working:id=a//b"), None);
    }

    #[test]
    fn parse_app_invalid_charset_absent() {
        let status = parsed(b"state=idle:app=foo/bar");
        assert_eq!(status.app, None);
    }

    #[test]
    fn parse_msg_control_char_discards_report() {
        // "a\nb" contains a control character.
        let msg = Base64::encode(b"a\nb");
        let mut payload = Vec::from(b"state=done:msg=".as_slice());
        payload.extend_from_slice(msg.as_bytes());
        assert_eq!(ProgramStatus::parse(&payload), None);
    }

    #[test]
    fn split_pair_valid() {
        assert_eq!(
            split_pair(b"state=idle"),
            Some((&b"state"[..], &b"idle"[..]))
        );
        // `=` in the value (base64 padding) stays in the value.
        assert_eq!(split_pair(b"msg=Zm9v="), Some((&b"msg"[..], &b"Zm9v="[..])));
    }

    #[test]
    fn split_pair_invalid() {
        assert_eq!(split_pair(b"no_equals"), None);
        assert_eq!(split_pair(b"=value"), None); // empty key
        assert_eq!(split_pair(b"State=idle"), None); // non-lowercase key
        assert_eq!(split_pair(b"key=va lue"), None); // space is not a value byte
    }

    #[test]
    fn parse_enforces_limits() {
        // Payload over the sequence limit.
        assert_eq!(ProgramStatus::parse(&[b'x'; 4097]), None);
        // App over the length limit.
        let mut payload = Vec::from(b"state=idle:app=".as_slice());
        payload.extend_from_slice(&[b'a'; 33]);
        assert_eq!(ProgramStatus::parse(&payload), None);
        // Non-digit progress is treated as absent, not fatal.
        assert_eq!(parsed(b"state=working:progress=abc").progress, None);
        // Id over the length limit.
        let mut payload = Vec::from(b"state=working:id=".as_slice());
        payload.extend_from_slice(&[b'a'; 129]);
        assert_eq!(ProgramStatus::parse(&payload), None);
        // Id over the depth limit (9 segments).
        assert_eq!(
            ProgramStatus::parse(b"state=working:id=a/b/c/d/e/f/g/h/i"),
            None
        );
        // Id segment with a non-ident byte.
        assert_eq!(ProgramStatus::parse(b"state=working:id=a,b"), None);
        // Title over the encoded length limit.
        let mut payload = Vec::from(b"state=done:title=".as_slice());
        payload.extend_from_slice(&[b'A'; 257]);
        assert_eq!(ProgramStatus::parse(&payload), None);
        // Msg decodes over the decoded length limit.
        let msg = Base64::encode(&[0_u8; 2049]);
        let mut payload = Vec::from(b"state=done:msg=".as_slice());
        payload.extend_from_slice(msg.as_bytes());
        assert_eq!(ProgramStatus::parse(&payload), None);
    }

    struct NoopSink;

    impl Perform for NoopSink {}

    impl PerformProgramStatus for NoopSink {}

    #[test]
    fn program_status_default_is_noop() {
        let mut sink = NoopSink;
        sink.program_status(ProgramStatus::default());
    }

    #[test]
    fn control_classification() {
        assert!(is_control_char('\0'));
        assert!(is_control_char('\u{1f}'));
        assert!(is_control_char('\u{7f}'));
        assert!(is_control_char('\u{80}'));
        assert!(is_control_char('\u{9f}'));
        assert!(!is_control_char('a'));
        assert!(!is_control_char('\u{a0}'));
    }

    #[test]
    fn progress_writes_three_digit_maximum() {
        let mut buf = [0_u8; 3];
        assert_eq!(write_decimal(0, &mut buf), b"0");
        assert_eq!(write_decimal(40, &mut buf), b"40");
        assert_eq!(write_decimal(255, &mut buf), b"255");
    }

    #[test]
    fn from_osc_params() {
        let params: &[&[u8]] = &[b"7501", b"state=idle"];
        assert_eq!(
            ProgramStatus::from_osc_params(params),
            Some(ProgramStatus::default())
        );
        let bad: &[&[u8]] = &[b"9999", b"state=idle"];
        assert_eq!(ProgramStatus::from_osc_params(bad), None);
    }

    #[test]
    fn detection_query_and_reply() {
        assert!(ProgramStatus::is_query(&[b"7501", b"?"]));
        assert!(!ProgramStatus::is_query(&[b"7501", b"state=working"]));
        assert!(!ProgramStatus::is_query(&[b"0", b"?"]));
        assert_eq!(
            ProgramStatus::DETECTION_REPLY,
            b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
        );
    }

    #[test]
    fn write_osc_roundtrip() {
        let status = ProgramStatus {
            state: StatusState::Working,
            id: Some(CompactString::from("build/test")),
            kind: None,
            progress: Some(40),
            app: Some(CompactString::from("terraform")),
            title: Some(CompactString::from("US East")),
            msg: Some(CompactString::from("Deploying v2")),
        };
        let osc = status.to_osc();
        assert!(osc.starts_with(b"\x1b]7501;"));
        assert!(osc.ends_with(b"\x1b\\"));
        // Body is between the 7-byte prefix and the 2-byte ST.
        let body = &osc[7..osc.len() - 2];
        assert_eq!(parsed(body), status);
    }

    struct StatusSink {
        status: Option<ProgramStatus>,
    }

    impl Perform for StatusSink {}

    impl PerformProgramStatus for StatusSink {
        fn program_status(&mut self, status: ProgramStatus) {
            self.status = Some(status);
        }
    }

    #[test]
    fn route_osc_7501() {
        let mut sink = StatusSink { status: None };
        let params: &[&[u8]] = &[b"7501", b"state=working:app=brew"];
        assert!(sink.route_osc_7501(params));
        let status = match sink.status {
            Some(status) => status,
            None => unreachable!("expected a routed status"),
        };
        assert_eq!(status.state, StatusState::Working);
        assert_eq!(status.app.as_deref(), Some("brew"));

        // A non-7501 OSC is not routed.
        let mut sink = StatusSink { status: None };
        let params: &[&[u8]] = &[b"0", b"title"];
        assert!(!sink.route_osc_7501(params));
        assert_eq!(sink.status, None);
    }

    /// The report body an OSC dispatch hands to [`ProgramStatus::parse`]:
    /// `to_osc` writes `ESC ] 7501 ;` then the `:`-separated fields, and the
    /// trailing `ESC \` is the string terminator.
    fn routed_payload(status: &ProgramStatus) -> Vec<u8> {
        let seq = status.to_osc();
        let body = &seq[8..seq.len() - 2];
        let routed = ProgramStatus::from_osc_params(&[b"7501".as_slice(), body]);
        assert!(routed.is_some(), "the written sequence routes back in");
        body.to_vec()
    }

    #[test]
    fn fields_the_state_does_not_carry_are_dropped_by_both_ends() {
        // A hand-built report may set a field its state cannot carry; writing
        // must omit it, or the same bytes would parse back to a different value.
        let built = ProgramStatus {
            state: StatusState::Working,
            kind: Some(StatusKind::Auth),
            progress: Some(50),
            ..ProgramStatus::default()
        };
        let body = routed_payload(&built);
        assert!(
            !body.windows(5).any(|w| w == b"kind="),
            "kind belongs to blocked only"
        );
        let Some(parsed) = ProgramStatus::parse(&body) else {
            unreachable!("the written sequence is a valid report");
        };
        assert_eq!(parsed.kind, None);
        assert_eq!(parsed.progress, Some(50));

        // `progress` is dropped for a state that does not carry it, both ways.
        let idle = ProgramStatus {
            state: StatusState::Idle,
            progress: Some(10),
            ..ProgramStatus::default()
        };
        let body = routed_payload(&idle);
        assert!(!body.windows(9).any(|w| w == b"progress="));
        assert_eq!(
            ProgramStatus::parse(&body),
            Some(ProgramStatus {
                state: StatusState::Idle,
                ..ProgramStatus::default()
            })
        );
    }
}
