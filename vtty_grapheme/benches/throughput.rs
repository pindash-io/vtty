// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Throughput comparison of grapheme cluster segmentation strategies.
//!
//! ```text
//! cargo bench -p vtty_grapheme                       # all cases
//! cargo bench -p vtty_grapheme -- "ascii"            # one case
//! ```

#![allow(missing_docs, reason = "criterion_group! emits public fns in a bin")]

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use icu_segmenter::GraphemeClusterSegmenter;

/// The corpus lines, each repeated to a 256 KiB working set.
const CASES: [(&str, &str); 5] = [
    ("ascii", "the quick brown fox jumps over the lazy dog 0123456789\r\n"),
    ("cjk", "中文字詠泳咏永水テキスト横撇竖捺\r\n"),
    ("emoji", "👨‍👩‍👧 🚀✨🎯 👍🏽\r\n"),
    ("combining", "e\u{301} a\u{308} n\u{303}\r\n"),
    ("mixed", "ascii 中文字 👨‍👩‍👧 e\u{301} 123\r\n"),
];

/// Repeats `line` to a 256 KiB working set.
fn corpus(line: &str) -> String {
    const BYTES: usize = 256 * 1024;
    line.repeat(BYTES / line.len() + 1)
}

fn throughput(c: &mut Criterion) {
    let mut group = c.benchmark_group("throughput");
    for (case, line) in CASES {
        let text = corpus(line);
        group.throughput(Throughput::Bytes(text.len() as u64));

        group.bench_with_input(
            BenchmarkId::new("vtty_grapheme graphemes().count()", case),
            &text,
            |b, t| b.iter(|| vtty_grapheme::graphemes(t).count()),
        );
        group.bench_with_input(
            BenchmarkId::new("vtty_grapheme cluster_width_sum()", case),
            &text,
            |b, t| b.iter(|| vtty_grapheme::cluster_width_sum(t)),
        );
        group.bench_with_input(
            BenchmarkId::new("vtty_width cell_width_sum()", case),
            &text,
            |b, t| b.iter(|| vtty_width::cell_width_sum(t)),
        );
        group.bench_with_input(
            BenchmarkId::new("icu_segmenter grapheme count", case),
            &text,
            |b, t| {
                let segmenter = GraphemeClusterSegmenter::new();
                b.iter(|| segmenter.segment_str(t).count());
            },
        );
    }
    group.finish();
}

criterion_group!(benches, throughput);
criterion_main!(benches);
