# Architecture

A map of the `vtty` workspace: what each crate does and the invariants the code relies on.

## Workspace

- `vtty`: the parser facade over `vtty_core`, plus the feature-gated wire protocols.
- `vtty_core`: the irreducible core; the `Perform`/`Event`/`Recording` contract, terminal model types, the byte-cursor `State` sink, and the winit-free keyboard model + encoders. Shared with `vtty_codec`.
- `vtty_simd`: SWAR + SIMD byte-scanning and UTF-8 transcoding primitives (byte classes, boundary scans, runtime SIMD dispatch) shared by `vtty` and `vtty_width`.
- `vtty_width`: the three-layer display cell-width model; per-char width (Layer 1), the emoji DFA (Layer 2), and the write-order derived width (`write_order`, Layer 3), plus the `TextWidths` column/byte/grapheme mapping and UAX #29 grapheme cluster segmentation.
- `vtty_status`: `OSC 7501` Program Status Protocol.
- `vtty_codec`: `no_std` binary codec (`serde` + `postcard`; streaming decoder) *(experimental)*.
- `vtty_screen`: a minimal cell-grid terminal screen (`Screen` `Perform` sink) *(experimental)*.
- `vtty_ffi`: raw C ABI over `vtty` *(experimental)*.

## Design invariants

