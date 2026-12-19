set shell := ["bash", "-uc"]

default:
    @just --list

build:
    cargo build --release

check:
    cargo check

run *args: build
    ./target/release/retushell {{args}}

clean:
    cargo clean
    rm -f result
