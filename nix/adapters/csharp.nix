{
  lib,
  buildDotnetModule,
  dotnetCorePackages,
}:

let
  dotnet-runtime = dotnetCorePackages.runtime_10_0;
in
buildDotnetModule {
  pname = "lexicon-csharp";
  version = "0.3.0"; # ADAPTER_VERSION in lexicon/src/adapters/csharp/mod.rs

  src = ../../lexicon/adapters/csharp;
  projectFile = "Lexicon.CSharp.csproj";
  # Regenerate with:
  #   nix build .#warlock-toolchain.adapters.csharp.fetch-deps
  #   ./result nix/adapters/csharp-deps.json
  nugetDeps = ./csharp-deps.json;

  dotnet-sdk = dotnetCorePackages.sdk_10_0;
  inherit dotnet-runtime;
  useAppHost = false;
  dotnetFlags = [
    "-p:UseAppHost=false"
    # Upstream targets net8.0 and rolls forward. Targeting the SDK's own
    # framework avoids fetching the .NET 8 reference packs.
    "-p:TargetFramework=net10.0"
  ];

  # The stock wrapper overrides DOTNET_ROOT, which the adapter uses to find the
  # SDK of the project being analyzed.
  dontDotnetFixup = true;
  postInstall = ''
    makeWrapper ${lib.getExe dotnet-runtime} $out/libexec/csharp/lexicon-csharp \
      --add-flags $out/lib/lexicon-csharp/lexicon-csharp.dll
  '';

  meta.license = lib.licenses.asl20;
}
