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
just test        # cargo test
just fmt         # cargo fmt
just clippy      # cargo clippy --all-targets -- -D warnings
just ci          # fmt-check + clippy + test
just diagnose    # build and print resolved config/tools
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
`pulseaudio`, `microphone`, `battery`, `cpu`, `memory`, `tray`, `network`,
`language`, plus any `[custom.<name>]` module as `custom.<name>`. Waybar-style
names (`sway/workspaces`, `sway/window`, `sway/mode`, `sway/language`) are
accepted as aliases; `mic`/`bat` are short aliases for microphone/battery.
Hidden modules (no MPRIS player, default Sway mode, empty tray, no focused
window, no battery/microphone) collapse without leaving gaps.

Urgent Sway workspaces use `style.urgent_foreground`.

### Custom modules

Define any number of custom modules in `[custom.<name>]` and reference them as
`custom.<name>` (or `custom:<name>`) in the module lists:

```toml
[custom.weather]
command = "curl -s 'wttr.in/?format=1'"
interval_ms = 600000
click_command = "foot -e 'curl wttr.in'"
```

The command runs through `sh -c`; its first non-empty stdout line is displayed.
`interval_ms` defaults to 30000 and is validated like other intervals.
Commands are killed after 5 seconds (including child processes) and stdout is
bounded so a stuck or noisy command cannot hang the bar. `click_command` is
optional and runs on left click in a detached process without inherited stdio.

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
tooltip_max_width = 320
urgent_foreground = "#E06C75"
# hover_background = "#5f5f5f"
# pressed_background = "#6d6d6d"
# disabled_foreground = "#525252"
```

These tokens control bar/module spacing, workspace sizing, tooltip and tray menu
padding, tooltip wrapping width, borders, and rounded corners. If unset,
`hover_background` and `pressed_background` are derived from `colors.border`
using `palette` (lightened by 8% and 16%), and `disabled_foreground` defaults to
`colors.border`. State colors accept the same CSS color syntax. Tooltip text
wraps at `tooltip_max_width` pixels.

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

Validate a config without launching the bar, or inspect the resolved
environment and executable paths:

```sh
retushell --validate-config
retushell --validate-config --config ~/.config/retushell/config.toml
retushell --diagnose
retushell --version
```

The config file is watched while retushell runs. Valid changes reload
automatically; invalid edits are logged and ignored while the previous config
stays active. Styles, colors, modules, popup options, click commands, and clock
formats apply live. Changed clock/system/audio intervals and custom module
definitions restart their workers with the new settings (stale custom-module
updates from the previous generation are ignored). `general.height`,
`general.output`, and font changes are startup-only: they are reported in the
log and the running values are kept until retushell is restarted.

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
show_art = true
art_size = 64
show_shuffle_loop = true
show_player_picker = true
close_on_unfocused = false
```

Controls the popup opened by clicking the MPRIS module. `width`/`height` are
in pixels and default to a size derived from the font size; `padding` is the
inner padding. `show_*` toggle the corresponding fields/sections, and
`close_on_unfocused` closes the popup when it loses keyboard focus. Album art
is loaded from local `file://` `mpris:artUrl` values. Click the progress bar to
seek, use the player picker when multiple players are running, and toggle
shuffle/loop with the extra controls.

### Clock

```toml
[clock]
format = " %I:%M %p"
alt_format = " %A | %e %B"
```

Both use chrono `strftime` format specifiers. Clicking the clock toggles
between `format` and `alt_format`.

### Audio, microphone, and module actions

```toml
[audio]
volume_step = 1                    # percent per scroll wheel tick (1-100)
mixer_command = "foot -e wiremix"  # left click on the volume module

[network]
click_command = "foot -e iwctl"    # left click on the network module

[battery]
warning = 20                       # warning threshold percentage
critical = 10                      # critical threshold percentage
# click_command = "foot -e btop"

[cpu]
# click_command = "foot -e btop"  # optional left click

[memory]
# click_command = "foot -e btop"  # optional left click
```

Commands are run through `sh -c`, so arguments and shell syntax are supported.
Scrolling the microphone module adjusts source volume; clicking toggles mute
with `wpctl`. Battery reads `/sys/class/power_supply` automatically and hides
when no battery is present.

### Nix integration

The flake exposes a Home Manager module and a Hjem module:

```nix
# Home Manager
inputs.retushell.homeManagerModules.default
```

```nix
# Hjem (add to hjem.extraModules)
inputs.retushell.hjemModules.default
```

Example Home Manager usage:

```nix
programs.retushell = {
  enable = true;
  settings = {
    general.height = 28;
    colors = {
      background = "#1e1e2e";
      foreground = "#cdd6f4";
      light = "#89b4fa";
      border = "#45475a";
    };
    style.corner_radius = 6;
  };
  service.enable = true;
};
```

Example Hjem usage (inside a user entry):

```nix
hjem.users.alice.programs.retushell = {
  enable = true;
  settings.general.height = 28;
  service.enable = true;
};
```

`settings` is rendered to `~/.config/retushell/config.toml` only when non-empty,
so leaving it unset does not overwrite a manually maintained config file. The
systemd user service starts with `graphical-session.target` and uses
`ConditionEnvironment=WAYLAND_DISPLAY`; ensure Sway imports
`WAYLAND_DISPLAY` into the systemd user manager (for example
`dbus-update-activation-environment --systemd WAYLAND_DISPLAY SWAYSOCK`) or the
unit will remain inactive.

A standalone unit file is also available at
[`contrib/retushell.service`](./contrib/retushell.service).

### Themes and screenshots

Ready-to-use theme snippets live in [`themes/`](./themes): Catppuccin Mocha,
Gruvbox Dark, and Tokyo Night. Copy one to `~/.config/retushell/config.toml` or
merge its `[colors]`/`[style]` sections into your config.

Screenshots and GIFs can be placed in
[`docs/screenshots/`](./docs/screenshots/README.md).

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
