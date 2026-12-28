{ lib, buildGo126Module }:

# Matches upstream CI. Built with Go 1.27, the pinned x/tools v0.30.0 panics on
# some code when Go 1.27 is also on PATH.
buildGo126Module {
  pname = "lexicon-go-semantic";
  version = lib.trim (builtins.readFile ../../lexicon/adapters/go-semantic/VERSION);

  src = ../../lexicon/adapters/go-semantic;
  vendorHash = "sha256-0jh5KCpbVvMlNPFTSpP7Zbf/M8fJZNu9r1NSz7sLIv0=";

  # Tests load packages through the go command and expect module downloads.
  doCheck = false;

  postInstall = ''
    install -Dm755 $out/bin/go-semantic $out/libexec/go-semantic/lexicon-go-semantic
    install -m644 VERSION $out/libexec/go-semantic/VERSION
    rm -r $out/bin
  '';

  meta.license = lib.licenses.asl20;
}
