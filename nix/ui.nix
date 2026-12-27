{
  lib,
  stdenv,
  rustPlatform,
  installShellFiles,
  makeWrapper,
  libGL,
  libx11,
  libxcursor,
  libxi,
  libxkbcommon,
  libxrandr,
  vulkan-loader,
  wayland,
  warlock-toolchain,
}:

rustPlatform.buildRustPackage {
  pname = "warlock-ui";
  inherit (warlock-toolchain) version src;

  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [
    installShellFiles
    makeWrapper
  ];

  cargoBuildFlags = [
    "--bin"
    "warlock-ui"
  ];

  doCheck = false;

  postInstall = ''
    installManPage man/warlock-ui.1
  '';

  # winit and wgpu dlopen these.
  postFixup =
    lib.optionalString stdenv.hostPlatform.isLinux ''
      patchelf $out/bin/warlock-ui --add-rpath ${
        lib.makeLibraryPath [
          libGL
          libx11
          libxcursor
          libxi
          libxkbcommon
          libxrandr
          vulkan-loader
          wayland
        ]
      }
    ''
    + ''
      wrapProgram $out/bin/warlock-ui \
        --set-default WARLOCK_BUNDLE ${warlock-toolchain}
    '';

  meta = warlock-toolchain.meta // {
    description = "Native GUI for exploring Warlock graphs and findings";
    mainProgram = "warlock-ui";
  };
}
