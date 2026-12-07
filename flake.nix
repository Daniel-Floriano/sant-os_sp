{
  description = "Sant OS on the Anbernic RG35XX SP: NixOS built from the ROCKNIX H700 recipe";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    # ROCKNIX: where the U-Boot patches and defconfig, the kernel patch set, the device trees and
    # the panel firmware come from. flake.lock pins the exact commit.
    rocknix = { url = "github:ROCKNIX/distribution/next"; flake = false; };

    # Upstream U-Boot, the version ROCKNIX's patches were written for.
    uboot-src = { url = "github:u-boot/u-boot/v2026.01"; flake = false; };

    # Linux, the version ROCKNIX's H700 patch set currently targets (ROCKNIX next, projects/ROCKNIX/packages/linux/package.mk, H700 case).
    linux-src = { url = "https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-7.3.5.tar.xz"; flake = false; };
  };

  outputs = { self, nixpkgs, rocknix, uboot-src, linux-src }:
    let
      system = "aarch64-linux";
      sp = nixpkgs.lib.nixosSystem {
        inherit system;
        specialArgs = { inherit rocknix uboot-src linux-src; };
        modules = [ ./nixos/sp.nix ];
      };
      # The same image with the other builds of the Sant OS program (sant_os.impl, see nixos/sant_os-options.nix).
      withImpl = impl: (sp.extendModules { modules = [ { sant_os.impl = impl; } ]; }).config.system.build.sdImage;
      # The fallback display: the bare Linux text console instead of the cage + foot kiosk.
      withConsole = (sp.extendModules { modules = [ { sant_os.display = "console"; } ]; }).config.system.build.sdImage;
    in {
      nixosConfigurations.sp = sp;

      # Which ROCKNIX patches and panel files the kernel build picked up (used by the CI report).
      lib.santInfo = sp.config.boot.kernelPackages.kernel.santInfo;

      packages.${system} = {
        default = sp.config.system.build.sdImage;
        sdImage = sp.config.system.build.sdImage;          # the C build (the default)
        sdImage-c = withImpl "c";
        sdImage-bash = withImpl "bash";
        sdImage-console = withConsole;
        sant_os-c = sp.pkgs.callPackage ./pkgs/sant_os-c.nix { };
      } // nixpkgs.lib.optionalAttrs (builtins.pathExists ./pkgs/sant_os-rust.nix) {
        sdImage-rust = withImpl "rust";
        sant_os-rust = sp.pkgs.callPackage ./pkgs/sant_os-rust.nix { };
        uboot = sp.pkgs.callPackage ./pkgs/uboot.nix { inherit rocknix uboot-src; };
        kernel = sp.config.boot.kernelPackages.kernel;
      };
    };
}
