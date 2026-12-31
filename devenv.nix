{
  pkgs,
  lib,
  ...
}: let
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
      # Copy extracted toolchain preserving `std-store/` beside `blood`.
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

  # Native Linux libraries required by Blood's `pkg/ui` (Wayland, XCB, text shaping, Vulkan).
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

  # Blood's external-FFI header sandbox trusts `<cc_prefix>/include` and `<cc_prefix>/lib/clang`
  # (canonicalized via realpath). Materialize system + UI C headers directly under this wrapper's
  # prefix in `/nix/store` so `pkg/ui`'s C sources pass confinement cleanly on NixOS.
  wgpuClang = pkgs.stdenvNoCC.mkDerivation {
    pname = "wgpu-clang";
    version = "20.1.8";
    dontUnpack = true;
    dontConfigure = true;
    dontBuild = true;

    installPhase = ''
      runHook preInstall
      mkdir -p $out/bin $out/include $out/lib/clang

      # Copy Clang's own builtin headers under $out/lib/clang/<ver>/include
      cp -rL ${clangUnwrapped.lib}/lib/clang/. $out/lib/clang/
      chmod -R u+w $out/lib/clang
      clang_ver="$(ls -1 $out/lib/clang | head -n 1)"

      # Copy glibc, kernel, Wayland, XCB, xkbcommon, FreeType, HarfBuzz, Fontconfig, Vulkan, and wgpu headers
      for pkg in ${lib.concatStringsSep " " uiHeaderPkgs}; do
        if [ -d "$pkg/include" ]; then
          cp -rnL "$pkg/include/." $out/include/
          chmod -R u+w $out/include
        fi
      done

      cat > $out/bin/wgpu-clang <<EOF
      #!/bin/sh
      # Pure version/config probes pass through untouched so Blood keeps incremental caches active.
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
        ${lib.concatMapStringsSep " \\\n        " (d: "-L${d} -Wl,-rpath,${d}") uiLibDirs} \\
        "\$@"
      EOF
      chmod +x $out/bin/wgpu-clang
      runHook postInstall
    '';
  };
in {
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

  env = {
    BLOOD_CC = "${wgpuClang}/bin/wgpu-clang";
    WGPU_NATIVE_DIR = "${wgpuNative}";
    LD_LIBRARY_PATH = lib.makeLibraryPath uiDevLibs + ":${wgpuNative}/lib:/run/opengl-driver/lib";
    PKG_CONFIG_PATH = lib.makeSearchPathOutput "dev" "lib/pkgconfig" uiDevLibs;
  };

  scripts = {
    check.exec = "blood check .";
    test.exec = "blood test .";
    build-release.exec = "blood build --release -o ./hemorrhagic";
    bench.exec = "blood build --release -o ./hemorrhagic && ./hemorrhagic --bench";
    run-launcher.exec = "blood build --release -o ./hemorrhagic && ./hemorrhagic";
    run-daemon.exec = "blood build --release -o ./hemorrhagic && ./hemorrhagic daemon";
    toggle-launcher.exec = "./hemorrhagic toggle";
  };

  enterShell = ''
    # Avoid Mesa probing the virtual-DRM (virtio) ICD on bare-metal AMD GPUs
    # (silences harmless vdrm stderr noise and trims Vulkan init time).
    if [ -z "''${VK_DRIVER_FILES:-}" ] && [ -f /run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json ]; then
      export VK_DRIVER_FILES=/run/opengl-driver/share/vulkan/icd.d/radeon_icd.x86_64.json
    fi
    export MALLOC_ARENA_MAX="''${MALLOC_ARENA_MAX:-2}"
    export MALLOC_MMAP_THRESHOLD_="''${MALLOC_MMAP_THRESHOLD_:-131072}"
    export MALLOC_TRIM_THRESHOLD_="''${MALLOC_TRIM_THRESHOLD_:-131072}"
    echo "hemorrhagic devenv ready ($(blood --version 2>/dev/null || echo blood))"
  '';
}
