<div align="center">

<img src="assets/logo.svg" alt="vtty: 3D VT terminal mark" width="254" height="254" />

# vtty

**Zero-allocation, panic-free DEC VT500 parser with SIMD scanning, UTF-8 decoding, and `no_std` support.**

[![crates.io](https://img.shields.io/crates/v/vtty.svg)](https://crates.io/crates/vtty)
[![docs.rs](https://docs.rs/vtty/badge.svg)](https://docs.rs/vtty)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty/latest/status.svg)](https://deps.rs/crate/vtty/latest)

</div>

## Crates

### Core

| crate                        | purpose                                                  |
| ---------------------------- | -------------------------------------------------------- |
| [`vtty`](vtty)               | Zero-allocation, panic-free DEC VT500 parser.            |
| [`vtty_simd`](vtty_simd)     | SIMD byte scanning and UTF-8 transcoding.                |
| [`vtty_core`](vtty_core)     | `Perform` contract and terminal model types.             |
| [`vtty_status`](vtty_status) | OSC 7501 Program Status Protocol.                        |
| [`vtty_width`](vtty_width)   | Unicode 18.0 display cell widths and emoji segmentation. |

### Experimental

> Work in progress — APIs and protocol coverage are still evolving.

| crate                            | purpose                                    |
| -------------------------------- | ------------------------------------------ |
| [`vtty_codec`](vtty_codec)       | Compact `no_std` binary `Encode`/`Decode`. |
| [`vtty_grapheme`](vtty_grapheme) | UAX #29 grapheme cluster segmentation.     |
| [`vtty_screen`](vtty_screen)     | Minimal cell-grid terminal screen.         |
| [`vtty_ffi`](vtty_ffi)           | C ABI bindings over the parser.            |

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut parser = Parser::new();
    let events = parser.parse_events(b"\x1b[1;31mhi");

    let bytes = encode_to_vec(&events)?;
    assert_eq!(decode_from_slice::<Vec<Event>>(&bytes)?, events);
    Ok(())
}
```

## Benchmarks

Throughput vs `vte`/`vt100`/`vtparse`/`rio-vt`; see [`bench`](bench) for the full table.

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
