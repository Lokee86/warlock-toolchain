{
  lib,
  buildNpmPackage,
  importNpmLock,
}:

let
  src = ../../lexicon/adapters/typescript;
in
buildNpmPackage {
  pname = "lexicon-typescript-adapter";
  inherit (lib.importJSON (src + "/package.json")) version;
  inherit src;

  npmDeps = importNpmLock { npmRoot = src; };
  inherit (importNpmLock) npmConfigHook;

  installPhase = ''
    runHook preInstall
    npm prune --omit=dev
    mkdir -p $out/libexec/typescript
    cp -r dist node_modules package.json $out/libexec/typescript
    runHook postInstall
  '';

  meta.license = lib.licenses.asl20;
}
