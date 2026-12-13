# Benchmarking

Criterion throughput benchmarks: `vtty` vs `vte`, `vt100`, `vtparse` and `rio-vt`.

```bash
cargo bench -p vtty_bench
```

## Feature baselines

`vtty`'s scans are SIMD by default. Compare builds with Criterion baselines:

```bash
# SIMD scans + UTF-8 transcode (default)
cargo bench -p vtty_bench -- --save-baseline simd

# SIMD scans only
cargo bench -p vtty_bench --no-default-features --features simd -- --save-baseline scans

# SWAR only
cargo bench -p vtty_bench --no-default-features -- --save-baseline swar
```

Compare a saved baseline with `--baseline <name>`; see the [Criterion book](https://bheisler.github.io/criterion.rs/book/index.html).

## Method

`vt_input` feeds a 2 MiB corpus through a counting sink (no grid mutation) and reports median throughput, isolating parser and dispatch cost from screen updates.

`vt_screen` runs the same parser through the real `vtty_screen` cell grid (SGR apply, cell writes, 80×24 render), so it measures the full parse and screen-update pipeline rather than the parser floor.

`vt_bandwidth` re-runs a subset with a working set past the last-level cache, and `vt_parallel` shards it across threads; both read their size from `VTTY_BENCH_BYTES` and `VTTY_BENCH_THREADS`.

The four groups above live in `vt_input`, so a filter selects one: `cargo bench -p vtty_bench -- vt_screen`. `csi_units` is its own bench and runs one repeated sequence at a time (~40 s per run), so a change to a fast path can be checked in seconds.

Corpora: `plain`, `scroll_storm`, `utf8_mixed`, `ansi_mixed`, `ansi_two_styles`, `ansi_bare_csi`, `sgr_churn`, `cursor_motion`, `sync_churn`, `truecolor_unique`, `sgr_nvim`, `bracketed_paste`, `osc_heavy`, `dcs_sixel`, `tui_redraw`, `cli_color`.

`vt_recordings` feeds real terminal streams (alacritty's session recordings and escape sequences extracted from ~395 terminal/TUI/CLI projects) through the parsers and the cell grid. It reads from a corpus directory outside the repo via `BENCH_CORPUS` and is skipped when that variable is unset:

```bash
BENCH_CORPUS=/path/to/vtty-corpus cargo bench -p vtty_bench --bench vt_input -- vt_recordings
```

## Results: `vt_input` (parser floor)

| case             | vtty            | vte        | vtparse   | rio-vt     | vt100     |
| ---------------- | --------------  | ---------- | --------- | ---------- | --------- |
| plain            | **22.49 GiB/s** | 1.43 GiB/s | 635 MiB/s | 3.19 GiB/s | 178 MiB/s |
| scroll_storm     | **2.83 GiB/s**  | 2.58 GiB/s | 957 MiB/s | 2.18 GiB/s | 127 MiB/s |
| utf8_mixed       | **2.38 GiB/s**  | 1.41 GiB/s | 530 MiB/s | 1.97 GiB/s | 252 MiB/s |
| ansi_mixed       | **1.76 GiB/s**  | 602 MiB/s  | 359 MiB/s | 735 MiB/s  | 313 MiB/s |
| ansi_two_styles  | **2.03 GiB/s**  | 710 MiB/s  | 394 MiB/s | 704 MiB/s  | 270 MiB/s |
| ansi_bare_csi    | **2.57 GiB/s**  | 938 MiB/s  | 523 MiB/s | 883 MiB/s  | 238 MiB/s |
| sgr_churn        | **1.76 GiB/s**  | 638 MiB/s  | 419 MiB/s | 875 MiB/s  | 452 MiB/s |
| cursor_motion    | **1.82 GiB/s**  | 657 MiB/s  | 404 MiB/s | 772 MiB/s  | 469 MiB/s |
| sync_churn       | **1.96 GiB/s**  | 723 MiB/s  | 449 MiB/s | 903 MiB/s  | 153 MiB/s |
| truecolor_unique | **1.30 GiB/s**  | 654 MiB/s  | 412 MiB/s | 917 MiB/s  | 498 MiB/s |
| sgr_nvim         | **1.59 GiB/s**  | 610 MiB/s  | 417 MiB/s | 815 MiB/s  | 287 MiB/s |
| bracketed_paste  | **2.49 GiB/s**  | 1.32 GiB/s | 656 MiB/s | 1.34 GiB/s | 215 MiB/s |
| osc_heavy        | **2.57 GiB/s**  | 777 MiB/s  | 253 MiB/s | 2.37 GiB/s | 253 MiB/s |
| dcs_sixel        | **12.70 GiB/s** | 1.02 GiB/s | 972 MiB/s | 7.28 GiB/s | 791 MiB/s |
| tui_redraw       | **2.05 GiB/s**  | 787 MiB/s  | 466 MiB/s | 931 MiB/s  | 169 MiB/s |
| cli_color        | **2.44 GiB/s**  | 1017 MiB/s | 548 MiB/s | 991 MiB/s  | 174 MiB/s |

*vt100 is a full-screen emulator, not a standalone parser.

## Results: `vt_screen` (parse + cell grid)

| case             | vtty          |
| ---              | ---           |
| plain            | **225 MiB/s** |
| sgr_nvim         | **614 MiB/s** |
| sgr_churn        | **948 MiB/s** |
| truecolor_unique | **668 MiB/s** |
| ansi_mixed       | **576 MiB/s** |

> **Tip:** `vtty_screen` is experimental and has not yet been optimized. The
> `vt_screen` table measures the parse + cell-grid pipeline at its current
> un-tuned state, so treat it as a functional baseline, not a performance
> target — the `vt_input` table above is the parser-throughput reference.

Measured on Apple Silicon (aarch64). Numbers are medians of 20 Criterion samples from a full-suite run; throughput is sensitive to thermal throttling and CPU clock, so results vary run-to-run; treat as relative rankings rather than absolute figures.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
