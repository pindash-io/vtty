//! Shared helpers for the differential fuzz targets.
//!
//! The harness is internal test infrastructure (`publish = false`), not a
//! documented public API.
#![allow(
    missing_docs,
    missing_debug_implementations,
    reason = "fuzz harness is internal test infrastructure, not a documented API"
)]

pub use vtty::Event;

/// Records vte's `Perform` callbacks into `vtty::Event`.
pub struct VteRec {
    pub acts: Vec<Event>,
}

impl vte::Perform for VteRec {
    fn print(&mut self, c: char) {
        self.acts.push(Event::Print(c));
    }
    fn execute(&mut self, b: u8) {
        self.acts.push(Event::Execute(b));
    }
    fn csi_dispatch(&mut self, params: &vte::Params, int: &[u8], _ignore: bool, f: char) {
        let flat: smallvec::SmallVec<i32, 8> = params.iter().flatten().map(|&v| v as i32).collect();
        self.acts.push(Event::CsiDispatch {
            params: flat,
            sep: 0,
            intermediates: int.iter().copied().collect(),
            final_byte: f as u8,
        });
    }
    fn esc_dispatch(&mut self, int: &[u8], _ignore: bool, b: u8) {
        self.acts.push(Event::EscDispatch {
            intermediates: int.iter().copied().collect(),
            byte: b,
        });
    }
    fn hook(&mut self, params: &vte::Params, int: &[u8], _ignore: bool, f: char) {
        let flat: smallvec::SmallVec<i32, 8> = params.iter().flatten().map(|&v| v as i32).collect();
        self.acts.push(Event::DcsHook {
            params: flat,
            intermediates: int.iter().copied().collect(),
            final_byte: f as u8,
        });
    }
    fn put(&mut self, b: u8) {
        self.acts.push(Event::DcsPut(b));
    }
    fn unhook(&mut self) {
        self.acts.push(Event::DcsUnhook);
    }
    fn osc_dispatch(&mut self, params: &[&[u8]], bell: bool) {
        self.acts.push(Event::OscDispatch {
            params: params.iter().map(|p| p.to_vec()).collect(),
            bell_terminated: bell,
        });
    }
}

/// Runs vte, mapping its `Perform` callbacks to `vtty::Event`.
pub fn run_vte(bytes: &[u8]) -> Vec<Event> {
    let mut rec = VteRec { acts: Vec::new() };
    let mut p = vte::Parser::new();
    p.advance(&mut rec, bytes);
    rec.acts
}

/// Runs vtty (scalar path) and normalizes to the vte-family convention.
pub fn run_vtty(bytes: &[u8]) -> Vec<Event> {
    run_vtty_parser(vtty::Parser::new(), bytes)
}

/// Runs vtty (SIMD path) and normalizes to the vte-family convention.
pub fn run_vtty_simd(bytes: &[u8]) -> Vec<Event> {
    run_vtty_parser(vtty::Parser::new(), bytes)
}

/// Normalizes vtty's representation to the vte-family convention:
/// - bulk `PrintBytes` runs expand to per-byte `Print`;
/// - the colon-separator `sep` bitfield zeroes (vte can't express it);
/// - the `-1` empty-colon and `-2` empty-semicolon sentinels become 0
///   (vte uses 0 for an empty param);
/// - a param-less CSI/DCS dispatches `[]` in vtty but `[0]` in vte.
fn run_vtty_parser(mut p: vtty::Parser, bytes: &[u8]) -> Vec<Event> {
    let events = p.parse_events(bytes);
    let mut out = Vec::with_capacity(events.len());
    for mut e in events {
        // Params first: normalize the empty sentinels and the empty
        // param list.
        match &mut e {
            Event::CsiDispatch { params, .. } | Event::DcsHook { params, .. } => {
                for p in params.iter_mut() {
                    if *p == -1 || *p == -2 {
                        *p = 0;
                    }
                }
                if params.is_empty() {
                    params.push(0);
                }
            }
            _ => {}
        }
        match e {
            Event::PrintBytes(s) => {
                for &b in &s {
                    out.push(Event::Print(b as char));
                }
            }
            Event::CsiDispatch {
                params,
                sep: _,
                intermediates,
                final_byte,
            } => out.push(Event::CsiDispatch {
                params,
                sep: 0,
                intermediates,
                final_byte,
            }),
            other => out.push(other),
        }
    }
    out
}

