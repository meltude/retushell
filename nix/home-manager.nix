self:
{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.programs.retushell;
in {
  options.programs.retushell = {
    enable = lib.mkEnableOption "retushell status bar";

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.retushell;
      description = "The retushell package to use.";
    };

    settings = lib.mkOption {
      type = lib.types.attrs;
      default = {};
      example = {
        general.height = 28;
        colors.background = "#101010";
      };
      description = "TOML settings written to ~/.config/retushell/config.toml.";
    };

    service.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Whether to install the retushell systemd user service.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [cfg.package];

    xdg.configFile."retushell/config.toml" = lib.mkIf (cfg.settings != {}) {
      source = (pkgs.formats.toml {}).generate "retushell-config.toml" cfg.settings;
    };

    systemd.user.services = lib.mkIf cfg.service.enable {
      retushell = {
        Unit = {
          Description = "retushell Wayland status bar";
          PartOf = ["graphical-session.target"];
          After = ["graphical-session.target"];
          ConditionEnvironment = "WAYLAND_DISPLAY";
        };
        Service = {
          ExecStart = "${cfg.package}/bin/retushell";
          Restart = "on-failure";
          RestartSec = 2;
        };
        Install = {
          WantedBy = ["graphical-session.target"];
        };
      };
    };
  };
}
