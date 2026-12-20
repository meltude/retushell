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

Colors accept CSS color strings via `csscolorparser`: `#RGB`, `#RRGGBB`,
`#RGBA`, `#RRGGBBAA`, `rgb()`, `hsl()`, `oklch()`, named colors, and so on.

### Style tokens

```toml
[style]
border_width = 1
corner_radius = 0
underline_height = 2
module_padding_x = 10
module_padding_y = 2
workspace_padding_x = 8
workspace_min_width = 24
tooltip_padding_x = 10
tooltip_padding_y = 8
tray_menu_padding = 6
tray_menu_item_padding = 10
# hover_background = "#5f5f5f"
# pressed_background = "#6d6d6d"
# disabled_foreground = "#525252"
```

These tokens control bar/module spacing, workspace sizing, tooltip and tray menu
padding, borders, and rounded corners. If unset, `hover_background` and
`pressed_background` are derived from `colors.border` using `palette`
(lightened by 8% and 16%), and `disabled_foreground` defaults to
`colors.border`. State colors accept the same CSS color syntax.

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

### MPRIS popup

```toml
[mpris]
# width = 380              # optional, defaults to font-based width
# height = 191             # optional, defaults to font-based height
padding = 12
show_player = false
show_album = true
show_progress = true
show_controls = true
close_on_unfocused = false
```

Controls the popup opened by clicking the MPRIS module. `width`/`height` are
in pixels and default to a size derived from the font size; `padding` is the
inner padding. `show_*` toggle the corresponding fields/sections, and
`close_on_unfocused` closes the popup when it loses keyboard focus.

### Clock

```toml
[clock]
format = " %I:%M %p"
alt_format = " %A | %e %B"
```

Both use chrono `strftime` format specifiers. Clicking the clock toggles
between `format` and `alt_format`.

### Audio and network actions

```toml
[audio]
volume_step = 1                    # percent per scroll wheel tick (1-100)
mixer_command = "foot -e wiremix"  # left click on the volume module

[network]
click_command = "foot -e iwctl"    # left click on the network module
```

Commands are run through `sh -c`, so arguments and shell syntax are supported.

### Tray

```toml
[tray]
icon_size = 13
spacing = 10
```

### Intervals

```toml
[intervals]
clock_ms = 500
system_ms = 1000
network_ms = 3000
audio_ms = 500
audio_description_ms = 10000
```

All intervals are in milliseconds and must be between 50 and 3600000.