/// Whether `second` is a valid second byte for a constrained 3/4-byte `lead`
/// (mirrors `vtty`'s `utf8_second_byte_valid`).
fn utf8_second_byte_valid(lead: u8, second: u8) -> bool {
    match lead {
        0xe0 => (0xa0..=0xbf).contains(&second),
        0xed => (0x80..=0x9f).contains(&second),
        0xf0 => (0x90..=0xbf).contains(&second),
        0xf4 => (0x80..=0x8f).contains(&second),
        _ => true,
    }
}

/// Known, intentional divergences between vtty and the vte-family parsers.
/// Returns true when `data` triggers one, so the fuzzer skips it:
///
/// - `0x7f` `DEL`: vtty executes it, vte prints it.
/// - Raw 8-bit C1: vtty follows DEC "anywhere"; vte drops it in sequences.
/// - `ESC X`/`ESC ^`/`ESC _` (`SOS`/`PM`/`APC`): vtty dispatches hook/put/unhook,
///   vte drops them.
///
/// UTF-8 is deliberately *not* filtered.
///
/// All three parsers share W3C maximal-subpart substitution (one U+FFFD per
/// invalid subpart; standalone C1 keeps `execute`).
pub fn has_known_divergence(data: &[u8]) -> bool {
    if data.contains(&0x7f) {
        return true;
    }
    has_c1_divergence(data)
}

/// rio-vt's SIMD decoder (C++ `simdutf`) reports the wrong error offset on
/// `x86_64` when a ground-state chunk is malformed, corrupting the decode.
/// vtty/vte decode it correctly, so `differential-rio` skips any malformed
/// ground-state UTF-8: a lone continuation, an invalid lead
/// (`0xc0`/`0xc1`/`0xf5..=0xff`), or a truncated/ill-formed sequence.
pub fn has_rio_utf8_simd_divergence(data: &[u8]) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Ground,
        Escape,
        EscapeIntermediate,
        Csi,
        Dcs,
        Osc,
        DcsPassthrough,
    }

    let mut mode = Mode::Ground;
    let mut pending = 0_u8; // expected UTF-8 continuation bytes (ground only)
    let mut check_second = false; // next continuation is a constrained 2nd byte
    let mut lead = 0_u8;

    for &b in data {
        match mode {
            Mode::Ground => {
                if b == 0x1b {
                    // ESC aborts an in-flight UTF-8 sequence, so a pending
                    // lead is a truncated sequence (simdutf TooShort path).
                    if pending > 0 {
                        return true;
                    }
                    pending = 0;
                    check_second = false;
                    mode = Mode::Escape;
                    continue;
                }
                if pending > 0 {
                    let valid = (0x80..=0xbf).contains(&b)
                        && !(check_second && !utf8_second_byte_valid(lead, b));
                    if valid {
                        pending -= 1;
                        check_second = false;
                        continue;
                    }
                    // Truncated / ill-formed sequence → simdutf error path.
                    return true;
                }
                match b {
                    // Lone continuation byte (no active sequence).
                    0x80..=0xbf => return true,
                    0xc2..=0xdf => {
                        pending = 1;
                        lead = b;
                    }
                    0xe0..=0xf4 => {
                        pending = if b < 0xf0 { 2 } else { 3 };
                        check_second = true;
                        lead = b;
                    }
                    // Overlong / out-of-range lead byte.
                    0xc0 | 0xc1 | 0xf5..=0xff => return true,
                    _ => {}
                }
            }
            Mode::Escape => match b {
                0x1b => {}
                0x18 | 0x1a => mode = Mode::Ground,
                0x20..=0x2f => mode = Mode::EscapeIntermediate,
                b'[' => mode = Mode::Csi,
                b'P' => mode = Mode::Dcs,
                b']' => mode = Mode::Osc,
                // SOS/PM/APC payload runs to ST; not ground-state UTF-8.
                b'X' | b'^' | b'_' => mode = Mode::DcsPassthrough,
                0x30..=0x7e => mode = Mode::Ground,
                _ => {}
            },
            // After an ESC intermediate every `0x30..=0x7e` is an ESC final, so
            // `ESC SP ]` is an EscDispatch, not OSC.
            Mode::EscapeIntermediate => match b {
                0x1b => mode = Mode::Escape,
                0x18 | 0x1a => mode = Mode::Ground,
                0x20..=0x2f => mode = Mode::EscapeIntermediate,
                0x30..=0x7e => mode = Mode::Ground,
                _ => mode = Mode::EscapeIntermediate,
            },
            Mode::Csi => match b {
                0x1b => mode = Mode::Escape,
                0x18 | 0x1a => mode = Mode::Ground,
                0x40..=0x7e => mode = Mode::Ground, // CSI final
                _ => {}
            },
            Mode::Dcs => match b {
                0x1b => mode = Mode::Escape,
                0x18 | 0x1a => mode = Mode::Ground,
                0x40..=0x7e => mode = Mode::DcsPassthrough, // DCS hook
                _ => {}
            },
            Mode::Osc => match b {
                0x1b => mode = Mode::Escape,
                0x07 | 0x18 | 0x1a | 0x9c => mode = Mode::Ground,
                _ => {}
            },
            Mode::DcsPassthrough => match b {
                0x1b => mode = Mode::Escape,
                0x18 | 0x1a | 0x9c => mode = Mode::Ground,
                _ => {}
            },
        }
    }
    // A truncated sequence at the very end of the buffer also reaches
    // simdutf's TooShort error path.
    pending > 0
}

