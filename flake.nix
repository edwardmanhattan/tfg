{
  description = "TFG console, built with Nix for base Debian";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.11";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      packages.${system} = {
        tfg = pkgs.callPackage ./nix/tfg.nix { };
        cage = pkgs.cage;
        mesa = pkgs.mesa;
        vulkan-loader = pkgs.vulkan-loader;
        wayland = pkgs.wayland;
        grim = pkgs.grim;
        default = self.packages.${system}.tfg;
      };
    };
}
