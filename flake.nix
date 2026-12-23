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
      packages = forAll (
        pkgs:
        let
          # One of the servers: nothing to see or hear, so few libraries.
          server =
            name:
            pkgs.rustPlatform.buildRustPackage {
              pname = name;
              version = "0.1.0";
              src = ./.;
              cargoLock.lockFile = ./Cargo.lock;
              cargoBuildFlags = [
                "--package"
                name
              ];
              nativeBuildInputs = [ pkgs.pkg-config ];
              buildInputs = with pkgs; [
                aws-lc
                sqlite
                zstd
              ];
              doCheck = false;
              meta = meta // {
                mainProgram = name;
              };
            };
          meta.license = pkgs.lib.licenses.agpl3Plus;
        in
        rec {
          # (Named in full, as FoxDen/core adds these to its own packages.)
          # A world to join, and the master server (accounts and the public
          # list).
          superbrick-server = server "superbrick-server";
          superbrick-master = server "superbrick-master";
          # The game for browsers, for the master server's `--game`. It uses
          # the master server at `master`.
          superbrick-web = pkgs.lib.makeOverridable (
            { master }:
            pkgs.stdenv.mkDerivation {
              pname = "superbrick-web";
              version = "0.1.0";
              src = ./.;
              cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
              nativeBuildInputs = with pkgs; [
                brotli
                cargo
                lld
                rustPlatform.cargoSetupHook
                rustc
                wasm-bindgen-cli
              ];
              env = {
                SUPERBRICK_MASTER = master;
                CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_LINKER = "lld";
                # Building the standard library anew isn't for stable Rust,
                # unless told so.
                RUSTC_BOOTSTRAP = 1;
              };
              # A Rust that has its standard library's source, whose
              # dependencies come with it.
              preBuild = ''
                rust=$NIX_BUILD_TOP/rust
                mkdir -p $rust/lib/rustlib/src/rust
                cp -rs --no-preserve=mode ${pkgs.rustc.unwrapped}/lib $rust/
                tar -xzf ${pkgs.rustc.src} -C $rust/lib/rustlib/src/rust \
                  --strip-components=1 --wildcards '*/library'
                printf '#!%s\nexec %s --sysroot %s "$@"\n' \
                  ${pkgs.runtimeShell} ${pkgs.rustc.unwrapped}/bin/rustc $rust > rustc
                chmod +x rustc
                export RUSTC=$PWD/rustc
                vendor=$NIX_BUILD_TOP/cargo-vendor-dir
                chmod u+w $vendor
                for crate in $rust/lib/rustlib/src/rust/library/vendor/*/; do
                  cp -r $crate $vendor/std-$(basename $crate)
                done
              '';
              buildPhase = ''
                runHook preBuild
                patchShebangs web/build.sh
                web/build.sh
                runHook postBuild
              '';
              installPhase = ''
                runHook preInstall
                mkdir $out
                cp -r web/{index.html,main.js,worker.js,pkg} $out/
                # Beside each file, for the server to send instead.
                find $out -type f -size +1k -exec brotli --best --keep {} +
                runHook postInstall
              '';
              inherit meta;
            }
          ) { master = "https://bricks.doridian.net"; };
          # The game (client with its server built in), native.
          default = superbrick;
          superbrick = pkgs.rustPlatform.buildRustPackage {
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
            meta = meta // {
              mainProgram = "superbrick";
            };
            postFixup = ''
              wrapProgram $out/bin/superbrick \
                --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)}
            '';
          };
        }
      );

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
