# retushell

A small Waybar replacement built with [`iced_layershell`](https://crates.io/crates/iced_layershell)
and iced 0.14, matching the layout and styling of `waybar.nix` + `palette.nix`.

## What it implements

| Waybar module | retushell behaviour |
| --- | --- |
| `sway/workspaces` | Sway IPC; shows workspaces on the bar's output, active workspace has the 2px underline, click switches workspace (`swaymsg workspace <name>`) |
| `mpris` | MPRIS over D-Bus; `` playing / `󰐊` paused, hidden when nothing is playing/paused |
| `sway/window` | Focused window title from the Sway tree, centered |
| `sway/mode` | Binding mode from Sway IPC, hidden while `default` |
| `clock` | ` 12-hour time`; click toggles ` Weekday \| Day Month` (`format-alt`); hover shows the month calendar tooltip |
| `pulseaudio` | Volume/mute via `wpctl`, scroll wheel changes volume by 1%, click launches `foot -e wiremix`; hover shows the sink description |
| `cpu` | `/proc/stat` usage, `{usage}% `; hover shows usage |
| `memory` | `/proc/meminfo` usage, `{}% `; hover shows usage |
| `tray` | StatusNotifierItem watcher over D-Bus; 13px icons with 10px spacing, primary/secondary/context clicks |
| `network` | Default route + Wi-Fi signal from `/proc/net/wireless`; `󰤯`–`󰤨`, `󰀂` ethernet, `󰤮` disconnected; click launches `foot -e iwctl`; hover shows SSID/frequency from iwd plus live down/up rates (or “Disconnected”) |
| `sway/language` | Active keyboard layout short name (`us`, `ru`, …) from Sway IPC; hover shows the layout |

Styling follows `waybar/style.css`:

- 3440/any-width, 28px tall top layer surface with exclusive zone 28
- background `#101010`, text `#B9B9B9`, 1px bottom border `#525252`
- font `Mononoki Nerd Font Propo` 13px
- `2px 10px` module padding and transparent workspace buttons with a 2px active underline

Fonts are loaded both from the system font set and explicitly via `fc-match` for
`Mononoki Nerd Font Propo`, so Nerd Font icons render correctly.

Hover tooltips are rendered as transparent-input overlay layer surfaces with a
350ms hover delay, so they never steal pointer focus from the bar.

Not implemented: host-drawn DBusMenu popups for tray right-click. Tray
right-click still sends the SNI `ContextMenu` call.

## Build

### With Nix

```sh
nix build .#retushell
./result/bin/retushell                # bar on the focused output
./result/bin/retushell DP-1           # pin to a specific Sway output

# or run without linking to ./result
nix run .

# development shell (Rust, just, pkg-config, wayland, libxkbcommon)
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
just nix-build   # nix build .#retushell
just nix-run     # run ./result/bin/retushell
just dev         # enter the Nix dev shell
just clean       # cargo clean + remove ./result
```

Runtime requirements:

- A Sway session with `SWAYSOCK` in the environment
- `wpctl` (WirePlumber) for the volume module
- `foot` for the configured `on-click` actions (wiremix / iwctl)
- A session D-Bus for MPRIS and the tray watcher
- `iwd` / `net.connman.iwd` on the system bus (optional, for SSID and
  frequency in the network tooltip; falls back to the interface name)
- `Mononoki Nerd Font Propo` installed (fontconfig)

On NixOS you can build it inside a dev shell that provides `pkg-config`,
`wayland`, `libxkbcommon` and a C compiler (needed by `smithay-client-toolkit`),
or package it with `rustPlatform.buildRustPackage` using `Cargo.lock`.

## Integrate with the existing Sway setup

Add this repo as a flake input (for example
`inputs.retushell.url = "path:/path/to/retushell";`), set
`retushell = inputs.retushell.packages.${pkgs.system}.default;`, and replace
the waybar service in `waybar.nix` with a unit pointing at the retushell
binary, keeping the same `sway-session.target` guards:

```nix
systemd.user.services.retushell = {
  description = "retushell status bar";
  wantedBy = [ "sway-session.target" ];
  partOf = [ "sway-session.target" ];
  after = [ "sway-session.target" ];
  unitConfig.ConditionEnvironment = "WAYLAND_DISPLAY";
  serviceConfig = {
    Type = "simple";
    ExecStart = "${retushell}/bin/retushell";
    Restart = "on-failure";
    RestartSec = "3s";
  };
};
```
