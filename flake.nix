{
  description = "Local code search, call graphs and architecture checks";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      forAllSystems = lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        rec {
          default = warlock-toolchain;
          warlock-toolchain = pkgs.callPackage ./nix/package.nix { };
          warlock-ui = pkgs.callPackage ./nix/ui.nix { inherit warlock-toolchain; };
        }
      );

      overlays.default = final: _prev: {
        warlock-toolchain = final.callPackage ./nix/package.nix { };
        warlock-ui = final.callPackage ./nix/ui.nix { };
      };

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
