// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Benchmarks the early-exit position scan against the branchless fold for
//! the two boolean byte-class checks:
//!
//! - printable: `is_printable_ascii` (fold) vs `first_non_printable_ascii == len` (scan).
//! - ascii:     `is_ascii` (fold) vs `first_non_ascii == len` (scan).

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use vtty_simd::Scanner;

fn bench_is_printable_ascii(c: &mut Criterion) {
    const SIZES: &[usize] = &[16, 64, 256, 1024, 4096, 16384, 65536];

    let mut group = c.benchmark_group("is_printable_ascii");
    let scanner = Scanner::new();

    for &len in SIZES {
        // Pure printable ASCII: neither path can exit early.
        let clean = vec![b'a'; len];
        // Leading control byte: scan exits immediately.
        let mut early = vec![b'a'; len];
        early[0] = 0x01;
        // Trailing control byte: both paths scan the full buffer.
        let mut late = vec![b'a'; len];
        *late.last_mut().unwrap() = 0x01;

        group.throughput(Throughput::Bytes(len as u64));

        for (kind, data) in [("clean", &clean), ("early", &early), ("late", &late)] {
            group.bench_with_input(
                BenchmarkId::new("scan", format!("{kind}/{len}")),
                data,
                |b, d| {
                    b.iter(|| {
                        black_box(scanner.first_non_printable_ascii(black_box(d)) == d.len())
                    });
                },
            );
            group.bench_with_input(
                BenchmarkId::new("fold", format!("{kind}/{len}")),
                data,
                |b, d| {
                    b.iter(|| black_box(scanner.is_printable_ascii(black_box(d))));
                },
            );
        }
    }

    group.finish();
}

fn bench_is_ascii(c: &mut Criterion) {
    const SIZES: &[usize] = &[16, 64, 256, 1024, 4096, 16384, 65536];

    let mut group = c.benchmark_group("is_ascii");
    let scanner = Scanner::new();

    for &len in SIZES {
        // Pure ASCII: neither path can exit early.
        let clean = vec![b'a'; len];
        // Leading high bit: scan exits immediately.
        let mut early = vec![b'a'; len];
        early[0] = 0x80;
        // Trailing high bit: both paths scan the full buffer.
        let mut late = vec![b'a'; len];
        *late.last_mut().unwrap() = 0x80;

        group.throughput(Throughput::Bytes(len as u64));

        for (kind, data) in [("clean", &clean), ("early", &early), ("late", &late)] {
            group.bench_with_input(
                BenchmarkId::new("scan", format!("{kind}/{len}")),
                data,
                |b, d| {
                    b.iter(|| black_box(scanner.first_non_ascii(black_box(d)) == d.len()));
                },
            );
            group.bench_with_input(
                BenchmarkId::new("fold", format!("{kind}/{len}")),
                data,
                |b, d| {
                    b.iter(|| black_box(scanner.is_ascii(black_box(d))));
                },
            );
        }
    }

    group.finish();
}

criterion_group!(benches, bench_is_printable_ascii, bench_is_ascii);
criterion_main!(benches);
