{ pkgs, username, ... }:

let
  pal = import ./palette.nix;
in
{
  hjem.users.${username} = {
    packages = with pkgs; [
      waybar
    ];

    xdg.config.files."waybar/config".source = (pkgs.formats.json { }).generate "waybar-config" [
      {
        layer = "top";
        height = 28;
        position = "top";

        modules-left = [
          "sway/workspaces"
          "mpris"
        ];
        modules-center = [
          "sway/window"
        ];
        modules-right = [
          "sway/mode"
          "clock"
          "pulseaudio"
          "cpu"
          "memory"
          "tray"
          "network"
          "sway/language"
        ];
        mpris = {
          format = "{status_icon} {artist} - {title}";
          format-stopped = "";
          status-icons = {
            playing = "";
            paused = "󰐊";
          };
        };
        "sway/workspaces" = {
          format = "{name}";
          all-outputs = false;
          disable-scroll = true;
        };
        tray = {
          icon-size = 13;
          spacing = 10;
        };

        clock = {
          format = " {:%I:%M %p}";
          format-alt = " {:%A | %e %B}";
          tooltip-format = "<big>{:%Y %B}</big>\n<tt><small>{calendar}</small></tt>";
        };
        cpu = {
          format = "{usage}% ";
        };
        memory = {
          format = "{}% ";
        };
        network = {
          format-icons = [
            "󰤯"
            "󰤟"
            "󰤢"
            "󰤥"
            "󰤨"
          ];
          format = "{icon}";
          format-wifi = "{icon}";
          format-ethernet = "󰀂";
          format-disconnected = "󰤮";
          tooltip-format-wifi = "{essid} ({frequency} GHz)\n⇣{bandwidthDownBytes}  ⇡{bandwidthUpBytes}";
          tooltip-format-ethernet = "⇣{bandwidthDownBytes}  ⇡{bandwidthUpBytes}";
          tooltip-format-disconnected = "Disconnected";
          interval = 3;
          on-click = "foot -e iwctl";
        };
        pulseaudio = {
          scroll-step = 1;
          format = "{icon} {volume}%";
          format-bluetooth = "{volume}% {icon}";
          format-muted = "";
          format-icons = {
            headphones = "";
            headset = "󰋎";
            phone = "";
            portable = "";
            car = "";
            default = [
              ""
              ""
            ];
          };
          on-click = "foot -e wiremix";
        };
      }
    ];

    # Was `programs.waybar.style`.
    xdg.config.files."waybar/style.css".text = ''
      @define-color base        #${pal.bg};
      @define-color surface     #${pal.bg};
      @define-color overlay     #${pal.dim};
      @define-color muted       #${pal.dim};
      @define-color subtle      #${pal.fg};
      @define-color text        #${pal.fg};

      * {
          border: none;
          font-family: "Mononoki Nerd Font Propo";
          font-size: 13px;
          min-height: 0;
      }

      window#waybar {
          background-color: @base;
          color: @text;
          border-bottom: 1px solid @overlay;
      }

      #workspaces {
          background-color: transparent;
          margin: 0;
          padding: 0;
          border: none;
      }

      #workspaces button {
          background-color: transparent;
          color: @text;
          border: none;
          border-radius: 0;
          border-bottom: 2px solid transparent;
      }

      #workspaces button.focused {
          background-color: transparent;
          color: @text;
          border-radius: 0;
          border-bottom: 2px solid @text;
      }

      #workspaces button.active {
          background: transparent;
          color: @text;
          border-radius: 0;
          border-bottom: 2px solid @text;
      }

      #workspaces button:hover {
          box-shadow: inherit;
          background-color: transparent;
          color: @text;
          border-radius: 0;
      }

      #workspaces button.active:hover {
          background: transparent;
          border-radius: 0;
      }

      #clock,
      #language,
      #pulseaudio,
      #bluetooth,
      #network,
      #memory,
      #cpu,
      #mpris,
      #tray {
          color: @text;
          padding: 2px 10px;
      }
      #pulseaudio.muted {
          color: @text;
      }

    '';
  };

  # Was `programs.waybar.systemd.enable`. Bound to sway-session.target,
  # which sway starts after importing the Wayland env, instead of
  # graphical-session.target, which sway activates too early (units
  # started there die on `cannot open display`).
  systemd.user.services.waybar = {
    description = "Waybar status bar";
    wantedBy = [ "sway-session.target" ];
    partOf = [ "sway-session.target" ];
    after = [ "sway-session.target" ];
    # Same guard home-manager's unit had: skip instead of crash-looping
    # if the Wayland env hasn't been imported (yet).
    unitConfig.ConditionEnvironment = "WAYLAND_DISPLAY";
    serviceConfig = {
      Type = "simple";
      ExecStart = "${pkgs.waybar}/bin/waybar";
      Restart = "on-failure";
      # Don't burn through the start limit in milliseconds if the
      # Wayland env isn't imported yet; sway also starts this unit
      # explicitly after its import-environment step.
      RestartSec = "3s";
    };
  };
}
