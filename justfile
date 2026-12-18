set shell := ["bash", "-uc"]

# List available recipes
default:
    @just --list

# Compile the release binary with the host Rust toolchain
build:
    cargo build --release

# Type-check the project
check:
    cargo check

# Run the release binary (pass an output name with `just run DP-1`)
run *args: build
    ./target/release/retushell {{args}}

# Build the Nix package and link it at ./result
nix-build:
    nix build .#retushell

# Run the Nix-built binary (pass an output name with `just nix-run DP-1`)
nix-run *args: nix-build
    ./result/bin/retushell {{args}}

# Enter the Nix development shell (provides Rust, pkg-config, wayland, libxkbcommon, just)
dev:
    nix develop

# Remove build artifacts
clean:
    cargo clean
    rm -f result