/// Some parsers cap escape-sequence intermediates at more than vtty's two
/// (rio-vt uses four). Returns true when an escape sequence collects more
/// than `limit` intermediate/private-marker bytes before its final byte.
pub fn has_intermediate_overflow(data: &[u8], limit: u8) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum S {
        Ground,
        Escape,
        CsiDcs,
        Other,
    }

    let mut s = S::Ground;
    let mut count = 0_u8;
    for &b in data {
        match s {
            S::Ground => {
                if b == 0x1b {
                    s = S::Escape;
                    count = 0;
                }
            }
            S::Escape => match b {
                0x1b => count = 0,
                0x20..=0x2f => {
                    count += 1;
                    if count > limit {
                        return true;
                    }
                }
                b'[' | b'P' => {
                    s = S::CsiDcs;
                    count = 0;
                }
                b']' | b'X' | b'^' | b'_' => s = S::Other,
                0x30..=0x7e => s = S::Ground, // ESC final
                0x18 | 0x1a => s = S::Ground,
                _ => {}
            },
            S::CsiDcs => match b {
                0x1b => {
                    s = S::Escape;
                    count = 0;
                }
                0x20..=0x2f | 0x3c..=0x3f => {
                    count += 1;
                    if count > limit {
                        return true;
                    }
                }
                0x40..=0x7e => s = S::Other, // CSI final / DCS hook
                0x18 | 0x1a => s = S::Ground,
                _ => {}
            },
            S::Other => match b {
                0x1b => {
                    s = S::Escape;
                    count = 0;
                }
                0x07 | 0x9c | 0x18 | 0x1a => s = S::Ground,
                _ => {}
            },
        }
    }
    false
}

