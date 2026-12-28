{
  lib,
  rustPlatform,
  callPackage,
  installShellFiles,
  nodejs-slim,
}:

let
  adapters = {
    csharp = callPackage ./adapters/csharp.nix { };
    go-semantic = callPackage ./adapters/go-semantic.nix { };
    rust = callPackage ./adapters/rust.nix { };
    typescript = callPackage ./adapters/typescript.nix { };
  };

  binaries = [
    "lexicon"
    "arcana"
    "cerberus"
    "pitlord"
    "scribe"
    "warlock"
    "warlock-mcp"
  ];
in
rustPlatform.buildRustPackage {
  pname = "warlock-toolchain";
  version = (lib.importTOML ../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.lock
      ../Cargo.toml
      ../arcana
      ../archivist
      ../cerberus
      ../lexicon
      ../lexicon-cli
      ../man
      ../pitlord
      ../skills
      ../warlock-cli
      ../warlock-mcp
      ../warlock-operations
      ../warlock-ui
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;

  nativeBuildInputs = [ installShellFiles ];

  # The binaries record their own path (`arcana sync --register`,
  # `warlock-mcp init`), so a PATH wrapper would be bypassed later.
  postPatch = ''
    substituteInPlace lexicon/src/adapters/typescript/mod.rs \
      --replace-fail 'OsString::from("node")' 'OsString::from("${lib.getExe nodejs-slim}")'
  '';

  cargoBuildFlags = lib.concatMap (name: [
    "--bin"
    name
  ]) binaries;

  # The test suite needs the Go, .NET and Node toolchains; upstream CI runs it.
  doCheck = false;

  # $out is a Warlock bundle: `bin/` with `adapters/` beside it. Tools reject
  # links that leave the bundle, so the adapters are copied.
  postInstall = ''
    mkdir $out/adapters
    ${lib.concatStrings (
      lib.mapAttrsToList (name: adapter: ''
        cp -r ${adapter}/libexec/${name} $out/adapters/${name}
      '') adapters
    )}
    install -Dm644 skills/lexicon-arcana/SKILL.md $out/skills/lexicon-arcana/SKILL.md
    installManPage ${lib.concatMapStringsSep " " (name: "man/${name}.1") binaries}
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck
    for tool in arcana cerberus pitlord scribe warlock warlock-mcp; do
      $out/bin/$tool --version | grep -F "$version"
    done
    $out/bin/lexicon version | grep -F "$version"
    runHook postInstallCheck
  '';

  passthru = { inherit adapters; };

  meta = {
    description = "Local code search, call graphs and architecture checks";
    homepage = "https://github.com/Lokee86/warlock-toolchain";
    license = lib.licenses.asl20;
    platforms = lib.platforms.unix;
    mainProgram = "warlock";
  };
}
