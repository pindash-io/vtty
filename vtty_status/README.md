<div align="center">

# vtty_status

**OSC 7501 protocol**

[![crates.io](https://img.shields.io/crates/v/vtty_status.svg)](https://crates.io/crates/vtty_status)
[![docs.rs](https://docs.rs/vtty_status/badge.svg)](https://docs.rs/vtty_status)
[![Apache 2.0 or MIT license.](https://img.shields.io/badge/license-Apache--2.0_OR_MIT-blue.svg)](#license)
[![Build status](https://github.com/pindash-io/vtty/workflows/CI/badge.svg)](https://github.com/pindash-io/vtty/actions)
[![dependency status](https://deps.rs/crate/vtty_status/latest/status.svg)](https://deps.rs/crate/vtty_status)

</div>

<!-- cargo-rdme start -->

`OSC 7501` Program Status Protocol codec and `Perform` hook.

The optional `OSC 7501` extension: the [`ProgramStatus`](https://docs.rs/vtty_status/latest/vtty_status/status/struct.ProgramStatus.html) codec (parse and encode)
and the [`PerformProgramStatus`](https://docs.rs/vtty_status/latest/vtty_status/status/trait.PerformProgramStatus.html) hook, which a [`vtty_core::Perform`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html) sink
implements to receive typed reports instead of parsing the escape sequence itself.

## Usage

```rust
use vtty_status::ProgramStatus;

let status = ProgramStatus::parse(b"state=working:progress=75").unwrap();
assert_eq!(status.progress, Some(75));

let mut seq = Vec::new();
status.write_osc(&mut seq);
assert!(seq.starts_with(b"\x1b]7501;"));
```

A `Perform` sink receives typed reports through [`PerformProgramStatus`](https://docs.rs/vtty_status/latest/vtty_status/status/trait.PerformProgramStatus.html):

```rust
use vtty_core::Perform;
use vtty_status::{PerformProgramStatus, ProgramStatus};

struct Screen;

impl Perform for Screen {}

impl PerformProgramStatus for Screen {
    fn program_status(&mut self, _status: ProgramStatus) {
        // OSC 7501 state arrived.
    }
}
```

Spec: <https://www.superlogical.com/rex/docs/build/program-status>.

<!-- cargo-rdme end -->

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
