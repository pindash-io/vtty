// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Throughput of the `no_std` on-wire reply formatters versus their removed
//! `format_compact!` implementations.
//!
//! Each pair builds the same fixed-size reply: the new inline path
//! (`NumBuffer` / `const_hex` / `push_str`) against the old `format_compact!`
//! (the `fmt` machinery). A single-call micro-benchmark, not parser dispatch.
//!
//! ```text
//! cargo bench -p vtty_core --features reply              # all
//! cargo bench -p vtty_core --features reply -- rgb_spec   # one pair
//! ```

#![allow(missing_docs, reason = "criterion_group! emits public fns in a bin")]

use compact_str::{CompactString, format_compact};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use vtty_core::{MouseButton, Reply, rgb_spec, u32_to_array};

/// The removed `format_compact!` form, kept as the baseline.
fn rgb_spec_fmt(rgb: u32) -> CompactString {
    let [r, g, b] = u32_to_array(rgb);
    format_compact!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}

/// The removed `format_compact!` form, kept as the baseline.
fn decrqm_fmt(param: i32, private: bool, state: u8) -> CompactString {
    format_compact!("\x1b[{}{param};{state}$y", if private { "?" } else { "" })
}

/// The removed `format_compact!` form, kept as the baseline.
fn decrqss_fmt(valid: bool, value: &str) -> CompactString {
    format_compact!("{}{value}\x1b\\", if valid { "\x1bP1$r" } else { "\x1bP0$r" })
}

/// The removed `format_compact!` form, kept as the baseline.
fn xtversion_fmt(name: &str, version: &str) -> CompactString {
    format_compact!("\x1bP>|{name} {version}\x1b\\")
}

/// The removed `format_compact!` form, kept as the baseline.
fn encode_sgr_fmt(code: u8, x: u16, y: u16, pressed: bool) -> CompactString {
    let final_byte = if pressed { 'M' } else { 'm' };
    format_compact!("\x1b[<{};{};{}{}", code, x, y, final_byte)
}

fn rgb_spec_pair(c: &mut Criterion) {
    let mut group = c.benchmark_group("rgb_spec");
    let rgb = 0xff88_44ff;
    group.bench_function("const_hex", |b| b.iter(|| rgb_spec(rgb)));
    group.bench_function("format_compact", |b| b.iter(|| rgb_spec_fmt(rgb)));
    group.finish();
}

fn decrqm_pair(c: &mut Criterion) {
    let mut group = c.benchmark_group("decrqm");
    group.bench_function("NumBuffer", |b| b.iter(|| Reply::decrqm(25, true, 1)));
    group.bench_function("format_compact", |b| b.iter(|| decrqm_fmt(25, true, 1)));
    group.finish();
}

fn decrqss_pair(c: &mut Criterion) {
    let mut group = c.benchmark_group("decrqss");
    group.bench_function("push_str", |b| b.iter(|| Reply::decrqss(true, "2;4;0")));
    group.bench_function("format_compact", |b| b.iter(|| decrqss_fmt(true, "2;4;0")));
    group.finish();
}

fn xtversion_pair(c: &mut Criterion) {
    let mut group = c.benchmark_group("xtversion");
    group.bench_function("push_str", |b| b.iter(|| Reply::xtversion("jetfish", "0.3.0")));
    group.bench_function("format_compact", |b| {
        b.iter(|| xtversion_fmt("jetfish", "0.3.0"));
    });
    group.finish();
}

fn encode_sgr_pair(c: &mut Criterion) {
    let mut group = c.benchmark_group("encode_sgr");
    group.bench_function("NumBuffer", |b| {
        b.iter(|| MouseButton::Left.encode_sgr(80, 24, true));
    });
    group.bench_function("format_compact", |b| {
        b.iter(|| encode_sgr_fmt(MouseButton::Left as u8, 81, 25, true));
    });
    group.finish();
}

fn push_char_vs_str(c: &mut Criterion) {
    let mut group = c.benchmark_group("push");
    group.bench_function("push(char)", |b| {
        b.iter_batched(
            CompactString::default,
            |mut out| {
                out.push('~');
                std::hint::black_box(out);
            },
            BatchSize::SmallInput,
        );
    });
    group.bench_function("push_str(str)", |b| {
        b.iter_batched(
            CompactString::default,
            |mut out| {
                out.push_str("~");
                std::hint::black_box(out);
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

criterion_group!(
    benches,
    rgb_spec_pair,
    decrqm_pair,
    decrqss_pair,
    xtversion_pair,
    encode_sgr_pair,
    push_char_vs_str,
);
criterion_main!(benches);
