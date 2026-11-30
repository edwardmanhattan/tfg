{ lib, stdenv, rustPlatform, fetchurl, makeWrapper, pkg-config, cmake
, libxkbcommon, wayland, vulkan-loader, libuv, curl, zlib, fontconfig, alsa-lib, dbus
, libxcb, libX11 }:

let
  # The same core the vendored crate pins in Cargo.toml's [package.metadata.mln].
  # Both files are fixed-output derivations: the sandbox never clones the
  # from-source tree with its 39 submodules.
  rev = "core-a33d3f00fb9dbf9117ce18edd799aa0ca5bcce5b";
  base = "https://github.com/maplibre/maplibre-native/releases/download/${rev}";

  core = fetchurl {
    url = "${base}/libmaplibre-native-core-amalgam-linux-x64-vulkan.a";
    hash = "sha256-1w8+vFt78eSnwstxNtxGwn1snG103US/TKjHZRgqaZA=";
  };
  headers = fetchurl {
    url = "${base}/maplibre-native-headers.tar.gz";
    hash = "sha256-f/uyMy7pjNoManRVLtywQoAE112jWVwwaCwqx9rGV5E=";
  };

  # The build tree is not deployment input. In particular the local target/
  # directory is multiple gigabytes and must not enter the store.
  src = lib.cleanSourceWith {
    src = ../.;
    filter = path: _:
      let
        rel = lib.removePrefix (toString ../. + "/") (toString path);
      in
        !(
          rel == "target"
          || rel == ".env"
          || lib.hasPrefix "target/" rel
          || lib.hasPrefix ".git/" rel
          || lib.hasSuffix "/target" rel
        );
  };
in
rustPlatform.buildRustPackage {
  pname = "tfg";
  version = "0.1.0";

  inherit src;

  # No git sources in Cargo.lock and no git overrides: all four [patch.crates-io]
  # entries are local paths in the source tree, so there is no outputHashes map.
  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ pkg-config cmake makeWrapper ];
  buildInputs = [
    libxkbcommon
    libxcb
    libX11
    wayland
    vulkan-loader
    libuv
    curl
    zlib
    fontconfig
    alsa-lib
    dbus
    stdenv.cc.cc.lib
  ];

  # The crate derives rustc's -l name from the library's file name. A store
  # path would put its hash prefix in that name, so stage both inputs under
  # their plain release names first.
  preBuild = ''
    mkdir -p "$TMPDIR/mln"
    cp ${core} "$TMPDIR/mln/libmaplibre-native-core-amalgam-linux-x64-vulkan.a"
    cp ${headers} "$TMPDIR/mln/maplibre-native-headers.tar.gz"
    export MLN_PRECOMPILE=1
    export MLN_CORE_LIBRARY_PATH="$TMPDIR/mln/libmaplibre-native-core-amalgam-linux-x64-vulkan.a"
    export MLN_CORE_LIBRARY_HEADERS_PATH="$TMPDIR/mln/maplibre-native-headers.tar.gz"
    # The source tree's .cargo/config.toml points at a developer checkout.
    # It does not exist in the sandbox and must not be consulted.
    export MLN_LOCAL_REPOSITORY=""
  '';

  # The gate is the built binary's --check-runtime and --probe-gpu, driven
  # against a display, not a package test.
  doCheck = false;

  meta = with lib; {
    description = "TFG presentation console";
    platforms = [ "x86_64-linux" ];
  };
}
