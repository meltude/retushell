# retushell

A small Wayland status bar built with [`iced_layershell`](https://crates.io/crates/iced_layershell)
and iced 0.14. The layout and palette are fixed to match the original
`waybar.nix` + `palette.nix` setup.

## Layout

- 28px top layer bar on the active output (or `OUTPUT` argument)
- Left: workspaces, MPRIS
- Center: focused window title
- Right: mode, clock, volume, CPU, memory, tray, network, language
- Font: Mononoki Nerd Font Propo 13px
- Colors: `#101010` background, `#B9B9B9` foreground, `#F7F7F7` highlight,
  `#525252` border

Pressing a workspace switches to it with Sway IPC. Clicking the clock toggles
its time/date formats. Clicking volume launches `foot -e wiremix`; scrolling
changes volume with `wpctl`. Clicking network launches `foot -e iwctl`.
Tooltips cover clock/calendar, network, language, volume, CPU, and memory.
MPRIS has a player popup with album art, progress seek, controls, shuffle/loop,
and a multi-player picker. The tray supports SNI icons, DBusMenu context menus,
and submenus.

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
development headers plus a C compiler.

### With just

```sh
just build       # cargo build --release
just run         # build and run ./target/release/retushell
just check       # cargo check
just test        # cargo test
just fmt         # cargo fmt
just clippy      # cargo clippy --all-targets -- -D warnings
just ci          # fmt-check + clippy + test
just diagnose    # build and print environment/tool paths
just clean       # cargo clean + remove ./result
```

## CLI

```sh
retushell [OUTPUT]
retushell --diagnose     # print environment and executable paths
retushell --version
retushell --help
```

There is no configuration file. All layout, styling, intervals, and actions
are built in.

## Nix integration

The flake exposes Home Manager and Hjem modules:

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
programs.retushell.enable = true;
# programs.retushell.package = ...;
# programs.retushell.service.enable = false;
```

Example Hjem usage (inside a user entry):

```nix
hjem.users.alice.programs.retushell.enable = true;
```

The systemd user service starts with `graphical-session.target` and uses
`ConditionEnvironment=WAYLAND_DISPLAY`; ensure Sway imports
`WAYLAND_DISPLAY` into the systemd user manager (for example
`dbus-update-activation-environment --systemd WAYLAND_DISPLAY SWAYSOCK`) or the
unit will remain inactive.

A standalone unit file is also available at
[`contrib/retushell.service`](./contrib/retushell.service).

Screenshots and GIFs can be placed in
[`docs/screenshots/`](./docs/screenshots/README.md).
