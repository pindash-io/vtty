# vtty tasks.

set shell := ["bash", "-c"]

# Check
check *args:
    cargo hack check --workspace --feature-powerset --skip default {{args}}

# Cross-check the library crates (vtty* minus the C ABI vtty_ffi).
check-lib target tool='cargo' flags='':
    {{tool}} check {{flags}} $(for crate in vtty*; do [ "$crate" = "vtty_ffi" ] || echo "-p $crate"; done) --target {{target}} --all-features

clippy *args:
    cargo clippy --workspace --all-targets --all-features -- -D warnings {{args}}

doc:
    RUSTDOCFLAGS='-D warnings' cargo doc --workspace --all-features --no-deps

fmt:
    cargo fmt --check --all
    taplo fmt --check

no-std:
    cargo check -p vtty --no-default-features --target thumbv7em-none-eabihf

rdme *args:
    rustup toolchain install nightly --profile minimal
    for crate in vtty*; do cargo rdme --manifest-path "$crate/Cargo.toml" {{args}}; done

typos:
    typos

# Test
test *args:
    cargo test --workspace {{args}}

test-all:
    cargo test --workspace --all-features

test-no-default:
    cargo test --workspace --no-default-features

# MSRV
msrv:
    for crate in vtty*; do cargo msrv --path "$crate" verify; done

# Security
audit:
    cargo audit
    cargo deny check advisories

# Bench
bench:
    cargo bench -p vtty_bench --no-run

# Lean
lean: lean-build lean-simd lean-width

lean-base name: lean-build
    cd proofs && lake env lean {{capitalize(name)}}Golden.lean > /tmp/{{name}}.lean.txt
    cargo run --example golden -p vtty_{{name}} --quiet > /tmp/{{name}}.rs.txt
    diff <(tr -d '[:space:]' < /tmp/{{name}}.rs.txt) <(tr -d '[:space:]' < /tmp/{{name}}.lean.txt)

lean-build:
    cd proofs && lake build

lean-simd: (lean-base "simd")

lean-width: (lean-base "width")

# Fuzz
fuzz triple max_time='30':
    for target in differential differential-simd differential-rio random robustness codec; do just fuzz-single "$target" {{triple}} {{max_time}}; done

fuzz-single target triple max_time='30':
    mkdir -p "fuzz/corpus/{{target}}"
    cp fuzz/seeds/* "fuzz/corpus/{{target}}/"
    cargo fuzz run {{target}} --target {{triple}} -- -max_total_time={{max_time}}
