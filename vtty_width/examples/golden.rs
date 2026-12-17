// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden cross-check data for the Lean model in `WidthGolden.lean`.
//!
//! Prints `cell_widths` over a fixed corpus, as one flat `Vec<usize>`. The
//! Lean module computes the same numbers from the abstract `w₂`, so the two
//! outputs must be byte-identical:
//!
//! ```bash
//! cargo run --example golden -p vtty_width --quiet > /tmp/width.rs.txt
//! # from proofs:
//! lake env lean WidthGolden.lean > /tmp/width.lean.txt
//! diff <(tr -d '[:space:]' < /tmp/width.rs.txt) <(tr -d '[:space:]' < /tmp/width.lean.txt)
//! ```

fn main() {
    // The same abstract corpus as `WidthGolden.lean`, as concrete strings:
    // emoji=`👍`, skin=`🏽`, zwj=`U+200D`, vs16=`U+FE0F`, vs15=`U+FE0E`,
    // keycapBase=`1`, keycapEnd=`U+20E3`, ri=`U+1F1FA`, other=`a`.
    let cases: &[&str] = &[
        "👍",
        "\u{1F3FB}",
        "\u{200D}",
        "\u{FE0F}",
        "\u{FE0E}",
        "1",
        "\u{20E3}",
        "\u{1F1FA}",
        "a",
        "👍\u{1F3FB}",
        "👍\u{FE0F}",
        "👍\u{FE0E}",
        "👍\u{200D}",
        "👍\u{200D}👍",
        "1\u{FE0F}\u{20E3}",
        "1\u{FE0F}",
        "1\u{20E3}",
        "\u{1F1FA}\u{1F1FA}",
        "\u{1F1FA}\u{1F1FA}\u{1F1FA}",
    ];
    let mut out: Vec<usize> = Vec::new();
    for s in cases {
        out.extend(vtty_width::cell_widths(s));
    }
    // The same edit corpus as `WidthGolden.lean`, including the clamp
    // counterexamples that break monotonicity without the `hdiff`
    // precondition (`none` → 0, `some n` → `n + 1`).
    let splices: &[(usize, usize, usize, isize)] = &[
        (2, 5, 8, 3),
        (6, 5, 8, 3),
        (9, 5, 8, 3),
        (9, 5, 8, -4),
        (9, 5, 8, -100),
        (5, 0, 0, -10),
        (6, 0, 0, -10),
    ];
    for &(t, p, e, d) in splices {
        out.push(vtty_width::splice_offset(t, p, e, d).map_or(0, |n| n + 1));
    }
    println!("{out:?}");
}
