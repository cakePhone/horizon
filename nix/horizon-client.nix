# The game (horizon-client, with sound, controllers and Horizon's extras) and horizon-ctl, the tool
# that drives it (docs/agent-control.md). Start it with `horizon-client --resources DIR`, DIR being
# what horizon-prepare wrote.
{
  lib,
  stdenv,
  rustPlatform,
  cmake,
  pkg-config,
  callPackage,
  alsa-lib,
  udev,
  vulkan-loader,
  wayland,
  libxkbcommon,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
  version,
}:
let
  # wgpu and winit open these with dlopen, so the linker never records them.
  dlopened = [
    vulkan-loader
    wayland
    libxkbcommon
    libx11
    libxcursor
    libxi
    libxrandr
    libxcb
  ];
in
rustPlatform.buildRustPackage {
  pname = "horizon-client";
  inherit version;
  src = callPackage ./source.nix { };
  cargoLock.lockFile = ../Cargo.lock;

  cargoBuildFlags = [
    "--package=horizon-game"
    "--bin=horizon-client"
    "--package=horizon-ctl"
    "--bin=horizon-ctl"
  ];

  nativeBuildInputs = [ cmake pkg-config ];
  dontUseCmakeConfigure = true;
  # SDL is used for controllers. The game window is created by winit.
  env = lib.optionalAttrs stdenv.hostPlatform.isLinux {
    CARGO_FEATURE_NO_SDL_VIDEO = "1";
  };
  buildInputs = lib.optionals stdenv.hostPlatform.isLinux [
    alsa-lib
    udev
  ];

  doCheck = false;

  postFixup = lib.optionalString stdenv.hostPlatform.isLinux ''
    patchelf --add-rpath ${lib.makeLibraryPath dlopened} $out/bin/horizon-client
  '';

  meta = {
    description = "Horizon, Minecraft: Java Edition 26.3 rewritten in Rust, and horizon-ctl";
    homepage = "https://playhorizon.dev";
    license = lib.licenses.lgpl3Plus;
    mainProgram = "horizon-client";
    platforms = lib.platforms.linux ++ lib.platforms.darwin;
  };
}
