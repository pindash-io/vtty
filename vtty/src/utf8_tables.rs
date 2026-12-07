// Copyright © Fangdun Tsai <fundon@pindash.io>
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Compile-time UTF-8→UTF-32 transcode lookup tables.
//!
//! Computed by `const fn` from simdutf's `shufutf8`/`utf8bigindex` algorithm, so
//! no table data is checked in. A 12-bit end-of-code-point mask (bit `i` = byte
//! `i` ends a code point) gives the code-point sizes as gaps between set bits,
//! classified `case12` (6×1–2 bytes), `case123` (4×1–3), `case1234` (3×1–4), or
//! the error sentinel `(209, 12)`. `UTF8BIGINDEX[mask]` maps to
//! `(shuffle index, consumed bytes)` and `SHUFUTF8[idx]` gathers each code
//! point's bytes into one lane.

/// 209 × 16-byte shuffle patterns.
pub(crate) static SHUFUTF8: [[u8; 16]; 209] = build_shufutf8();

/// 4096 × (shuffle index, consumed bytes).
pub(crate) static UTF8BIGINDEX: [[u8; 2]; 4096] = build_utf8bigindex();

/// Lexicographic rank of a 6-tuple of 1..=2 (indices 0..=63).
const fn rank6(s: [u8; 6]) -> u8 {
    ((s[0] - 1) << 5)
        + ((s[1] - 1) << 4)
        + ((s[2] - 1) << 3)
        + ((s[3] - 1) << 2)
        + ((s[4] - 1) << 1)
        + (s[5] - 1)
}

/// Lexicographic rank of a 4-tuple of 1..=3 (indices 64..=144).
const fn rank4(s: [u8; 4]) -> u8 {
    64 + (s[0] - 1) * 27 + (s[1] - 1) * 9 + (s[2] - 1) * 3 + (s[3] - 1)
}

/// Lexicographic rank of a 3-tuple of 1..=4 (indices 145..=208).
const fn rank3(s: [u8; 3]) -> u8 {
    145 + (s[0] - 1) * 16 + (s[1] - 1) * 4 + (s[2] - 1)
}

/// Code-point sizes (gaps between end-of-code-point bits) for a 12-bit mask.
/// The unused tail is zero-padded.
const fn codepoint_sizes(mask: u32) -> [u8; 12] {
    let mut sizes = [0_u8; 12];
    let mut n = 0_u8;
    let mut prev = 0_u8;
    let mut first = true;
    let mut i = 0_u8;
    while i < 12 {
        if (mask >> i) & 1 == 1 {
            sizes[n as usize] = if first { i + 1 } else { i - prev };
            prev = i;
            first = false;
            n += 1;
        }
        i += 1;
    }
    sizes
}

/// Number of set bits in the 12-bit mask.
const fn codepoint_count(mask: u32) -> u8 {
    (mask & 0xfff).count_ones() as u8
}

/// Classifies a 12-bit mask into `(shuffle index, consumed bytes)`.
const fn classify(mask: u32) -> (u8, u8) {
    let sizes = codepoint_sizes(mask);
    match (codepoint_count(mask), &sizes) {
        (
            6..,
            &[
                a @ ..=2,
                b @ ..=2,
                c @ ..=2,
                d @ ..=2,
                e @ ..=2,
                f @ ..=2,
                ..,
            ],
        ) => (rank6([a, b, c, d, e, f]), a + b + c + d + e + f),
        (4.., &[a @ ..=3, b @ ..=3, c @ ..=3, d @ ..=3, ..]) => {
            (rank4([a, b, c, d]), a + b + c + d)
        }
        (3.., &[a @ ..=4, b @ ..=4, c @ ..=4, ..]) => (rank3([a, b, c]), a + b + c),
        _ => (209, 12),
    }
}

/// Writes one code point's shuffle entry.
///
/// Its `n` bytes reversed into the first `n` lanes, `0xff` padding the rest,
/// then advance `pos` by `n`.
/// Writes one code point's `n` bytes reversed into `out` at `o`, then
/// advances `pos` by `n`. The lane tail is pre-filled with `0xff`.
const fn put(out: &mut [u8; 16], o: usize, n: u8, pos: &mut u8) {
    let size = n as usize;
    let mut j = 0_usize;
    while j < size {
        out[o + j] = *pos + (size - 1 - j) as u8;
        j += 1;
    }
    *pos += n;
}

/// One code point per `lane`-byte lane, its bytes reversed, the tail `0xff`.
const fn shuf(s: &[u8], lane: usize) -> [u8; 16] {
    let mut out = [0xff_u8; 16];
    let mut pos: u8 = 0;
    let mut i = 0_usize;
    while i < s.len() {
        put(&mut out, lane * i, s[i], &mut pos);
        i += 1;
    }
    out
}

/// The 1-based digit at `place` (0 = least significant) of `code` in the
/// given `radix`; enumerates tuples lexicographically in a single loop.
const fn digit(code: usize, radix: usize, place: usize) -> u8 {
    let mut v = code;
    let mut p = 0_usize;
    while p < place {
        v /= radix;
        p += 1;
    }
    (v % radix) as u8 + 1
}

