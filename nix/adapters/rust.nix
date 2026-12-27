{ lib, rustPlatform }:

rustPlatform.buildRustPackage {
  pname = "lexicon-rust-adapter";
  version = "0.6.1"; # ADAPTER_VERSION in lexicon/src/adapters/rust/mod.rs

  src = ../../lexicon/adapters/rust;
  cargoLock.lockFile = ../../lexicon/adapters/rust/Cargo.lock;

  # Tests exercise fixture workspaces through cargo metadata.
  doCheck = false;

  postInstall = ''
    install -Dm755 $out/bin/lexicon-rust-adapter $out/libexec/rust/lexicon-rust
    rm -r $out/bin
  '';

  meta.license = lib.licenses.asl20;
}
