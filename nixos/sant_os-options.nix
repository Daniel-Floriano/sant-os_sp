# The switches of the Sant OS image.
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
    display = lib.mkOption {
      type = lib.types.enum [ "kiosk" "console" ];
      default = "kiosk";
      description = ''
        How Sant OS reaches the screen. "kiosk": the foot terminal, full screen under the cage
        kiosk compositor, with real fonts (OpenDyslexic Mono), colour emoji and sixel pictures.
        "console": the bare Linux text console (the fallback; 512-glyph font, no colour emoji).
      '';
    };
    trim.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        A sealed, firmware-like image: only the handheld's own firmware, no Nix or update tools,
        no Perl, sudo or other tools a handheld never uses (see trim.nix). false = the full NixOS image.
      '';
    };
    network.enable = lib.mkEnableOption ''
      networking (Wi-Fi and DHCP). Off: the image is offline, like firmware. The kernel keeps its
      network support, so turning this on later is a one-line change'';
    games.enable = lib.mkEnableOption ''
      native games (see games.nix): PortMaster-style ports (recompiled and decompiled games) run
      as they come from the root of the files card, through a built-in port runner. No emulators
      and no PortMaster. Adds the GPU driver (Mesa, Panfrost only), SDL2, sound, 7-Zip, gptokeyb
      and the sant_play launcher, about 60 MB'';
  };
}
