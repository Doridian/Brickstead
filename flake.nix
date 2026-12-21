{
  description = "SuperBrick development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { nixpkgs, ... }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
    in {
      devShells = forAll (pkgs:
        let
          # Loaded at runtime via dlopen by winit / wgpu.
          runtimeLibs = with pkgs; [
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
        in {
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
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
            VK_LAYER_PATH = "${pkgs.vulkan-validation-layers}/share/vulkan/explicit_layer.d";
          };
        });
    };
}
