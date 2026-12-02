// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! VT input throughput across parsers.
//!
//! Vtty, vte, vt100, vtparse, rio-vt and fux-vt.
//!
//! Every parser feeds the same byte corpora into a counting sink, so this
//! measures parser + dispatch cost, not grid mutation. vt100 and fux-vt expose
//! no standalone parser, so their full screen emulators run as-is. Both vtty
//! paths are measured in one run: the `simd` feature is on and each parser
//! picks scalar or `Parser::with_simd` at runtime.
//!
//! `vt_input` and `vt_screen` use a 2 MiB working set (cache-resident, single
//! core). `vt_bandwidth` re-runs a subset with `VTTY_BENCH_BYTES` (default
//! 512 MiB) so the working set exceeds the last-level cache, and
//! `vt_parallel` shards that input across `VTTY_BENCH_THREADS` (default:
//! `available_parallelism()`) threads, the two knobs that separate memory
//! bandwidth from core scaling.

// The `criterion_group!` macro emits public functions; a benchmark binary has
// no public API to document.
#![allow(missing_docs, reason = "criterion_group! emits public fns in a bin")]

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

const COLS: u16 = 80;
const ROWS: u16 = 24;

/// Counting sink for vtty (only the hot paths overridden).
#[derive(Debug, Default)]
struct VttySink {
    printed: u64,
    csis: u64,
}

impl vtty::Perform for VttySink {
    fn print(&mut self, _c: char) {
        self.printed += 1;
    }

    fn print_bytes(&mut self, s: &[u8]) {
        self.printed += s.len() as u64;
    }

    fn print_codepoints(&mut self, codepoints: &[u32]) {
        self.printed += codepoints.len() as u64;
    }

    fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
        self.csis += 1;
    }
}

/// Counting sink for vte.
#[derive(Debug, Default)]
struct VteSink {
    printed: u64,
    csis: u64,
}

impl vte::Perform for VteSink {
    fn print(&mut self, _c: char) {
        self.printed += 1;
    }

    fn csi_dispatch(
        &mut self,
        _params: &vte::Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
        self.csis += 1;
    }
}

/// Counting actor for vtparse (full surface, no defaults).
#[derive(Debug, Default)]
struct VtparseSink {
    printed: u64,
    csis: u64,
}

impl vtparse::VTActor for VtparseSink {
    fn print(&mut self, _b: char) {
        self.printed += 1;
    }

    fn execute_c0_or_c1(&mut self, _control: u8) {}

    fn dcs_hook(
        &mut self,
        _mode: u8,
        _params: &[i64],
        _intermediates: &[u8],
        _ignored_excess_intermediates: bool,
    ) {
    }

    fn dcs_put(&mut self, _byte: u8) {}

    fn dcs_unhook(&mut self) {}

    fn esc_dispatch(
        &mut self,
        _params: &[i64],
        _intermediates: &[u8],
        _ignored_excess_intermediates: bool,
        _byte: u8,
    ) {
    }

    fn csi_dispatch(
        &mut self,
        _params: &[vtparse::CsiParam],
        _parameters_truncated: bool,
        _byte: u8,
    ) {
        self.csis += 1;
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]]) {}

    fn apc_dispatch(&mut self, _data: Vec<u8>) {}
}

/// Counting sink for rio-vt's standalone parser.
#[derive(Debug, Default)]
struct RioSink {
    printed: u64,
    csis: u64,
}

impl rio_vt::performer::parser::Perform for RioSink {
    fn print_codepoints(&mut self, codepoints: &[u32]) {
        self.printed += codepoints.len() as u64;
    }

    fn csi_dispatch(
        &mut self,
        _params: &rio_vt::performer::parser::Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
        self.csis += 1;
    }
}

/// Register one parser benchmark for one case.
macro_rules! bench_parser {
    ($group:expr, $parser:expr, $case:expr, $bytes:expr, $setup:expr, |$($arg:pat_param),*| $body:block) => {
        $group.bench_function(BenchmarkId::new($parser, $case), |b| {
            b.iter_batched(
                || $setup,
                |$($arg),*| $body,
                BatchSize::LargeInput,
            );
        });
    };
}

