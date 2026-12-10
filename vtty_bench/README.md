# vtty_bench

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

`vt_recordings` feeds real terminal streams — alacritty's session recordings and escape sequences extracted from ~395 terminal/TUI/CLI projects — through the parsers and the cell grid. It reads from a corpus directory outside the repo via `BENCH_CORPUS` and is skipped when that variable is unset:

```bash
BENCH_CORPUS=/path/to/vtty-corpus cargo bench -p vtty_bench --bench vt_input -- vt_recordings
```

## Results: `vt_input` (parser floor)

| case             | vtty           | vte        | vtparse   | rio-vt     | vt100     |
| ---------------- | --------------- | ---------- | --------- | ---------- | --------- |
| plain            | **20.26 GiB/s** | 2.62 GiB/s | 937 MiB/s | 3.08 GiB/s | 181 MiB/s |
| scroll_storm     | 2.77 GiB/s      | 2.53 GiB/s | 943 MiB/s | 2.13 GiB/s | 129 MiB/s |
| utf8_mixed       | **2.22 GiB/s**  | 1.46 GiB/s | 518 MiB/s | 1.98 GiB/s | 232 MiB/s |
| ansi_mixed       | **1.72 GiB/s**  | 570 MiB/s  | 344 MiB/s | 677 MiB/s  | 319 MiB/s |
| ansi_two_styles  | **2.37 GiB/s**  | 719 MiB/s  | 408 MiB/s | 711 MiB/s  | 273 MiB/s |
| ansi_bare_csi    | **2.59 GiB/s**  | 956 MiB/s  | 535 MiB/s | 862 MiB/s  | 237 MiB/s |
| sgr_churn        | 1.73 GiB/s      | 608 MiB/s  | 407 MiB/s | 851 MiB/s  | 462 MiB/s |
| cursor_motion    | 2.29 GiB/s      | 662 MiB/s  | 401 MiB/s | 744 MiB/s  | 468 MiB/s |
| sync_churn       | **2.13 GiB/s**  | 712 MiB/s  | 462 MiB/s | 897 MiB/s  | 151 MiB/s |
| truecolor_unique | 1.39 GiB/s      | 621 MiB/s  | 426 MiB/s | 888 MiB/s  | 504 MiB/s |
| sgr_nvim         | **1.70 GiB/s**  | 606 MiB/s  | 425 MiB/s | 758 MiB/s  | 286 MiB/s |
| bracketed_paste  | 2.74 GiB/s      | 1.36 GiB/s | 659 MiB/s | 1.32 GiB/s | 212 MiB/s |
| osc_heavy        | **2.95 GiB/s**  | 771 MiB/s  | 250 MiB/s | 2.44 GiB/s | 233 MiB/s |
| dcs_sixel        | **10.91 GiB/s** | 1.00 GiB/s | 954 MiB/s | 7.23 GiB/s | 781 MiB/s |
| tui_redraw       | **2.35 GiB/s**  | 763 MiB/s  | 474 MiB/s | 929 MiB/s  | 173 MiB/s |
| cli_color        | 2.76 GiB/s      | 991 MiB/s  | 559 MiB/s | 1006 MiB/s | 176 MiB/s |

*vt100 is a full-screen emulator, not a standalone parser.

## Results: `vt_screen` (parse + cell grid)

| case             | vtty          |
| ---              | ---           |
| plain            | **226 MiB/s** |
| sgr_nvim         | 594 MiB/s     |
| sgr_churn        | **883 MiB/s** |
| truecolor_unique | 648 MiB/s     |
| ansi_mixed       | **560 MiB/s** |

Measured on Apple Silicon (aarch64). Numbers are medians of 20 Criterion samples from a full-suite run; throughput is sensitive to thermal throttling and CPU clock, so results vary run-to-run; treat as relative rankings rather than absolute figures.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
