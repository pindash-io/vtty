// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Benchmarks the 2-byte UTF-8 decode batch (`decode_2byte_run`) against the
//! scalar per-code-point path (`decode_utf8_n::<2>`) it replaces.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use vtty_simd::fearless_simd::{Level, Simd};
use vtty_simd::{decode_2byte_run, decode_utf8_n};

/// Scalar decode: one 2-byte code point at a time (the previous hot path).
fn scalar_2byte(bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let mut written = 0;
    let mut pos = 0;
    while pos + 1 < bytes.len() && written < out.len() {
        out[written] = decode_utf8_n::<2>(&[bytes[pos], bytes[pos + 1]]);
        written += 1;
        pos += 2;
    }
    (written, pos)
}

/// SIMD batch, then the scalar tail (the new hot path).
#[inline(always)]
fn simd_2byte<S: Simd>(simd: S, bytes: &[u8], out: &mut [u32]) -> (usize, usize) {
    let (w1, c1) = decode_2byte_run(simd, bytes, out);
    let (w2, c2) = scalar_2byte(&bytes[c1..], &mut out[w1..]);
    (w1 + w2, c1 + c2)
}

fn bench_decode_2byte(c: &mut Criterion) {
    const SIZES: &[usize] = &[64, 256, 1024, 4096, 16384, 65536];

    // "Приветмир": 9 Cyrillic code points, 18 bytes, all 2-byte.
    let unit = "Приветмир".as_bytes();
    let mut group = c.benchmark_group("utf8_2byte_decode");
    let level = Level::new();

    for &len in SIZES {
        let bytes: Vec<u8> = unit.iter().copied().cycle().take(len).collect();
        let mut out = vec![0_u32; len / 2 + 1];
        group.throughput(Throughput::Bytes(len as u64));

        group.bench_with_input(BenchmarkId::new("scalar", len), &bytes, |b, bytes| {
            b.iter(|| black_box(scalar_2byte(black_box(bytes), &mut out)));
        });
        group.bench_with_input(BenchmarkId::new("simd", len), &bytes, |b, bytes| {
            b.iter(|| {
                black_box(vtty_simd::dispatch!(level, simd => simd_2byte(simd, bytes, &mut out)))
            });
        });
    }

    group.finish();
}

criterion_group!(benches, bench_decode_2byte);
criterion_main!(benches);
