{
  description = "Hemorrhagic — minimal native Wayland (wlr-layer-shell) desktop launcher written in Blood";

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

    # Blood pre-alpha v0.0.26 prebuilt Linux x86_64 toolchain (blood + std-store).
    blood = pkgs.stdenv.mkDerivation {
      pname = "blood";
      version = "0.0.26";

      src = pkgs.fetchurl {
        url = "https://github.com/anomalyco/blood/releases/download/v0.0.26/blood-0.0.26-linux-x86_64.tar.gz";
        sha256 = "48d8559540831112ae35d5699db990eec5176566eee8e3ac29505fd34e62c1e6";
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

    # wgpu-native v29.0.1.1 required by Blood's `pkg/ui` Vulkan/Wayland renderer.
    wgpuNative = pkgs.stdenv.mkDerivation {
      pname = "wgpu-native";
      version = "29.0.1.1";

      src = pkgs.fetchurl {
        url = "https://github.com/gfx-rs/wgpu-native/releases/download/v29.0.1.1/wgpu-linux-x86_64-release.zip";
        sha256 = "95a4d90c071005a98d03eab348beaa6b07e16eb00d1dcdb9f8348f75eb97ec5a";
      };

      nativeBuildInputs = [
        pkgs.unzip
        pkgs.autoPatchelfHook
      ];
      appendRunpaths = [
        "${lib.getLib pkgs.vulkan-loader}/lib"
        "/run/opengl-driver/lib"
      ];
      buildInputs = [
        pkgs.stdenv.cc.cc.lib
        pkgs.vulkan-loader
        pkgs.wayland
        pkgs.libxcb
        pkgs.libxkbcommon
      ];

      sourceRoot = ".";
      dontConfigure = true;
      dontBuild = true;

      installPhase = ''
        runHook preInstall
        mkdir -p $out/include $out/lib
        cp -a include/. $out/include/
        cp -a lib/. $out/lib/
        runHook postInstall
      '';
    };

    clangPkg = pkgs.llvmPackages_20.clang;
    clangUnwrapped = pkgs.llvmPackages_20.clang-unwrapped;
    lldPkg = pkgs.llvmPackages_20.lld;

    uiDevLibs = [
      pkgs.wayland
      pkgs.libxcb
      pkgs.libxkbcommon
      pkgs.freetype
      pkgs.harfbuzz
      pkgs.fontconfig
      pkgs.vulkan-loader
    ];

    uiHeaderPkgs = [
      pkgs.glibc.dev
      pkgs.linuxHeaders
      pkgs.xorgproto
      pkgs.libxau.dev
      pkgs.libxdmcp.dev
      pkgs.libpng.dev
      pkgs.zlib.dev
      pkgs.bzip2.dev
      pkgs.brotli.dev
      pkgs.expat.dev
      pkgs.glib.dev
      pkgs.wayland.dev
      pkgs.libxcb.dev
      pkgs.libxkbcommon.dev
      pkgs.freetype.dev
      pkgs.harfbuzz.dev
      pkgs.fontconfig.dev
      pkgs.vulkan-headers
      wgpuNative
    ];

    uiLibDirs =
      ["${wgpuNative}/lib"]
      ++ map (p: "${lib.getLib p}/lib") uiDevLibs;

    # Confinement-compatible Clang wrapper exposing system + wgpu C headers under one store prefix.
    wgpuClang = pkgs.stdenvNoCC.mkDerivation {
      pname = "wgpu-clang";
      version = "20.1.8";
      dontUnpack = true;
      dontConfigure = true;
      dontBuild = true;

      installPhase = ''
        runHook preInstall
        mkdir -p $out/bin $out/include $out/lib/clang

        cp -rL ${clangUnwrapped.lib}/lib/clang/. $out/lib/clang/
        chmod -R u+w $out/lib/clang
        clang_ver="$(ls -1 $out/lib/clang | head -n 1)"

        for pkg in ${lib.concatStringsSep " " uiHeaderPkgs}; do
          if [ -d "$pkg/include" ]; then
            cp -rnL "$pkg/include/." $out/include/
            chmod -R u+w $out/include
          fi
        done

        cat > $out/bin/wgpu-clang <<EOF
        #!/bin/sh
        if [ "\$1" = "--version" ] || [ "\$1" = "-v" ]; then
          exec ${clangPkg}/bin/clang "\$@"
        fi
        exec ${clangPkg}/bin/clang \\
          -nostdinc \\
          -DUI_LINUX_HAS_WGPU=1 \\
          -isystem "$out/lib/clang/$clang_ver/include" \\
          -isystem "$out/include" \\
          -isystem "$out/include/freetype2" \\
          -isystem "$out/include/harfbuzz" \\
          ${lib.concatMapStringsSep " \\\n          " (d: "-L${d} -Wl,-rpath,${d}") uiLibDirs} \\
          "\$@"
        EOF
        chmod +x $out/bin/wgpu-clang
        runHook postInstall
      '';
    };

    # Fixed-output derivation caching Blood's locked package tree + provenance receipts.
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
      outputHash = "sha256-eWNxPfKLderjqLVB9m+IMzflA3bfjMZNzmVDSfitgM0=";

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

    hemorrhagicPkg = pkgs.stdenvNoCC.mkDerivation {
      pname = "hemorrhagic";
      version = "0.1.0";
      src = hemorrhagicSrc;

      nativeBuildInputs = [
        blood
        wgpuClang
        clangPkg
        lldPkg
        pkgs.pkg-config
      ];

      buildPhase = ''
        runHook preBuild
        export HOME="$TMPDIR/home"
        export XDG_CACHE_HOME="$TMPDIR/cache"
        export BLOOD_CC="${wgpuClang}/bin/wgpu-clang"
        export WGPU_NATIVE_DIR="${wgpuNative}"
        export LD_LIBRARY_PATH="${lib.makeLibraryPath uiDevLibs}:${wgpuNative}/lib"
        mkdir -p "$HOME" "$XDG_CACHE_HOME/blood/v1"
        cp -r "${bloodDeps}/blood/v1/pkgs" "$XDG_CACHE_HOME/blood/v1/pkgs"
        chmod -R u+w "$XDG_CACHE_HOME"

        blood --frozen check .
        blood --frozen test .
        blood --frozen build --release -o "$TMPDIR/hemorrhagic"
        runHook postBuild
      '';

      installPhase = ''
        runHook preInstall
        install -Dm755 "$TMPDIR/hemorrhagic" "$out/bin/.hemorrhagic-unwrapped"
        cat > "$out/bin/hemorrhagic" <<EOF
        #!/bin/sh
        if [ -z "\''${VK_DRIVER_FILES:-}" ] && [ -f /run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json ]; then
          export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json
        fi
        export MALLOC_ARENA_MAX="\''${MALLOC_ARENA_MAX:-2}"
        export MALLOC_MMAP_THRESHOLD_="\''${MALLOC_MMAP_THRESHOLD_:-131072}"
        export MALLOC_TRIM_THRESHOLD_="\''${MALLOC_TRIM_THRESHOLD_:-131072}"
        export PATH="${pkgs.poppler-utils}/bin\''${PATH:+:\$PATH}"
        export LD_LIBRARY_PATH="${lib.getLib pkgs.vulkan-loader}/lib:/run/opengl-driver/lib\''${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}"
        exec "$out/bin/.hemorrhagic-unwrapped" "\$@"
        EOF
        chmod +x "$out/bin/hemorrhagic"
        runHook postInstall
      '';

      meta = {
        description = "Minimal native Wayland (wlr-layer-shell) desktop launcher written in Blood";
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
      packages =
        [
          blood
          wgpuNative
          wgpuClang
          clangPkg
          lldPkg
          pkgs.pkg-config
          pkgs.git
          pkgs.hyperfine
          pkgs.vulkan-headers
          pkgs.vulkan-tools
          pkgs.wayland-protocols
          pkgs.poppler-utils
        ]
        ++ uiDevLibs
        ++ map lib.getDev (lib.filter (p: p ? dev) uiDevLibs);

      BLOOD_CC = "${wgpuClang}/bin/wgpu-clang";
      WGPU_NATIVE_DIR = "${wgpuNative}";
      LD_LIBRARY_PATH = lib.makeLibraryPath uiDevLibs + ":${wgpuNative}/lib:/run/opengl-driver/lib";
      PKG_CONFIG_PATH = lib.makeSearchPathOutput "dev" "lib/pkgconfig" uiDevLibs;

      shellHook = ''
        if [ -z "''${VK_DRIVER_FILES:-}" ] && [ -f /run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json ]; then
          export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json
        fi
        export MALLOC_ARENA_MAX="''${MALLOC_ARENA_MAX:-2}"
        export MALLOC_MMAP_THRESHOLD_="''${MALLOC_MMAP_THRESHOLD_:-131072}"
        export MALLOC_TRIM_THRESHOLD_="''${MALLOC_TRIM_THRESHOLD_:-131072}"
      '';
    };
  };
}
