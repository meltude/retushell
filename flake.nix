{
  description = "retushell - an iced-layershell layer shell program";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system nixpkgs.legacyPackages.${system});

      mkRetushell =
        pkgs:
        pkgs.rustPlatform.buildRustPackage {
          pname = "retushell";
          version = "0.1.0";

          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              ./Cargo.toml
              ./Cargo.lock
              ./src
              ./tests
              ./config.example.toml
            ];
          };

          cargoLock = {
            lockFile = ./Cargo.lock;
          };

          nativeBuildInputs = with pkgs; [
            pkg-config
            makeWrapper
          ];

          buildInputs = with pkgs; [
            libxkbcommon
            wayland
          ];

          postFixup = ''
            wrapProgram $out/bin/retushell \
              --prefix LD_LIBRARY_PATH : ${
                pkgs.lib.makeLibraryPath [
                  pkgs.wayland
                  pkgs.libxkbcommon
                ]
              }
          '';

          meta = with pkgs.lib; {
            description = "A waybar-compatible sway status bar built with iced-layershell";
            license = licenses.mit;
            mainProgram = "retushell";
            platforms = platforms.linux;
          };
        };
    in
    {
      homeManagerModules = {
        retushell = import ./nix/home-manager.nix self;
        default = self.homeManagerModules.retushell;
      };

      hjemModules = {
        retushell = import ./nix/hjem.nix self;
        default = self.hjemModules.retushell;
      };

      packages = forAllSystems (
        system: pkgs:
        let
          retushell = mkRetushell pkgs;
        in
        {
          inherit retushell;
          default = retushell;
        }
      );

      apps = forAllSystems (
        system: _pkgs:
        let
          retushell = self.packages.${system}.retushell;
        in
        {
          default = {
            type = "app";
            program = "${retushell}/bin/retushell";
          };
          retushell = {
            type = "app";
            program = "${retushell}/bin/retushell";
          };
        }
      );

      devShells = forAllSystems (
        system: pkgs:
        let
          retushell = mkRetushell pkgs;
        in
        {
          default = pkgs.mkShell {
            inputsFrom = [ retushell ];
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath [
              pkgs.wayland
              pkgs.libxkbcommon
            ];
            packages = with pkgs; [
              cargo
              rustc
              rustfmt
              clippy
              just
              pkg-config
              libxkbcommon
              wayland
            ];
          };
        }
      );
    };
}
