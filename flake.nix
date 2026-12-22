{
  description = "SuperBrick development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
      # Loaded at runtime via dlopen by winit / wgpu.
      runtimeLibs =
        pkgs: with pkgs; [
          vulkan-loader
          wayland
          libxkbcommon
          libX11
          libXcursor
          libXi
          libXrandr
          alsa-lib
          udev
        ];
    in
    {
      packages = forAll (pkgs: {
        # The game (client with its server built in), native.
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "superbrick";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [
            "--package"
            "superbrick-client"
          ];
          # cpal (sound) links ALSA, gilrs (gamepads) libudev; saves are
          # compressed with zstd; HTTPS (to the master server) uses AWS-LC,
          # which nixpkgs has Rust packages take from the system.
          nativeBuildInputs = with pkgs; [
            pkg-config
            makeWrapper
          ];
          buildInputs = with pkgs; [
            alsa-lib
            aws-lc
            udev
            zstd
          ];
          # Tested by the Rust check.
          doCheck = false;
          postFixup = ''
            wrapProgram $out/bin/superbrick \
              --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)}
          '';
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            rustup
            # cpal (sound) links ALSA, gilrs (gamepads) libudev.
            pkg-config
            alsa-lib
            udev
            wasm-bindgen-cli
            vulkan-tools
            vulkan-validation-layers
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
          VK_LAYER_PATH = "${pkgs.vulkan-validation-layers}/share/vulkan/explicit_layer.d";
        };
      });
    };
}