/// rio-vt keeps the payload of some OSC commands verbatim (semicolons stay in
/// the final param) where vte/vtty split every `;`. Returns true when an OSC
/// sequence in `data` hits that divergence.
pub fn has_osc_verbatim_divergence(data: &[u8]) -> bool {
    #[derive(PartialEq)]
    enum S {
        Ground,
        Osc,
    }

    fn rio_osc_verbatim(num_params: usize, params: &[Vec<u8>; 2]) -> bool {
        match num_params {
            1 => params[0] == b"0" || params[0] == b"2" || params[0] == b"7",
            2 => {
                if params[0] == b"8" {
                    true
                } else if params[0] == b"9" {
                    params[1] != b"4"
                } else {
                    false
                }
            }
            3 => params[0] == b"777" && params[1] == b"notify",
            _ => false,
        }
    }

    /// Bytes that leave rio-vt in the Escape state after `ESC`.
    ///
    /// The executed C0 controls, the ignored `DEL`, high bytes (the C1 subset
    /// is already filtered upstream), and a nested `ESC`. After any run of
    /// these, a `]` still introduces an OSC sequence (`ESC <C0>... ]`); an
    /// intermediate or final byte does not.
    fn stays_in_escape(b: u8) -> bool {
        matches!(
            b,
            0x00..=0x17 | 0x19 | 0x1c..=0x1f | 0x7f | 0x80..=0xff | 0x1b
        )
    }

    let mut s = S::Ground;
    let mut num_params = 0_usize;
    let mut current = Vec::<u8>::new();
    let mut params: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        match s {
            S::Ground => {
                if b == 0x1b {
                    // `ESC <intermediate> ]` is an escape final, not OSC.
                    let mut j = i + 1;
                    while data.get(j).is_some_and(|&c| stays_in_escape(c)) {
                        j += 1;
                    }
                    if data.get(j) == Some(&b']') {
                        s = S::Osc;
                        num_params = 0;
                        current.clear();
                        params = [Vec::new(), Vec::new()];
                        i = j + 1;
                    } else {
                        i += 1;
                    }
                } else if b == 0x9d {
                    s = S::Osc;
                    num_params = 0;
                    current.clear();
                    params = [Vec::new(), Vec::new()];
                    i += 1;
                } else {
                    i += 1;
                }
            }
            S::Osc => match b {
                0x3b => {
                    if rio_osc_verbatim(num_params, &params) {
                        return true;
                    }
                    match num_params {
                        0 => params[0] = current.clone(),
                        1 => params[1] = current.clone(),
                        _ => {}
                    }
                    num_params += 1;
                    current.clear();
                    i += 1;
                }
                0x07 | 0x9c | 0x18 | 0x1a => {
                    s = S::Ground;
                    i += 1;
                }
                0x1b => {
                    // ESC ends the OSC and starts the next: reprocess from Ground.
                    s = S::Ground;
                }
                0x00..=0x06 | 0x08..=0x17 | 0x19 | 0x1c..=0x1f => {
                    // rio-vt ignores these C0 bytes in OSC; don't accumulate.
                    i += 1;
                }
                _ => {
                    current.push(b);
                    i += 1;
                }
            },
        }
    }
    false
}

