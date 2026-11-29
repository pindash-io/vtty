<div align="center">

<img src="assets/logo.svg" alt="vtty: 3D VT terminal mark" width="254" height="254" />

# vtty

**Zero-allocation, panic-free DEC VT500 terminal parser with UTF-8 decoding and `no_std` support**

[![crates.io](https://img.shields.io/crates/v/vtty.svg)](https://crates.io/crates/vtty)
[![docs.rs](https://docs.rs/vtty/badge.svg)](https://docs.rs/vtty)
[![dependency status](https://deps.rs/repo/github/pindash-io/vtty/status.svg)](https://deps.rs/repo/github/pindash-io/vtty)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)

</div>

## Crates

| crate                              | purpose                                                 |
| ---                                | ---                                                     |
| [`vtty`](crates/vtty)              | the parser (re-exports `vtty_core`)                     |
| [`vtty_core`](crates/core)         | terminal model types + `Perform`                        |
| [`vtty_codec`](crates/codec)       | `no_std` binary `Encode`/`Decode` codec for `vtty_core` |
| [`vtty_width`](crates/width)       | display cell width + emoji sequences                    |
| [`vtty_grapheme`](crates/grapheme) | UAX #29 grapheme cluster segmentation                   |
| [`vtty_status`](crates/status)     | `OSC 7501` Program Status Protocol                      |
| [`vtty_screen`](crates/screen)     | cell-grid terminal screen                               |
| [`vtty_ffi`](crates/ffi)           | raw C ABI                                               |
| [`vtty_bench`](crates/bench)       | throughput benchmarks                                   |

## Features

- **Safety**: `#![forbid(unsafe_code)]`, no `unwrap`/`expect`/`panic`.
- **Zero-allocation**: bulk `print_bytes` / `print_codepoints`.
- **`no_std`**: optional `simd` / `simd-transcode` features.
- **UTF-8**: maximal-subpart substitution; 8-bit C1 controls.
- **Serialization**: compact, `no_std`, zero-allocation `Encode`/`Decode` codec (`vtty_codec`) for events, replies, and terminal state.

## Install

```bash
cargo add vtty
```

## Usage

```rust
use vtty::{Parser, Perform};

struct Screen;

impl Perform for Screen {
    fn print_bytes(&mut self, _s: &[u8]) { /* printable ASCII run */ }
    fn print(&mut self, _c: char) { /* non-ASCII code point */ }
    fn execute(&mut self, _b: u8) { /* \n \t \x1b … */ }
    fn csi_dispatch(&mut self, _params: &[i32], _sep: u16, _intermediates: &[u8], _final_byte: u8) {
        /* CSI Ps ; Ps final */
    }
    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell: bool) { /* OSC */ }
}

let mut screen = Screen;
let mut parser = Parser::new();
parser.advance(&mut screen, b"\x1b[1;31mhello\x1b[0m");
```

## Serialization

Owned events, replies and terminal state round-trip through a compact, `no_std` binary codec:

```rust
use vtty_codec::{decode_from_slice, encode_to_vec};
use vtty::{Event, Parser};

let mut parser = Parser::new();
let events = parser.parse_events(b"\x1b[1;31mhi");

let bytes = encode_to_vec(&events)?;
assert_eq!(decode_from_slice::<Vec<Event>>(&bytes)?, events);
```

## Benchmarks

Throughput vs `vte`/`vt100`/`vtparse`/`rio-vt`; see [`crates/bench`](crates/bench) for the full table.

## Documentation

- [`ARCHITECTURE.md`](ARCHITECTURE.md): parser design and layout.
- [`CONFORMANCE.md`](CONFORMANCE.md): escape-sequence conformance notes.
- [`CHANGELOG.md`](CHANGELOG.md): release history.

## Testing

```bash
cargo test --workspace
cargo test -p vtty --test vt_differential -- --nocapture      # parity vs vte
cargo test -p vtty --test vt_differential_rio -- --nocapture  # parity vs rio-vt
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
