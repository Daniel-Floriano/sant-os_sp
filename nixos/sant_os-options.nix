# The two switches of the Sant OS image.
{ lib, ... }:
{
  options.sant_os = {
    impl = lib.mkOption {
      type = lib.types.enum [ "c" "rust" "bash" ];
      default = "c";
      description = ''
        Which build of the Sant OS program goes on the image: "c" (c/), "rust" (rust/, pkgs/sant_os-rust.nix)
        or "bash" (the original prototype, sant-os.sh). All three install the same command, sant_os.
      '';
    };
    network.enable = lib.mkEnableOption ''
      networking (Wi-Fi and DHCP). Off: the image is offline, like firmware. The kernel keeps its
      network support, so turning this on later is a one-line change'';
  };
}
