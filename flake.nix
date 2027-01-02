{
  description = "Brickstead development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      inherit ((lib.importTOML ./Cargo.toml).workspace.package) version;
      # What was built for this version. Only at its tag, where the release
      # workflow adds it: anywhere else everything is built from source.
      release = if lib.pathExists ./release.json then lib.importJSON ./release.json else null;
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
          # The file `name` of this release, unpacked.
          released =
            pname: name:
            pkgs.stdenvNoCC.mkDerivation {
              inherit pname version meta;
              src = pkgs.fetchurl {
                url = "${release.url}/${name}";
                sha256 = release.files.${name};
              };
              # (Left to itself Nix would go into a folder that's alone in it.)
              dontUnpack = true;
              installPhase = "mkdir $out && tar -xf $src -C $out";
              dontFixup = true;
            };
          # The release's servers, which are static, run on x86-64.
          released-server =
            name:
            if release != null && pkgs.stdenv.hostPlatform.system == "x86_64-linux" then
              (released name "${name}-${version}-x86_64-linux.tar.xz").overrideAttrs {
                meta = meta // {
                  mainProgram = name;
                };
              }
            else
              server name;
          # One of the servers: nothing to see or hear, so few libraries.
          server =
            name:
            pkgs.rustPlatform.buildRustPackage {
              pname = name;
              inherit version;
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
          # A world to join, and the hub (accounts and the public
          # list).
          brickstead-server = released-server "brickstead-server";
          brickstead-hub = released-server "brickstead-hub";
          # The game for browsers, for the hub's `--game`. It uses
          # the hub at `hub`.
          brickstead-web =
            if release != null then
              released "brickstead-web" "brickstead-web-${version}.tar.xz"
            else
              brickstead-web-source;
          brickstead-web-source = pkgs.lib.makeOverridable (
            { hub }:
            pkgs.stdenv.mkDerivation {
              pname = "brickstead-web";
              inherit version;
              src = ./.;
              cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
              nativeBuildInputs = with pkgs; [
                binaryen
                brotli
                cargo
                lld
                rustPlatform.cargoSetupHook
                rustc
                wasm-bindgen-cli
              ];
              env = {
                BRICKSTEAD_HUB = hub;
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
                patchShebangs web/build.sh web/pack.sh web/changelog.sh
                web/build.sh
                runHook postBuild
              '';
              installPhase = ''
                runHook preInstall
                mkdir $out
                web/pack.sh $out
                # Beside each file, for the server to send instead.
                find $out -type f ! -name '*.webp' ! -name '*.ogg' -size +1k -exec brotli --best --keep {} +
                runHook postInstall
              '';
              inherit meta;
            }
          ) { hub = "https://bricks.doridian.net"; };
          # The game (client with its server built in), native.
          default = brickstead;
          brickstead = pkgs.rustPlatform.buildRustPackage {
            pname = "brickstead";
            inherit version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [
              "--package"
              "brickstead-client"
            ];
            # cpal (sound) links ALSA, gilrs (gamepads) libudev; saves are
            # compressed with zstd; HTTPS (to the hub) uses AWS-LC,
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
              mainProgram = "brickstead";
            };
            postFixup = ''
              wrapProgram $out/bin/brickstead \
                --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath (runtimeLibs pkgs)}
            '';
          };
        }
      );

      devShells = forAll (pkgs: {
        # What tools/release/build.sh builds for all systems with. (The macOS
        # SDK is the one nixpkgs gets from Apple.)
        release = pkgs.mkShellNoCC {
          packages = with pkgs; [
            binaryen
            cargo-zigbuild
            cmake
            icoutils
            libicns
            librsvg
            llvmPackages.lld
            llvmPackages.llvm
            pkgsCross.mingwW64.stdenv.cc
            pkg-config
            rcodesign
            rustup
            squashfsTools
            stdenv.cc
            wasm-bindgen-cli
            zig
            zip
          ];
          CLANG = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
          MACOS_SDK = pkgs.pkgsCross.aarch64-darwin.apple-sdk_15.src;
          MINGW_PTHREADS = pkgs.pkgsCross.mingwW64.windows.pthreads;
          PKG_CONFIG_PATH = lib.makeSearchPathOutput "dev" "lib/pkgconfig" [
            pkgs.alsa-lib
            pkgs.udev
          ];
          APPIMAGE_RUNTIME = pkgs.fetchurl {
            url = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64";
            hash = "sha256-L8qLRDySUQ8Ug6iD9gBhrQm0a5eLJjHIB82HOkfsJg0=";
          };
        };
        # What tools/release/finish.sh signs and packs with: little, as it's
        # what's near the keys.
        finish = pkgs.mkShellNoCC {
          packages = with pkgs; [
            brotli
            curl
            jq
            jsign
            openssl
            osslsigncode
            xxd
            xz
          ];
          # What signatures for Windows come from in the end, to check ours.
          MICROSOFT_ROOT = pkgs.runCommand "microsoft-identity-verification-root-2020.pem" {
            src = pkgs.fetchurl {
              name = "microsoft-identity-verification-root-2020.crt";
              url = "https://www.microsoft.com/pkiops/certs/Microsoft%20Identity%20Verification%20Root%20Certificate%20Authority%202020.crt";
              hash = "sha256-U2fyDHreDivKeQkVBW0Ia3IMM8H6KiZhrPeH4ykuEnA=";
            };
          } "${pkgs.openssl}/bin/openssl x509 -inform DER -in $src -out $out";
        };
        default = pkgs.mkShell {
          packages = with pkgs; [
            rustup
            cargo-deny
            # cpal (sound) links ALSA, gilrs (gamepads) libudev.
            pkg-config
            alsa-lib
            udev
            wasm-bindgen-cli
            binaryen
            vulkan-tools
            vulkan-validation-layers
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (runtimeLibs pkgs);
          VK_LAYER_PATH = "${pkgs.vulkan-validation-layers}/share/vulkan/explicit_layer.d";
        };
      });
    };
}