fn has_c1_divergence(data: &[u8]) -> bool {
    const INTRODUCERS: [u8; 7] = [0x90, 0x98, 0x9b, 0x9c, 0x9d, 0x9e, 0x9f];

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Ground,
        Escape,
        EscapeIntermediate,
        Csi,
        Dcs,
        Osc,
        DcsPassthrough,
    }

    let mut mode = Mode::Ground;
    let mut pending = 0_u8; // expected UTF-8 continuation bytes (ground only)
    let mut check_second = false; // next continuation is a constrained 2nd byte
    let mut lead = 0_u8;

    for &b in data {
        match mode {
            Mode::Ground => {
                if b == 0x1b {
                    // Leaving ground aborts any in-flight UTF-8 sequence.
                    pending = 0;
                    check_second = false;
                    mode = Mode::Escape;
                    continue;
                }
                // A raw C1 introducer (not a UTF-8 continuation) diverges.
                if pending > 0 {
                    let valid = (0x80..=0xbf).contains(&b)
                        && !(check_second && !utf8_second_byte_valid(lead, b));
                    if valid {
                        pending -= 1;
                        check_second = false;
                        continue;
                    }
                    // Broken sequence → reprocess `b` below as a fresh byte.
                    pending = 0;
                    check_second = false;
                }
                if INTRODUCERS.contains(&b) {
                    return true;
                }
                match b {
                    0xc2..=0xdf => {
                        pending = 1;
                        lead = b;
                    }
                    0xe0..=0xf4 => {
                        pending = if b < 0xf0 { 2 } else { 3 };
                        check_second = true;
                        lead = b;
                    }
                    _ => {}
                }
            }
            Mode::Escape => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => {}
                    0x18 | 0x1a => mode = Mode::Ground,
                    0x20..=0x2f => mode = Mode::EscapeIntermediate,
                    b'[' => mode = Mode::Csi,
                    b'P' => mode = Mode::Dcs,
                    b']' => mode = Mode::Osc,
                    // SOS/PM/APC introducers: vtty dispatches hook/put/unhook
                    // (kitty graphics), vte drops them.
                    b'X' | b'^' | b'_' => return true,
                    0x30..=0x7e => mode = Mode::Ground,
                    _ => {}
                }
            }
            Mode::EscapeIntermediate => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => mode = Mode::Escape,
                    0x18 | 0x1a => mode = Mode::Ground,
                    0x20..=0x2f => mode = Mode::EscapeIntermediate,
                    0x30..=0x7e => mode = Mode::Ground,
                    _ => mode = Mode::EscapeIntermediate,
                }
            }
            Mode::Csi => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => mode = Mode::Escape,
                    0x18 | 0x1a => mode = Mode::Ground,
                    0x40..=0x7e => mode = Mode::Ground, // CSI final
                    _ => {}
                }
            }
            Mode::Dcs => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => mode = Mode::Escape,
                    0x18 | 0x1a => mode = Mode::Ground,
                    0x40..=0x7e => mode = Mode::DcsPassthrough, // DCS hook
                    _ => {}
                }
            }
            Mode::Osc => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => mode = Mode::Escape,
                    0x07 | 0x18 | 0x1a | 0x9c => mode = Mode::Ground,
                    _ => {}
                }
            }
            Mode::DcsPassthrough => {
                if (0x80..=0x9f).contains(&b) {
                    return true;
                }
                match b {
                    0x1b => mode = Mode::Escape,
                    // BEL is a payload byte here (not a terminator).
                    0x18 | 0x1a | 0x9c => mode = Mode::Ground,
                    _ => {}
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{
        has_c1_divergence, has_intermediate_overflow, has_known_divergence,
        has_osc_verbatim_divergence, has_rio_utf8_simd_divergence, run_vte, run_vtty,
    };

    #[test]
    fn differential_normalization_matches_vte() {
        // The CI fuzz crash: bulk print runs plus a UTF-8 check mark must
        // expand to per-byte `Print`, matching vte.
        let data: &[u8] = &[
            36, 32, 108, 115, 32, 45, 108, 97, 13, 10, 116, 111, 116, 97, 108, 32, 48, 13, 10, 27,
            91, 49, 59, 51, 50, 109, 100, 111, 110, 101, 27, 91, 48, 109, 32, 226, 156, 147, 32,
            13, 10, 36, 32, 101, 120, 105, 116, 13, 10,
        ];
        assert_eq!(run_vtty(data), run_vte(data));

        // Colon-separated params must zero the `sep` bitfield.
        assert_eq!(run_vtty(b"\x1b[4:2m"), run_vte(b"\x1b[4:2m"));
        assert_eq!(
            run_vtty(b"\x1b[38:2::255:0:0m"),
            run_vte(b"\x1b[38:2::255:0:0m")
        );

        // Empty params before `;` use the -2 sentinel; normalize to 0.
        assert_eq!(run_vtty(b"\x1b[;m"), run_vte(b"\x1b[;m"));
        assert_eq!(run_vtty(b"\x1b[;;m"), run_vte(b"\x1b[;;m"));

        // An ignored CSI (middle intermediate) must not leak its collected
        // intermediates into the next sequence's dispatch.
        let data: &[u8] = &[
            27, 40, 66, 27, 41, 48, 27, 35, 56, 27, 91, 63, 49, 104, 27, 177, 177, 177, 177, 177,
            122, 177, 177, 177, 177, 62, 27, 91, 50, 59, 181, 72, 27, 91, 63, 50, 53, 108, 27, 91,
            63, 41, 53, 104, 27, 91, 49, 59, 49, 72, 27, 91, 74, 27, 91, 75,
        ];
        assert_eq!(run_vtty(data), run_vte(data));
    }

    #[test]
    fn valid_utf8_is_not_flagged() {
        // "a日b", all well-formed.
        assert!(!has_rio_utf8_simd_divergence(b"a\xe6\x97\xa5b"));
        // Emoji + combining mark.
        assert!(!has_rio_utf8_simd_divergence("🚀✨e\u{301}".as_bytes()));
    }

    #[test]
    fn lone_continuation_is_flagged() {
        // "a日" then a lone 0xB8 continuation byte.
        assert!(has_rio_utf8_simd_divergence(b"a\xe6\x97\xa5\xb8b"));
        // A run of lone continuation bytes.
        assert!(has_rio_utf8_simd_divergence(b"\xb8\xb8\xb8"));
    }

    #[test]
    fn truncated_sequence_is_flagged() {
        // "a" then F0 AC (truncated 4-byte lead).
        assert!(has_rio_utf8_simd_divergence(b"a\xf0\xac\xe8\xaa\x9e"));
    }

    #[test]
    fn invalid_lead_is_flagged() {
        assert!(has_rio_utf8_simd_divergence(b"a\xc0\xaf"));
        assert!(has_rio_utf8_simd_divergence(b"a\xf5\x80\x80\x80"));
    }

    #[test]
    fn esc_aborts_truncated_sequence() {
        // A 3-byte lead immediately followed by ESC is truncated.
        assert!(has_rio_utf8_simd_divergence(b"a\xe6\x1b[200l"));
        // A complete sequence before ESC is NOT truncated.
        assert!(!has_rio_utf8_simd_divergence(b"a\xe6\x97\xa5\x1b"));
    }

    #[test]
    fn trailing_truncated_sequence() {
        // Input ending mid-sequence is truncated (simdutf TooShort).
        assert!(has_rio_utf8_simd_divergence(b"a\xe6\x9c"));
        assert!(has_rio_utf8_simd_divergence(b"\xf0\x9f\x92"));
    }

    #[test]
    fn escape_sequences_are_not_utf8() {
        // A CSI sequence containing 0xB8 in its params is NOT ground UTF-8.
        assert!(!has_rio_utf8_simd_divergence(b"\x1b[\xb8m"));
        // OSC payload bytes are not ground UTF-8 either.
        assert!(!has_rio_utf8_simd_divergence(b"\x1b]0;\xb8title\x07"));
    }

    #[test]
    fn esc_intermediate_final_returns_to_ground() {
        // `ESC SP ]` is an EscDispatch, so the bytes after it are ground UTF-8
        // again; the truncated `D5` lead must be flagged.
        assert!(has_rio_utf8_simd_divergence(b"\x1b\xc2\xc2 \x5d\xd5\x31"));
        // Without the `]` final, the escape sequence is still open: `D5 31`
        // are escape-payload/ignored bytes, not ground UTF-8.
        assert!(!has_rio_utf8_simd_divergence(b"\x1b\xc2\xc2 \xd5\x31"));
    }

    #[test]
    fn vte_adapter_handles_esc_dcs_osc() {
        // ESC dispatch.
        assert_eq!(run_vte(b"\x1b7").len(), 1);
        // DCS hook/put/unhook with a payload.
        assert!(run_vte(b"\x1bPqab\x1b\\").len() >= 2);
        // OSC dispatch (BEL-terminated).
        assert_eq!(run_vte(b"\x1b]0;title\x07").len(), 1);
    }

    #[test]
    fn known_divergence_flags_del_and_c1() {
        assert!(has_known_divergence(b"\x7f"));
        assert!(has_known_divergence(b"\x9b1m"));
        assert!(!has_known_divergence(b"abc"));
    }

    #[test]
    fn intermediate_overflow_detection() {
        assert!(has_intermediate_overflow(b"\x1b  !m", 1));
        assert!(!has_intermediate_overflow(b"\x1b m", 1));
        assert!(!has_intermediate_overflow(b"abc", 1));
    }

    #[test]
    fn osc_verbatim_divergence_detection() {
        // OSC 0 title payload keeps `;` in rio-vt; vtty splits it.
        assert!(has_osc_verbatim_divergence(b"\x1b]0;a;b\x07"));
        assert!(has_osc_verbatim_divergence(b"\x1b]0;;\x07"));
        // OSC 52 clipboard splits every param in both parsers.
        assert!(!has_osc_verbatim_divergence(b"\x1b]52;c;base64\x07"));
        // OSC 8 URI payload keeps `;` after the second param in rio-vt.
        assert!(has_osc_verbatim_divergence(b"\x1b]8;;http://x;y\x1b\\"));
        // A back-to-back `ESC ] ... ESC ] ...` must not lose the second OSC
        // when the first is terminated by ESC.
        assert!(has_osc_verbatim_divergence(
            b"\x1b]52;c;Q\x1b]0;win;title\x07"
        ));
        assert!(!has_osc_verbatim_divergence(b"\x1b]52;c;Q\x1b]0;title\x07"));
        // `ESC` followed by executed C0 controls still introduces OSC; the
        // `]` need not be immediately after `ESC`.
        assert!(has_osc_verbatim_divergence(
            b"\x1b\x11\x00\x00]0;win;title\x07"
        ));
        // But an intermediate before `]` makes it an escape final, not OSC.
        assert!(!has_osc_verbatim_divergence(b"\x1b ]0;win;title\x07"));
        // No OSC at all.
        assert!(!has_osc_verbatim_divergence(b"abc"));
    }

    #[test]
    fn c1_divergence_in_sequences() {
        // Raw C1 CSI introducer in ground state.
        assert!(has_c1_divergence(b"\x9b"));
        // A C1 byte inside a CSI sequence.
        assert!(has_c1_divergence(b"\x1b[\x9b"));
        // Plain ASCII has no C1 divergence.
        assert!(!has_c1_divergence(b"abc"));
    }
}

#[cfg(test)]
mod dcs_repro {
    use super::{run_vte, run_vtty};

    /// The fuzz crash: `CAN` (0x18) inside a DCS passthrough must unhook the
    /// string, not be emitted as `DcsPut`.
    #[test]
    fn dcs_can_unhooks_not_puts() {
        let data: &[u8] = &[
            0x1b, 0x50, 0x71, 0x23, 0x30, 0x3b, 0x32, 0x3b, 0x31, 0x30, 0x30, 0x3b, 0x31, 0x30,
            0x30, 0x3b, 0x31, 0x30, 0x30, 0x24, 0xaf, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x30, 0x3a, 0x40, 0x41, 0x42, 0xd1, 0x32, 0x45, 0x46, 0xa7, 0xa7, 0xa7, 0xa7, 0xa7,
            0xa7, 0xa7, 0xa7, 0xa7, 0xa7, 0x27, 0xa7, 0xa7, 0xa7, 0xa7, 0xa7, 0xa7, 0x44, 0x45,
            0x46, 0x01, 0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x50, 0x24, 0x32, 0x3a,
            0x40, 0x41, 0x42, 0x43, 0x44, 0x49, 0x4a, 0x4b, 0x2b, 0x4c, 0x4d, 0x4e, 0x4f, 0x50,
            0x24, 0x34, 0x3a, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2d, 0x00, 0x00, 0x00,
            0x00, 0x00, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7,
            0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0x19, 0x18, 0x18, 0x18,
            0x18, 0x18, 0x18, 0x13, 0xe7, 0xe7, 0xec, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7, 0xe7,
            0x00, 0x65, 0x0d, 0x0a,
        ];
        assert_eq!(run_vtty(data), run_vte(data));
    }
}
