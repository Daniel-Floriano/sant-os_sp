# The trimmed image (sant_os.trim.enable, on by default): a sealed, firmware-like system.
# Everything here only removes things. Set sant_os.trim.enable = false to get the full NixOS
# image back exactly as it was.
{ config, lib, pkgs, ... }:

let
  # Only the firmware this handheld can use: the Realtek 8821CS Wi-Fi and Bluetooth chip. The panel's
  # init sequences are already compiled into the kernel. (The default is all of linux-firmware, ~840 MB.)
  spFirmware = pkgs.runCommand "sp-firmware" { } ''
    cd ${pkgs.linux-firmware}/lib/firmware
    mkdir -p $out/lib/firmware
    cp -r --parents rtw88/rtw8821c* rtl_bt/rtl8821c* $out/lib/firmware/ 2>/dev/null || true
  '';
in
lib.mkIf config.sant_os.trim.enable {
  hardware.enableRedistributableFirmware = lib.mkForce false;
  hardware.firmware = lib.mkForce [ spFirmware ];

  # No updating itself on the device: no Nix, no nixos-rebuild and the other installer tools.
  # (New versions arrive as a new SD image, like firmware.)
  nix.enable = false;
  systemd.services.register-nix-paths.enable = false;
  system.disableInstallerTools = true;
  system.switch.enable = false;

  # No Perl at boot: users and /etc are set up by systemd tools instead.
  services.userborn.enable = true;
  system.etc.overlay.enable = true;
  system.etc.overlay.mutable = true;

  # Things a sealed handheld never uses.
  security.sudo.enable = false;
  programs.command-not-found.enable = false;
  programs.nano.enable = false;
  environment.stub-ld.enable = false;
  boot.enableContainers = false;
  services.lvm.enable = false;
  boot.bcache.enable = false;
  boot.supportedFilesystems = lib.mkForce [ "vfat" "ext4" ];
  xdg = { mime.enable = false; icons.enable = false; sounds.enable = false; menus.enable = false; autostart.enable = false; };
  fonts.fontconfig.cache32Bit = false;
  documentation.man.enable = false;
  programs.ssh.systemd-ssh-proxy.enable = false;
  security.polkit.enable = lib.mkForce false;     # cage gets the screen and buttons through logind; polkit is not needed
}
