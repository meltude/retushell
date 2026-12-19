# retushell

A small wayland shell built with [`iced_layershell`](https://crates.io/crates/iced_layershell)
and iced 0.14

## Build

### With Nix

```sh
nix build .#retushell
./result/bin/retushell                # bar on the focused output
./result/bin/retushell DP-1           # pin to a specific Sway output

nix run .

nix develop
```

### With Cargo

```sh
cargo build --release
./target/release/retushell            # bar on the focused output
./target/release/retushell DP-1       # pin to a specific Sway output
```

Building outside Nix needs `pkg-config`, `wayland` and `libxkbcommon`
development headers plus a C compiler. Using the Nix dev shell:
`nix develop -c cargo build --release`.

### With just

```sh
just build       # cargo build --release
just run         # build and run ./target/release/retushell
just check       # cargo check
just clean       # cargo clean + remove ./result
```

## Configuration

retushell reads an optional TOML config file. Lookup order:
On the first launch, if no default config file exists, retushell creates
`~/.config/retushell/config.toml` (or `$XDG_CONFIG_HOME/retushell/config.toml`)
from [`config.example.toml`](./config.example.toml). Missing files passed
explicitly via `--config` or `$RETUSHELL_CONFIG` are treated as errors instead
of being created. If the config directory cannot be created, retushell logs a
warning and continues with the built-in defaults.

An example with every option is in [`config.example.toml`](./config.example.toml);
you can also copy it manually:

```sh
mkdir -p ~/.config/retushell
cp config.example.toml ~/.config/retushell/config.toml
```

### Module order

Arrange any supported module in `modules.left`, `modules.center`, and
`modules.right`:

```toml
[modules]
left = ["workspaces", "mpris"]
center = ["window"]
right = ["mode", "clock", "pulseaudio", "cpu", "memory", "tray", "network", "language"]
```

Supported modules: `workspaces`, `mpris`, `window`, `mode`, `clock`,
`pulseaudio`, `cpu`, `memory`, `tray`, `network`, `language`. Waybar-style
names (`sway/workspaces`, `sway/window`, `sway/mode`, `sway/language`) are
accepted as aliases. Hidden modules (no MPRIS player, default Sway mode, empty
tray, no focused window) collapse without leaving gaps.

### Colors

```toml
[colors]
background = "#101010"  # aliases: base, surface, bg
foreground = "#B9B9B9"  # aliases: text, subtle, fg
light = "#F7F7F7"       # alias: accent
border = "#525252"      # aliases: overlay, muted, dim
```

Hex values can be `#RRGGBB`, `#RGB`, or without the leading `#`.

### Fonts

```toml
[font]
family = "Mononoki Nerd Font Propo"
size = 13
# path = "~/.local/share/fonts/custom.ttf"  # optional explicit font file
```

`family` is loaded through fontconfig (`fc-match`), and `path` can point to a
specific font file (with fontconfig fallback). The bar height, module widths,
and tooltip sizes adapt to the configured font size.

### General

```toml
[general]
height = 28
output = "DP-1"        # optional; CLI OUTPUT argument takes precedence
tooltip_delay_ms = 350
```