- **`no_std` by default**: the parser, codec, and width crates are `#![no_std]`.
- **Safety & panic-free hot path**: `#![forbid(unsafe_code)]`; no `unwrap`/`expect`/`panic` on any runtime path.
- **Zero-allocation**: `Parser::advance` dispatches bulk `print_bytes` / `print_codepoints` and coalesced `print_sgr`/`print_cup`/`print_line` callbacks to a `Perform` sink without heap allocation; a parser is inline state plus one bounded `OSC` payload buffer (the owned `Event` API via `parse_events` is for tests/tooling only).
- **SIMD**: powered by [`fearless_simd`](https://github.com/linebender/fearless_simd) with runtime CPU detection (SSE4.2/SSE2/NEON); `simd` (default) enables boundary scanning and UTF-8 validation, and `simd_transcode` adds the UTF-8 to UTF-32 path.
- **Inline hot paths**: `#[inline(always)]` on the parser and width dispatchers is unconditional to avoid call-frame overhead across crate boundaries.
- **Byte-accurate UTF-8 & Width**: maximal-subpart substitution (`U+FFFD`), 8-bit C1 controls, cross-chunk split code point/sequence state carried in `Parser`, and streaming Unicode 18.0 display width (`vtty_width`).
- **Feature-gated wire protocols**: `reply` (default) formats DECRQSS/DECRQM/XTGETTCAP answers; `termcap` adds the `Cap`/`CapValue` table; `status` adds the `OSC 7501` codec.

## Resource limits

The parser is O(n) and bounds every buffer it owns:

| resource          | limit                       | on overflow           |
| ---               | ---                         | ---                   |
| OSC payload       | 1 MiB                       | discarded             |
| OSC params        | 16                          | dropped               |
| CSI/DCS params    | 32                          | dropped               |
| intermediates     | 2                           | dropped               |
| UTF-8 partial     | 4 bytes                     | carried in `Parser`   |
| SIMD UTF-8 window | 4096 bytes, capped at `ESC` | re-entry re-validates |

`parse_events` (`Recording`) is the exception, an unbounded `Vec`, so it is for tests/tooling, not untrusted input.

## Modules

`vtty` (engine):

| file        | role                                                    |
| ---         | ---                                                     |
| `limits.rs` | single source of truth for the parser resource limits   |
| `parser.rs` | `Parser` facade; `parser/` per-state dispatch and scans |
| `table.rs`  | compile-time DEC VT500 transition table                 |
| `utf8.rs`   | incremental UTF-8 decoding                              |

`vtty_simd` (byte scanning & UTF-8 transcoding):

| file              | role                                                   |
| ---               | ---                                                    |
| `byte.rs`         | byte classes: predicates and constants                 |
| `scanner.rs`      | `Scanner`: entry points bound to a SIMD level          |
| `swar.rs`         | SWAR scanners and masks                                |
| `simd.rs`         | SIMD scans, `first_set`, and the `dispatch!` macro     |
| `utf8_helpers.rs` | scalar UTF-8 decode helper                             |
| `utf8.rs`         | compile-time lookup tables for transcode (`transcode`) |
| `transcode.rs`    | SIMD UTF-8 to UTF-32 transcode (`transcode`)           |

`vtty_core` (contract + model + wire):

| file                                | role                                                                 |
| ---                                 | ---                                                                  |
| `perform.rs`                        | `Perform` callback contract                                          |
| `event.rs`                          | owned `Event` + `Recording`                                          |
| `state.rs`                          | byte-cursor `State` sink                                             |
| `mode.rs` / `style.rs` / `color.rs` | `TermFlags`, `SgrFlags`, `ColorId`, …                                |
| `charset.rs`                        | ISO 2022 charsets + DEC Special Graphics                             |
| `keyboard.rs` / `mouse.rs`          | kitty flags, mouse encoding                                          |
| `reply.rs` / `termcap.rs`           | query replies (DECRQSS/DECRQM/XTGETTCAP): `reply`/`termcap` features |
| `conformance.rs`                    | DECSCL, DA1/DA2/DA3 and the `$`-family DCS reports                   |
| `num.rs`                            | decimal formatting for the on-wire encoders                          |

## Parser data flow

`advance` matches `self.state` and dispatches inline `#[inline(always)]` handlers for the hot states (`advance_ground`, `advance_osc_run`, `advance_dcs_run`, `advance_escape_byte`, `advance_dcs_entry_byte`, `advance_param_run`); only rare bytes fall through to the cold `advance_non_ground` (transition-table + `apply`).

- **Ground**: SIMD-scan the printable ASCII run (`print_bytes`), then a bulk CSI fast path (`ESC [` scan-final, then parse, with event coalescing via `print_sgr`/`print_cup`/`print_line` or `csi_dispatch`), then `ESC`/`C0`/raw `C1`/UTF-8.
- **Escape sequences**: OSC/DCS payload runs use a SWAR/SIMD boundary scan + `put_slice`; CSI/DCS digit runs loop inline.
- **OSC**: params are byte ranges into one payload buffer (`;` not buffered); a string that starts and ends within one `advance` dispatches slices straight from the input, only spanning strings are copied into `osc`.

### Transition table

The DEC VT500 grammar is expanded at compile time into `[state][byte]` (14 × 256), each entry an `(Action, ParseState)` tuple (4 bytes). `transition` is one indexed load, no unpacking.

### Parameters

- Clamped to `0..=65535`; an empty colon param is the `-1` sentinel; a param-less CSI dispatches `[]`, not `[0]`; `sep: u16` records `:` versus `;`.
- `Params` is `values: [i32; 32]` plus a `len`, so clearing is O(1) and the hot path never allocates.

## UTF-8 & SIMD

- `trailing_partial` detects a split code point; the partial is carried in `Parser`. `decode_utf8` dispatches multi-byte runs; with `simd` it validates a window via `simdutf8` and batch-dispatches (ASCII via `print_bytes`, non-ASCII via `print_codepoints`, C1 via `execute`).
- Malformed input follows W3C "Substitution of Maximal Subparts": one `U+FFFD` per invalid maximal subpart; standalone C1 keeps `execute` semantics (same as `vte`, `rio-vt`, ghostty).
- `simd`: `vtty_simd` provides the boundary scans; SWAR for short runs, `fearless_simd` runtime dispatch (SSE4.2 / SSE2 on x86, NEON on aarch64 — 128-bit lanes only; a `Fallback` level runs the scalar kernels; `with_baseline()` for `const` contexts) for long ones.
- `simd` decode: `decode_2byte_run` and `decode_3byte_run` batch consecutive 2-byte (Cyrillic/Greek) and 3-byte (CJK) code points in 128-bit vectors; a gate keeps isolated 2-byte code points (combining marks) on the scalar path.
- `simd_transcode`: `vtty_simd::transcode_utf8` transcodes a validated window in 76-byte lookahead blocks (64-byte end-of-code-point mask + 12-byte overlap) via a 16-byte ASCII `widen` fast path, the `0x924` 4×3-byte fast path, and `UTF8BIGINDEX`/`SHUFUTF8` shuffle tables computed by `const fn`.

## Public API

- **Callback**: `Perform` + `Parser::advance`.
- **Owned events**: `Event` + `Recording` (`parse_events`).
- **Byte-cursor**: `State`.
- **Replies**: `Reply` + `Cap`/`CapValue` (`reply`/`termcap` features).
- **Status**: `ProgramStatus` (`status` feature).
- **Types**: `ColorId`, `SgrFlags`, `TermFlags`, `KittyFlags`, `MouseButton`, `Charset`, etc.

## Testing & tooling

- Unit tests per module; `tests/vt_differential.rs` (vs `vte`) and `tests/vt_differential_rio.rs` (vs `rio-vt`).
- The exhaustive DEC VT500 state-machine differential (`table.rs` and the C1 "anywhere" tests in `parser.rs`); see `CONFORMANCE.md` for the DEC-vs-vtty coverage matrix.
- `fuzz/`: libFuzzer: `differential`, `differential-simd`, `differential-rio`, `robustness`, `random` (see `fuzz/README.md`).
- `bench/`: throughput (counting sinks), `vtty`.
- `rustfmt.toml`, `.taplo.toml`, `.typos.toml`: formatting and spell-checking.