/// Builds `SHUFUTF8`.
///
/// 64 case12 + 81 case123 + 64 case1234 patterns, each in lexicographic
/// order.
const fn build_shufutf8() -> [[u8; 16]; 209] {
    let mut table = [[0_u8; 16]; 209];
    let mut idx = 0_usize;

    // case12: 6-tuples of 1..=2 (2^6).
    let mut code = 0_usize;
    while code < 64 {
        table[idx] = shuf(
            &[
                digit(code, 2, 5),
                digit(code, 2, 4),
                digit(code, 2, 3),
                digit(code, 2, 2),
                digit(code, 2, 1),
                digit(code, 2, 0),
            ],
            2,
        );
        idx += 1;
        code += 1;
    }

    // case123: 4-tuples of 1..=3 (3^4).
    let mut code = 0_usize;
    while code < 81 {
        table[idx] = shuf(
            &[
                digit(code, 3, 3),
                digit(code, 3, 2),
                digit(code, 3, 1),
                digit(code, 3, 0),
            ],
            4,
        );
        idx += 1;
        code += 1;
    }

    // case1234: 3-tuples of 1..=4 (4^3).
    let mut code = 0_usize;
    while code < 64 {
        table[idx] = shuf(
            &[digit(code, 4, 2), digit(code, 4, 1), digit(code, 4, 0)],
            4,
        );
        idx += 1;
        code += 1;
    }

    table
}

/// Builds `UTF8BIGINDEX`.
///
/// Classify every 12-bit mask.
const fn build_utf8bigindex() -> [[u8; 2]; 4096] {
    let mut table = [[0_u8; 2]; 4096];
    let mut mask = 0_u32;
    while mask < 4096 {
        let (idx, consumed) = classify(mask);
        table[mask as usize] = [idx, consumed];
        mask += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// Independent reference.
    ///
    /// The Python generator's algorithm with the dedup + sort done by a
    /// `BTreeSet` instead of const-fn ranking.
    fn ref_sizes(mask: u32) -> Vec<usize> {
        let mut sizes = Vec::new();
        let mut prev: Option<i32> = None;
        for i in 0..12 {
            if (mask >> i) & 1 == 1 {
                sizes.push((i - prev.unwrap_or(-1)) as usize);
                prev = Some(i);
            }
        }
        sizes
    }

    /// Reference shuffle.
    ///
    /// `sizes` code points into `lane`-byte lanes (reversed bytes,
    /// `0xff`-padded).
    fn ref_shuf(sizes: &[usize], lane: usize) -> [u8; 16] {
        let mut out = [0xff_u8; 16];
        let mut pos: u8 = 0;
        for (i, &s) in sizes.iter().enumerate() {
            for j in 0..s {
                out[lane * i + j] = pos + (s - 1 - j) as u8;
            }
            pos += s as u8;
        }
        out
    }

    #[test]
    fn tables_match_simdutf_reference() {
        use std::collections::{BTreeSet, HashMap};

        let mut c12: BTreeSet<Vec<usize>> = BTreeSet::new();
        let mut c123: BTreeSet<Vec<usize>> = BTreeSet::new();
        let mut c1234: BTreeSet<Vec<usize>> = BTreeSet::new();
        for x in 0..4096_u32 {
            let s = ref_sizes(x);
            if s.len() >= 6 && s[..6].iter().all(|&v| v <= 2) {
                c12.insert(s[..6].to_vec());
            } else if s.len() >= 4 && s[..4].iter().all(|&v| v <= 3) {
                c123.insert(s[..4].to_vec());
            } else if s.len() >= 3 && s[..3].iter().all(|&v| v <= 4) {
                c1234.insert(s[..3].to_vec());
            }
        }

        let patterns: Vec<Vec<usize>> = c12
            .iter()
            .chain(c123.iter())
            .chain(c1234.iter())
            .cloned()
            .collect();
        assert_eq!(patterns.len(), 209, "three cases must total 209 patterns");
        let index: HashMap<Vec<usize>, usize> = patterns
            .iter()
            .enumerate()
            .map(|(i, p)| (p.clone(), i))
            .collect();

        for (i, p) in patterns.iter().enumerate() {
            let expected = ref_shuf(p, if p.len() == 6 { 2 } else { 4 });
            assert_eq!(SHUFUTF8[i], expected, "shufutf8[{i}] for {p:?}");
        }

        for x in 0..4096_u32 {
            let s = ref_sizes(x);
            let (idx, consumed) = if s.len() >= 6 && s[..6].iter().all(|&v| v <= 2) {
                (index[&s[..6].to_vec()], s[..6].iter().sum())
            } else if s.len() >= 4 && s[..4].iter().all(|&v| v <= 3) {
                (index[&s[..4].to_vec()], s[..4].iter().sum())
            } else if s.len() >= 3 && s[..3].iter().all(|&v| v <= 4) {
                (index[&s[..3].to_vec()], s[..3].iter().sum())
            } else {
                (209, 12)
            };
            assert_eq!(
                UTF8BIGINDEX[x as usize],
                [idx as u8, consumed as u8],
                "utf8bigindex[0x{x:03x}]"
            );
        }
    }

    /// Runs the const builders at runtime so their arms are covered, and compares them
    /// with the compile-time tables.
    #[test]
    fn builders_reproduce_the_const_tables() {
        assert_eq!(build_shufutf8(), SHUFUTF8);
        assert_eq!(build_utf8bigindex(), UTF8BIGINDEX);
    }
}
