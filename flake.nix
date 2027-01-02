{
  description = "Hemorrhagic — minimal native Wayland (wlr-layer-shell) desktop launcher (headless Blood daemon + thin Rust wl_shm UI)";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
  };

  outputs = {
    self,
    nixpkgs,
  }: let
    system = "x86_64-linux";
    pkgs = import nixpkgs {inherit system;};
    inherit (pkgs) lib;

    # Blood pre-alpha v0.0.30 prebuilt Linux x86_64 toolchain (blood + std-store).
    blood = pkgs.stdenv.mkDerivation {
      pname = "blood";
      version = "0.0.30";

      src = pkgs.fetchurl {
        url = "https://github.com/anomalyco/blood/releases/download/v0.0.30/blood-0.0.30-linux-x86_64.tar.gz";
        sha256 = "634709a5df3dcea0b6922ad6d48c426cfe92987f1457c4a13e678ab4915cf1ab";
      };

      nativeBuildInputs = [pkgs.autoPatchelfHook];
      buildInputs = [
        pkgs.stdenv.cc.cc.lib
        pkgs.zlib
        pkgs.zstd
        pkgs.libxml2
        pkgs.ncurses
      ];

      sourceRoot = ".";
      dontConfigure = true;
      dontBuild = true;

      installPhase = ''
        runHook preInstall
        mkdir -p $out/libexec/blood $out/bin
        if [ -f ./blood ]; then
          cp -a ./* $out/libexec/blood/
        else
          top="$(find . -maxdepth 2 -name blood -type f -printf '%h\n' | head -n 1)"
          cp -a "$top"/. $out/libexec/blood/
        fi
        chmod +x $out/libexec/blood/blood
        ln -s ../libexec/blood/blood $out/bin/blood
        if [ -f $out/libexec/blood/blood-dev ]; then
          chmod +x $out/libexec/blood/blood-dev
          ln -s ../libexec/blood/blood-dev $out/bin/blood-dev
        fi
        runHook postInstall
      '';
    };

    clangPkg = pkgs.llvmPackages_20.clang;
    lldPkg = pkgs.llvmPackages_20.lld;

    # Fixed-output derivation caching Blood's locked package tree (`fuzzy` + `walk` only).
    bloodDeps = pkgs.stdenvNoCC.mkDerivation {
      pname = "hemorrhagic-blood-deps";
      version = "0.1.0";
      dontUnpack = true;
      dontFixup = true;

      nativeBuildInputs = [
        blood
        pkgs.git
        pkgs.cacert
      ];

      outputHashAlgo = "sha256";
      outputHashMode = "recursive";
      outputHash = "sha256-mYNSijK1RKOz1fjrVRmPeT9f5sz9Ex7XxH3EvZJ7AfY=";

      buildPhase = ''
        export HOME="$TMPDIR/home"
        export XDG_CACHE_HOME="$TMPDIR/cache"
        export SSL_CERT_FILE="${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt"
        mkdir -p "$HOME" "$XDG_CACHE_HOME" work
        cp ${./package.blood} work/package.blood
        cp ${./package.lock} work/package.lock
        (cd work && blood pkg fetch)
      '';

      installPhase = ''
        mkdir -p "$out/blood/v1"
        cp -a "$XDG_CACHE_HOME/blood/v1/pkgs" "$out/blood/v1/pkgs"
        rm -rf "$out/blood/v1/pkgs/git" "$out/blood/v1/pkgs/ffi-symbols"
      '';
    };

    hemorrhagicSrc = lib.cleanSourceWith {
      src = ./.;
      filter = path: type: let
        name = baseNameOf path;
      in
        type == "regular" && (lib.hasSuffix ".blood" name || name == "package.lock");
    };

    hemorrhagicUiSrc = lib.cleanSourceWith {
      src = lib.cleanSource ./ui-rs;
      filter = path: type:
        !(type == "directory" && baseNameOf path == "target");
    };

    # Thin resident Wayland (`wlr-layer-shell` + `wl_shm`) UI frontend.
    hemorrhagicUi = pkgs.rustPlatform.buildRustPackage {
      pname = "hemorrhagic-ui";
      version = "0.1.0";
      src = hemorrhagicUiSrc;
      cargoLock.lockFile = ./ui-rs/Cargo.lock;

      nativeBuildInputs = [pkgs.pkg-config];
      buildInputs = [
        pkgs.wayland
        pkgs.libxkbcommon
      ];
      # Supply a minimal check-only font so cosmic-text unit tests run in the pure sandbox.
      nativeCheckInputs = [pkgs.dejavu_fonts];
      preCheck = ''
        export HOME="$TMPDIR/test-home"
        mkdir -p "$HOME/.local/share"
        ln -s "${pkgs.dejavu_fonts}/share/fonts" "$HOME/.local/share/fonts"
      '';

      meta = {
        description = "Thin resident wl_shm Wayland UI frontend for hemorrhagic-daemon";
        mainProgram = "hemorrhagic-ui";
        platforms = ["x86_64-linux"];
      };
    };

    hemorrhagicPkg = pkgs.stdenvNoCC.mkDerivation {
      pname = "hemorrhagic";
      version = "0.1.0";
      src = hemorrhagicSrc;

      nativeBuildInputs = [
        blood
        clangPkg
        lldPkg
      ];

      buildPhase = ''
        runHook preBuild
        export HOME="$TMPDIR/home"
        export XDG_CACHE_HOME="$TMPDIR/cache"
        export BLOOD_CC="${clangPkg}/bin/clang"
        mkdir -p "$HOME" "$XDG_CACHE_HOME/blood/v1"
        cp -r "${bloodDeps}/blood/v1/pkgs" "$XDG_CACHE_HOME/blood/v1/pkgs"
        chmod -R u+w "$XDG_CACHE_HOME"

        blood --frozen check .
        blood --frozen test .
        blood --frozen build --release -o "$TMPDIR/hemorrhagic-daemon"
        runHook postBuild
      '';

      installPhase = ''
        runHook preInstall
        install -Dm755 "$TMPDIR/hemorrhagic-daemon" "$out/libexec/hemorrhagic-daemon"
        ln -s "${hemorrhagicUi}/bin/hemorrhagic-ui" "$out/libexec/hemorrhagic-ui"
        mkdir -p "$out/bin"
        cat > "$out/bin/hemorrhagic" <<EOF
        #!/bin/sh
        export HEMORRHAGIC_UI_BIN="$out/libexec/hemorrhagic-ui"
        export PATH="${pkgs.poppler-utils}/bin\''${PATH:+:\$PATH}"
        exec "$out/libexec/hemorrhagic-daemon" "\$@"
        EOF
        chmod +x "$out/bin/hemorrhagic"
        runHook postInstall
      '';

      meta = {
        description = "Minimal native Wayland (wlr-layer-shell) desktop launcher (headless Blood daemon + thin Rust wl_shm UI)";
        mainProgram = "hemorrhagic";
        platforms = ["x86_64-linux"];
      };
    };
  in {
    packages.${system} = {
      hemorrhagic = hemorrhagicPkg;
      default = hemorrhagicPkg;
    };

    nixosModules.default = {
      config,
      lib,
      ...
    }: let
      cfg = config.programs.hemorrhagic;
    in {
      options.programs.hemorrhagic = {
        enable = lib.mkEnableOption "Hemorrhagic native Wayland launcher";
        package = lib.mkOption {
          type = lib.types.package;
          default = self.packages.${system}.default;
          description = "Hemorrhagic package to install.";
        };
      };

      config = lib.mkIf cfg.enable {
        environment.systemPackages = [cfg.package];
      };
    };

    devShells.${system}.default = pkgs.mkShell {
      packages = [
        blood
        clangPkg
        lldPkg
        pkgs.cargo
        pkgs.rustc
        pkgs.pkg-config
        pkgs.wayland
        pkgs.wayland.dev
        pkgs.libxkbcommon
        pkgs.libxkbcommon.dev
        pkgs.git
        pkgs.hyperfine
        pkgs.poppler-utils
      ];

      BLOOD_CC = "${clangPkg}/bin/clang";
    };
  };
}