/// Plain ASCII line repeated to `total` bytes.
fn plain(total: usize) -> Vec<u8> {
    let line =
        "the quick brown fox jumps over the lazy dog 0123456789 lorem ipsum dolor sit amet\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// ASCII plus multibyte UTF-8 (CJK + emoji + combining marks).
fn utf8_mixed(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..40 {
        line += &format!("ascii{i} ");
        line += "日本語テキスト ";
        line += "🚀✨🎯 ";
        line += "e\u{301} ";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// 256-color pairs, truecolor bold, italic/underline toggles.
fn ansi_mixed(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..10 {
        line += &format!(
            "\x1b[38;5;{}m\x1b[48;5;{}mword{i}\x1b[0m ",
            (i * 37) % 256,
            (i * 53 + 8) % 256
        );
        line += &format!(
            "\x1b[1;38;2;{};{};{}mbold\x1b[0m ",
            (i * 31) % 256,
            (i * 67) % 256,
            (i * 13) % 256
        );
        line += if i % 2 == 1 {
            "\x1b[3mital\x1b[0m "
        } else {
            "\x1b[4munder\x1b[0m "
        };
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Two alternating styles; isolates SGR parse and dispatch cost.
fn ansi_two_styles(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0_u32..30 {
        line += if i.is_multiple_of(2) {
            "\x1b[31mword\x1b[0m "
        } else {
            "\x1b[44mword\x1b[0m "
        };
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Bare reset sequences between words; the state-machine floor.
fn ansi_bare_csi(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for _ in 0..30 {
        line += "\x1b[mword ";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Distinct truecolor fg+bg pair per cell.
fn truecolor_unique(total: usize) -> Vec<u8> {
    let mut out = String::new();
    let mut frame = 0_usize;
    while out.len() < total {
        for y in 0..ROWS as usize {
            out += &format!("\x1b[{};1H", y + 1);
            for x in 0..COLS as usize {
                let v = (x * 7 + y * 13 + frame * 31) % 253;
                let w = (x * 11 + y * 3 + frame * 17) % 251;
                out += &format!("\x1b[38;2;{v};{v};{v}m\x1b[48;2;{w};{w};{w}m\u{2580}");
            }
        }
        frame += 1;
    }
    out.into_bytes()
}

/// nvim-shaped SGR traffic (truecolor, attribute flags, colon undercurl).
fn sgr_nvim(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..30 {
        let r = (i * 37) % 256;
        let g = (i * 67) % 256;
        let b = (i * 13) % 256;
        // Bold keyword: attribute flag, then truecolor fg, then reset.
        line += &format!("\x1b[1m\x1b[38;2;{r};{g};{b}mfn\x1b[0m ");
        // String literal: truecolor fg + bg.
        let w = (i * 53 + 8) % 256;
        line += &format!("\x1b[38;2;{w};{w};{w}m\x1b[48;2;{b};{b};{b}m\"text{i}\"\x1b[0m ");
        // Underlined link: undercurl + underline color (colon, empty param).
        line += &format!("\x1b[4:3m\x1b[58:2::{r};{g};{b}mlink\x1b[0m ");
        // Plain run.
        line += "const v = ";
        line += &format!("{i}; ");
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Bracketed paste wrapping content with embedded SGR and control bytes.
fn bracketed_paste(total: usize) -> Vec<u8> {
    let mut line = String::new();
    line += "\x1b[200~";
    for i in 0..20 {
        line += &format!("pasted block {i}: ");
        line += "quoted 'text' and \"double\" quotes\t";
        line += "日本語 🚀 ";
        line += "\x1b[32mstyled\x1b[0m ";
        line += "\r\n";
    }
    line += "\x1b[201~";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// OSC title/clipboard/file payloads, BEL and ST terminated.
fn osc_heavy(total: usize) -> Vec<u8> {
    const B64: &str =
        "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVphYmNkZWZnaGlqa2xtbm9wcXJzdHV2d3h5ejAxMjM0NTY3ODk";
    let mut line = String::new();
    for i in 0..20 {
        line += &format!("\x1b]0;window {i}\x07");
        line += &format!("\x1b]52;c;{B64}\x1b\\");
        line += &format!("\x1b]1337;File=name={i};size=8:QUJDREVGR0g=\x07");
        line += "text ";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// DCS/Sixel payloads (hook/put/unhook over palette and raster data).
fn dcs_sixel(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..10 {
        line += "\x1bPq";
        line += &format!("#0;2;{i};{i};{i}");
        for row in 0..8 {
            line += &format!("${row}:@ABCDEFGHIJKLMNOP");
        }
        line += "\x1b\\";
        line += "sixel text ";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// Short lines and many newlines (C0 line-feed traffic).
fn scroll_storm(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0..100 {
        line += &format!("line {i}\r\n");
    }
    line.repeat(total / line.len() + 1).into_bytes()
}

/// A foreground color change before nearly every character.
fn sgr_churn(total: usize) -> Vec<u8> {
    let text = "the quick brown fox jumps";
    let mut line = String::new();
    let mut color = 0_usize;
    for _ in 0..10 {
        for ch in text.chars() {
            color = (color + 1) % 256;
            line += &format!("\x1b[38;5;{color}m{ch}");
        }
        line += "\x1b[0m";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// CSI cursor positioning before every write.
fn cursor_motion(total: usize) -> Vec<u8> {
    let text = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut line = String::new();
    for r in 0..ROWS {
        for c in 0..COLS {
            let ch = text.as_bytes()[(r * COLS + c) as usize % 26] as char;
            line += &format!("\x1b[{r};{c}H{ch}");
        }
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

/// A full-screen TUI repaint frame (weighted by real TUI programs).
fn tui_redraw(total: usize) -> Vec<u8> {
    let mut frame = String::new();
    frame += "\x1b[?2026h";
    frame += "\x1b[1;24r";
    frame += "\x1b[?1049h\x1b[?25l";
    for row in 1..=ROWS {
        frame += &format!("\x1b[{row};1H");
        frame += if row.is_multiple_of(2) {
            "\x1b[1;32m"
        } else {
            "\x1b[1;36m"
        };
        frame += &format!("row {row:<4} status ok\x1b[0m");
        frame += "\x1b[K";
        frame += "\r\n";
    }
    frame += "\x1b[1;1H\x1b[J";
    frame += "\x1b[?25h\x1b[?1049l";
    frame += "\x1b[?2026l";
    frame.repeat(total / frame.len() + 1).into_bytes()
}

/// Colored CLI output (mostly one-parameter SGR, high newline rate).
fn cli_color(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for i in 0_u32..12 {
        line += "\x1b[m";
        line += if i.is_multiple_of(2) {
            "\x1b[32m"
        } else {
            "\x1b[31m"
        };
        line += "modified file.rs\x1b[0m\n";
        line += "\x1b[33mwarning\x1b[m: something\n";
    }
    line.repeat(total / line.len() + 1).into_bytes()
}

/// DEC 2026 synchronized output (begin/end sync).
fn sync_churn(total: usize) -> Vec<u8> {
    let mut line = String::new();
    for _ in 0..5 {
        line += "\x1b[?2026h";
        for i in 0..8 {
            line += &format!("\x1b[38;5;{}mstyled text\x1b[0m ", (i * 31) % 256);
        }
        line += "\x1b[2J\x1b[H";
        line += "\x1b[?2026l";
    }
    line += "\r\n";
    line.repeat(total / line.len() + 1).into_bytes()
}

fn corpus() -> Vec<(&'static str, Vec<u8>)> {
    const BYTES: usize = 2 * 1024 * 1024;
    vec![
        ("plain", plain(BYTES)),
        ("scroll_storm", scroll_storm(BYTES)),
        ("utf8_mixed", utf8_mixed(BYTES)),
        ("ansi_mixed", ansi_mixed(BYTES)),
        ("ansi_two_styles", ansi_two_styles(BYTES)),
        ("ansi_bare_csi", ansi_bare_csi(BYTES)),
        ("sgr_churn", sgr_churn(BYTES)),
        ("cursor_motion", cursor_motion(BYTES)),
        ("sync_churn", sync_churn(BYTES)),
        ("truecolor_unique", truecolor_unique(BYTES)),
        ("sgr_nvim", sgr_nvim(BYTES)),
        ("bracketed_paste", bracketed_paste(BYTES)),
        ("osc_heavy", osc_heavy(BYTES)),
        ("dcs_sixel", dcs_sixel(BYTES)),
        ("tui_redraw", tui_redraw(BYTES)),
        ("cli_color", cli_color(BYTES)),
    ]
}

/// Feeds bytes to a fux-vt parser, dropping replies, until its budget runs.
fn feed_fux_vt(parser: &mut fux_vt::Parser, bytes: &[u8]) {
    struct Deaf;
    impl fux_vt::Sink for Deaf {}
    let mut sink = Deaf;
    let mut rest = bytes;
    while let Ok(Some((taken, _))) = parser.process_until_stop(rest, &mut sink) {
        rest = rest.get(taken..).unwrap_or_default();
    }
}

fn bench_vt_input(c: &mut Criterion) {
    let cases = corpus();
    let mut group = c.benchmark_group("vt_input");
    group.sample_size(20);

    for (case, bytes) in &cases {
        let case: &str = case;
        let bytes: &[u8] = bytes.as_slice();
        group.throughput(Throughput::Bytes(bytes.len() as u64));

        bench_parser!(
            group,
            "vtty",
            case,
            bytes,
            (vtty::Parser::new(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vtty-simd",
            case,
            bytes,
            (vtty::Parser::with_simd(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vte",
            case,
            bytes,
            (vte::Parser::new(), VteSink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vtparse",
            case,
            bytes,
            (vtparse::VTParser::new(), VtparseSink::default()),
            |(mut parser, mut sink)| {
                parser.parse(bytes, &mut sink);
                sink
            }
        );

        bench_parser!(
            group,
            "rio-vt",
            case,
            bytes,
            (rio_vt::performer::parser::Parser::new(), RioSink::default(),),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "fux-vt",
            case,
            bytes,
            fux_vt::Parser::with_options(
                fux_vt::Size::new(ROWS, COLS).expect("non-zero size"),
                0,
                fux_vt::Options::new(),
            )
            .expect("screen fits"),
            |mut parser| {
                feed_fux_vt(&mut parser, bytes);
                parser
            }
        );

        bench_parser!(
            group,
            "vt100",
            case,
            bytes,
            vt100::Parser::new(
                std::num::NonZero::new(ROWS).expect("ROWS is non-zero"),
                std::num::NonZero::new(COLS).expect("COLS is non-zero"),
                0,
            ),
            |mut parser| {
                parser.process(bytes);
                parser
            }
        );
    }

    group.finish();
}

/// Full pipeline.
///
/// Parser + `vtty_screen` cell grid.
fn bench_vt_screen(c: &mut Criterion) {
    const BYTES: usize = 2 * 1024 * 1024;
    let cases = [
        ("plain", plain(BYTES)),
        ("sgr_nvim", sgr_nvim(BYTES)),
        ("sgr_churn", sgr_churn(BYTES)),
        ("truecolor_unique", truecolor_unique(BYTES)),
        ("ansi_mixed", ansi_mixed(BYTES)),
    ];
    let mut group = c.benchmark_group("vt_screen");
    group.sample_size(20);

    for (case, bytes) in &cases {
        group.throughput(Throughput::Bytes(bytes.len() as u64));

        for (name, make_parser) in [
            ("vtty", vtty::Parser::new as fn() -> vtty::Parser),
            ("vtty-simd", vtty::Parser::with_simd),
        ] {
            group.bench_function(BenchmarkId::new(name, *case), |b| {
                b.iter_batched(
                    || {
                        (
                            make_parser(),
                            vtty_screen::Screen::new(u32::from(COLS), u32::from(ROWS)),
                        )
                    },
                    |(mut parser, mut screen)| {
                        parser.advance(&mut screen, bytes);
                        screen
                    },
                    BatchSize::LargeInput,
                );
            });
        }
    }

    group.finish();
}

/// Total bytes for the bandwidth/parallel groups (`VTTY_BENCH_BYTES`).
fn bench_bytes() -> usize {
    std::env::var("VTTY_BENCH_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(512 * 1024 * 1024)
}

/// Thread count for the parallel group (`VTTY_BENCH_THREADS`).
fn bench_threads() -> usize {
    std::env::var("VTTY_BENCH_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        })
        .max(1)
}

/// Parser-only measurement with a working set past the last-level cache.
fn bench_vt_bandwidth(c: &mut Criterion) {
    let total = bench_bytes();
    let cases = [
        ("plain", plain(total)),
        ("utf8_mixed", utf8_mixed(total)),
        ("ansi_mixed", ansi_mixed(total)),
        ("sgr_churn", sgr_churn(total)),
    ];
    let mut group = c.benchmark_group("vt_bandwidth");
    group.sample_size(10);

    for (case, bytes) in &cases {
        let case: &str = case;
        let bytes: &[u8] = bytes.as_slice();
        group.throughput(Throughput::Bytes(bytes.len() as u64));

        bench_parser!(
            group,
            "vtty",
            case,
            bytes,
            (vtty::Parser::new(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vtty-simd",
            case,
            bytes,
            (vtty::Parser::with_simd(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vte",
            case,
            bytes,
            (vte::Parser::new(), VteSink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "rio-vt",
            case,
            bytes,
            (rio_vt::performer::parser::Parser::new(), RioSink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );
    }

    group.finish();
}

/// Shards one large corpus across `bench_threads()` threads.
fn bench_vt_parallel(c: &mut Criterion) {
    let total = bench_bytes();
    let threads = bench_threads();
    let cases = [
        ("plain", plain(total)),
        ("utf8_mixed", utf8_mixed(total)),
        ("ansi_mixed", ansi_mixed(total)),
    ];
    let mut group = c.benchmark_group("vt_parallel");
    group.sample_size(10);

    for (case, bytes) in &cases {
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        for (name, make_parser) in [
            ("vtty", vtty::Parser::new as fn() -> vtty::Parser),
            ("vtty-simd", vtty::Parser::with_simd),
        ] {
            group.bench_function(BenchmarkId::new(name, *case), |b| {
                b.iter_batched(
                    || {
                        bytes
                            .chunks(bytes.len().div_ceil(threads))
                            .collect::<Vec<_>>()
                    },
                    |chunks| {
                        std::thread::scope(|scope| {
                            for chunk in chunks {
                                scope.spawn(move || {
                                    let mut parser = make_parser();
                                    let mut sink = VttySink::default();
                                    parser.advance(&mut sink, chunk);
                                    sink
                                });
                            }
                        });
                    },
                    BatchSize::LargeInput,
                );
            });
        }
    }

    group.finish();
}

/// Real terminal input streams.
///
/// Alacritty's test recordings plus an asciinema cast. The `vt_test_*`
/// entries are vttest recordings. Load the real terminal corpus from the
/// `BENCH_CORPUS` directory; empty when unset.
fn recordings() -> Vec<(String, Vec<u8>)> {
    let Some(dir) = std::env::var_os("BENCH_CORPUS") else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        cases.push((name.to_owned(), bytes));
    }
    cases.sort_by(|a, b| a.0.cmp(&b.0));
    cases
}

/// Real terminal input streams through the parsers and the cell grid.
fn bench_vt_recordings(c: &mut Criterion) {
    let cases = recordings();
    if cases.is_empty() {
        eprintln!("BENCH_CORPUS is unset or empty; skipping `vt_recordings`");
        return;
    }
    let mut group = c.benchmark_group("vt_recordings");
    group.sample_size(20);

    for (case, bytes) in &cases {
        let case: &str = case;
        let bytes: &[u8] = bytes.as_slice();
        group.throughput(Throughput::Bytes(bytes.len() as u64));

        bench_parser!(
            group,
            "vtty",
            case,
            bytes,
            (vtty::Parser::new(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vtty-simd",
            case,
            bytes,
            (vtty::Parser::with_simd(), VttySink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vte",
            case,
            bytes,
            (vte::Parser::new(), VteSink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "rio-vt",
            case,
            bytes,
            (rio_vt::performer::parser::Parser::new(), RioSink::default()),
            |(mut parser, mut sink)| {
                parser.advance(&mut sink, bytes);
                sink
            }
        );

        bench_parser!(
            group,
            "vtty-screen",
            case,
            bytes,
            (
                vtty::Parser::new(),
                vtty_screen::Screen::new(u32::from(COLS), u32::from(ROWS)),
            ),
            |(mut parser, mut screen)| {
                parser.advance(&mut screen, bytes);
                screen
            }
        );
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_vt_input,
    bench_vt_recordings,
    bench_vt_screen,
    bench_vt_bandwidth,
    bench_vt_parallel,
);
criterion_main!(benches);
