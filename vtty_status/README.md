# vtty_status

<!-- cargo-rdme start -->

`OSC 7501` Program Status Protocol codec and `Perform` hook.

The optional `OSC 7501` extension: the [`ProgramStatus`](https://docs.rs/vtty_status/latest/vtty_status/status/struct.ProgramStatus.html) codec (parse and
encode) and the [`PerformProgramStatus`](https://docs.rs/vtty_status/latest/vtty_status/status/trait.PerformProgramStatus.html) hook, which a
[`vtty_core::Perform`](https://docs.rs/vtty_core/latest/vtty_core/perform/trait.Perform.html) sink implements to receive typed reports instead of
parsing the escape sequence itself.

## Usage

```rust
use vtty_status::ProgramStatus;

let status = ProgramStatus::parse(b"state=working:progress=42").unwrap();
assert_eq!(status.progress, Some(42));

let mut seq = Vec::new();
status.write_osc(&mut seq);
assert!(seq.starts_with(b"\x1b]7501;"));
```
Spec: <https://www.superlogical.com/rex/docs/build/program-status>.

<!-- cargo-rdme end -->

## Usage

```rust,ignore
use vtty_core::Perform;
use vtty_status::{PerformProgramStatus, ProgramStatus};

struct Screen;

impl Perform for Screen {}

impl PerformProgramStatus for Screen {
    fn program_status(&mut self, status: &ProgramStatus) {
        // OSC 7501 state arrived.
    }
}
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](../../LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](../../LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
