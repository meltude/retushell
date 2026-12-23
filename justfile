set shell := ["bash", "-uc"]

default:
    @just --list

build:
    cargo build --release

check:
    cargo check

test:
    cargo test

fmt:
    cargo fmt

fmt-check:
    cargo fmt --check

clippy:
    cargo clippy --all-targets -- -D warnings

ci: fmt-check clippy test

run *args: build
    ./target/release/retushell {{args}}

diagnose *args: build
    ./target/release/retushell --diagnose {{args}}

clean:
    cargo clean
    rm -f result
