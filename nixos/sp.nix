# NixOS for the Anbernic RG35XX SP: boots to Sant OS on the built-in screen, driven by the buttons.
# Deliberately minimal: the network is off until asked for, and goes only through the VPN. Just boot, display, buttons, Sant OS.
{ config, lib, pkgs, modulesPath, rocknix, uboot-src, linux-src, ... }:

let
  uboot = pkgs.callPackage ../pkgs/uboot.nix { inherit rocknix uboot-src; };
  # kernelPatches = [ ] stops callPackage filling it with nixpkgs' own kernelPatches set.
  fonts = pkgs.callPackage ../pkgs/opendyslexic-mono-psf.nix { };
  kernel = pkgs.callPackage ../pkgs/kernel.nix {
    inherit rocknix linux-src;
    kernelPatches = [ ];
    bootLogo = "${fonts}/share/sant_os/splash.ppm";
  };
  santPad = pkgs.callPackage ../pkgs/sant-pad.nix { };
  # Sant OS itself: the C build, the Rust build or the Bash prototype (see sant_os-options.nix).
  rustPkg = ../pkgs/sant_os-rust.nix;
  santOs = {
    c = pkgs.callPackage ../pkgs/sant_os-c.nix { };
    rust = if builtins.pathExists rustPkg then pkgs.callPackage rustPkg { }
           else throw "sant_os.impl = \"rust\": pkgs/sant_os-rust.nix is not on this branch yet";
    bash = pkgs.writeScriptBin "sant_os" (builtins.readFile ../sant-os.sh);
  }.${config.sant_os.impl};

  toplevel = config.system.build.toplevel;

  # FAT has no "executable" mark, so the mount decides it for every file. With games on, files are
  # executable, as the games' programs on the cards need to be; otherwise nothing there can run.
  fmask = if config.sant_os.games.enable then "fmask=0022" else "fmask=0133";

  # Written to the SD card's FAT partition (readable on a Mac or PC) a few times after boot. If the
  # screen stays black but Linux is running, these files say why. See FLASH-AND-BOOT.md.
  bootlog = pkgs.writeShellScript "sant_os-bootlog" ''
    d=/boot/firmware
    mountpoint -q "$d" || exit 0
    for delay in 15 60 120; do      # not at 0 s: the SD card is busy booting then
      sleep "$delay"
      if [ "$delay" = 15 ]; then
        ${batteryLog} boot
        # How the last session ended: the whole journal of the boot before this one (from the root
        # partition, which a Mac cannot read), and the list of boots. A crash shows as a journal
        # that just stops; a clean switch-off ends with "Power key pressed" and the shutdown.
        journalctl --list-boots --no-pager > "$d/boots.txt" 2>&1
        journalctl -b -1 -o short-monotonic --no-pager > "$d/journal-previous.txt" 2>&1
        # A kernel crash (panic or oops) caught in memory and kept across the reboot (pstore).
        if ls /var/lib/systemd/pstore/* /sys/fs/pstore/* >/dev/null 2>&1; then
          cat /var/lib/systemd/pstore/*/* /sys/fs/pstore/* > "$d/kernel-crash.txt" 2>/dev/null
        fi
      fi
      dmesg > "$d/dmesg.txt" 2>&1
      cat /proc/bus/input/devices > "$d/input-devices.txt" 2>&1
      {
        echo "kernel: $(uname -a)"
        echo; echo "cmdline: $(cat /proc/cmdline)"
        echo; echo "--- /dev/input /dev/dri /dev/fb* ---"; ls -l /dev/input /dev/dri /dev/fb* 2>&1
        echo; echo "--- block devices ---"; lsblk 2>&1
        echo; echo "--- memory ---"; free -m 2>&1
        echo; echo "--- failed units ---"; systemctl --failed --no-pager 2>&1
        echo; echo "--- boot time ---"; systemd-analyze 2>&1
        echo; echo "--- slowest units ---"; systemd-analyze blame --no-pager 2>&1 | head -25
        echo; echo "--- what Sant OS waited for ---"; systemd-analyze critical-chain --no-pager cage-tty1.service 2>&1
      } > "$d/system-info.txt"
      if [ -r /proc/config.gz ]; then zcat /proc/config.gz > "$d/kernel-config.txt"; fi
      journalctl -b --no-pager > "$d/journal.txt" 2>&1
      sync
    done
  '';

  mkimage = "${pkgs.buildPackages.ubootTools}/bin/mkimage";

  # The volume keys (through sant-pad): every playback volume on the sound card, 5% a press.
  santVolume = pkgs.writeShellScriptBin "sant-volume" ''
    step=5%+; [ "$1" = down ] && step=5%-
    ${pkgs.alsa-utils}/bin/amixer -c 0 scontrols | ${pkgs.gnused}/bin/sed -n "s/^Simple mixer control '\(.*\)',\([0-9]*\)$/\1,\2/p" |
      while IFS= read -r ctl; do
        case $(${pkgs.alsa-utils}/bin/amixer -c 0 sget "$ctl" 2>/dev/null) in
          *pvolume*) ${pkgs.alsa-utils}/bin/amixer -q -c 0 sset "$ctl" "$step" unmute 2>/dev/null || ${pkgs.alsa-utils}/bin/amixer -q -c 0 sset "$ctl" "$step" ;;
        esac
      done
  '';

  # One line: the battery's charge, voltage and current, and whether a charger is in.
  batteryNow = pkgs.writeShellScript "sant_os-battery-now" ''
    cap=; for b in /sys/class/power_supply/*; do
      case $(cat $b/type 2>/dev/null) in
        Battery) cap=$(cat $b/capacity 2>/dev/null) st=$(cat $b/status 2>/dev/null)
                 uv=$(cat $b/voltage_now 2>/dev/null) ua=$(cat $b/current_now 2>/dev/null) ;;
        USB|Mains) [ "$(cat $b/online 2>/dev/null)" = 1 ] && usb=in ;;
      esac
    done
    echo "battery=''${cap:-?}% ''${st:-} volts=$(( ''${uv:-0} / 1000 ))mV current=$(( ''${ua:-0} / 1000 ))mA charger=''${usb:-out}"
  '';

  batteryLog = pkgs.writeShellScript "sant_os-battery-log" ''
    echo "$(${pkgs.coreutils}/bin/date '+%F %T') $1 $(${batteryNow}) sleep=$(cat /sys/power/mem_sleep 2>/dev/null)" >> /boot/firmware/battery-log.txt
    sync
  '';

  # ROCKNIX ships one device tree per panel revision of the SP. Default is the original panel;
  # an empty file named "panel-v2" on the SD card's FAT partition selects the v2 panel.
  dtbV1 = "sun50i-h700-anbernic-rg35xx-sp.dtb";
  dtbV2 = "sun50i-h700-anbernic-rg35xx-sp-v2-panel.dtb";

  # U-Boot script. Modeled on the boot.scr of the working RG35XX-H build (rg35xxh-debian13):
  # load the device tree, the kernel Image and the initrd from the first (FAT) partition, then booti.
  bootCmd = pkgs.writeText "sant_os-boot.cmd" ''
    # Sant OS boot script for the Anbernic RG35XX SP (H700)
    # Checkpoint: copy this script to checkpoint-1-uboot.txt, so the card shows U-Boot got this far.
    if fatload mmc 0:1 0x4f000000 boot.cmd; then fatwrite mmc 0:1 0x4f000000 checkpoint-1-uboot.txt ''${filesize}; fi
    setenv fdtfile ${dtbV1}
    if test -e mmc 0:1 panel-v2; then setenv fdtfile ${dtbV2}; fi
    setenv bootargs "init=${toplevel}/init ${lib.concatStringsSep " " config.boot.kernelParams}"
    fatload mmc 0:1 0x4a000000 dtbs/''${fdtfile}
    fatload mmc 0:1 0x42000000 Image
    fatload mmc 0:1 0x4b000000 initrd
    booti 0x42000000 0x4b000000:''${filesize} 0x4a000000
  '';
in
{
  imports = [ "${modulesPath}/installer/sd-card/sd-image.nix" ./sant_os-options.nix ./kiosk.nix ./trim.nix ./games.nix ./network.nix ];

  nixpkgs.hostPlatform = "aarch64-linux";
  system.stateVersion = "25.11";
  networking.hostName = "sant_os";

  # Native games (games.nix): ports run as they come, from a .sh at the files card's root.
  sant_os.games.enable = true;

  # Networking (network.nix): Wi-Fi off until asked for, everything out through the VPN or not at all.
  sant_os.network.enable = true;

  # ---- network: off unless sant_os.network.enable = true (then see network.nix) -------------
  # Offline like firmware: no DHCP client, no Wi-Fi, and the Wi-Fi drivers are kept from loading.
  # With the switch on, network.nix brings Wi-Fi (iwd, which does its own DHCP), the VPN with its
  # kill switch (its own nftables rules, in place of NixOS's firewall) and ad blocking.
  networking.useDHCP = false;
  networking.dhcpcd.enable = false;
  networking.wireless.enable = false;
  networking.firewall.enable = false;
  boot.blacklistedKernelModules = lib.mkIf (!config.sant_os.network.enable)
    [ "rtw88_8821cs" "rtw88_8821c" "rtw88_sdio" "rtw88_core" "bluetooth" "btusb" "hci_uart" ];

  # ---- kernel and boot -------------------------------------------------------------------
  boot.kernelPackages = pkgs.linuxPackagesFor kernel;
  boot.kernelParams = [
    "console=tty0"                      # the built-in screen
    "console=ttyS0,115200"              # the UART header, for debugging
    "earlycon=uart8250,mmio32,0x05000000"
    # Quiet boot: keep the screen clear for Sant OS. The full logs still go to the serial port and to
    # dmesg.txt / journal.txt on the SD card.
    "quiet"
    "udev.log_level=3"
    "systemd.show_status=false"
    "rd.systemd.show_status=false"
    # Splash: the "Sant OS" logo, drawn once in the middle of the screen until Sant OS starts.
    "fbcon=logo-count:1"
    "fbcon=logo-pos:center"
    "vt.global_cursor_default=0"        # no blinking "_" on the screen while it boots
  ];
  boot.consoleLogLevel = 3;             # errors only on the screen
  systemd.services.systemd-udev-settle.enable = false;   # nothing here needs to wait for every device
  boot.loader.grub.enable = false;
  boot.loader.generic-extlinux-compatible.enable = true;   # fallback boot path (see README)
  boot.initrd.includeDefaultModules = false;                # everything needed is built into the kernel
  # mkForce: the sd-image profile pulls in a long list of PC storage modules (3w-9xxx, ...) that
  # this kernel does not build, and the initrd build stops at the first missing one.
  boot.initrd.availableKernelModules = lib.mkForce [ ];
  boot.initrd.kernelModules = lib.mkForce [ ];

  # ---- boot time (system-info.txt, Dec 2026: 1.5 s kernel + 9.7 s initrd + 11.4 s to the kiosk) ----
  # The early-boot checkpoint (the FAT log written from the initrd) is gone: the kernel and SD card
  # are known to work, and it put the FAT driver and tools in the initrd. The root filesystem is not
  # fsck'd at every boot: ext4 replays its own journal when mounted (fsck took 2 s on every boot,
  # since the handheld is usually switched off without a shutdown).
  fileSystems."/".noCheck = true;
  # Offline: no clock sync, no DNS setup, and none of the daemons a server needs.
  networking.resolvconf.enable = config.sant_os.network.enable;
  services.timesyncd.enable = config.sant_os.network.enable;
  services.nscd.enable = false;
  system.nssModules = lib.mkForce [ ];
  systemd.oomd.enable = false;
  services.logrotate.enable = false;
  # NixOS's own "grow the root partition" fails here (it misreads the partition number); this one
  # runs once on the first boot, after Sant OS is up.
  sdImage.expandOnBoot = false;
  systemd.services.sant_os-grow-root = {
    description = "Sant OS: grow the root partition to fill the SD card (first boot only)";
    wantedBy = [ "multi-user.target" ];
    after = [ "cage-tty1.service" "local-fs.target" ];
    unitConfig.ConditionPathExists = "!/var/lib/sant_os/root-grown";
    path = [ pkgs.util-linux pkgs.e2fsprogs pkgs.coreutils ];
    serviceConfig = { Type = "oneshot"; Nice = 10; };
    script = ''
      part=$(readlink -f "$(findmnt -n -o SOURCE /)")
      name=$(basename "$part")
      num=$(cat /sys/class/block/$name/partition)
      disk=/dev/$(basename "$(readlink -f /sys/class/block/$name/..)")
      echo ",+," | sfdisk -N"$num" --no-reread "$disk"
      partx -u "$disk"
      resize2fs "$part"
      mkdir -p /var/lib/sant_os && touch /var/lib/sant_os/root-grown
    '';
  };

  # Used by the extlinux fallback; the boot.scr path picks the device tree itself.
  hardware.deviceTree = { enable = true; name = "allwinner/${dtbV1}"; };

  # ---- the screen: an 80x30 text console -------------------------------------------------
  # OpenDyslexic Mono (Daniel's choice), 8x16 so the screen stays 80x30.
  console = {
    # Console display: load the font in the initrd, so no text is ever drawn as "?". The kiosk
    # covers the console, so it skips this (2.6 s in the initrd on the handheld).
    earlySetup = config.sant_os.display == "console";
    keyMap = "us";
    font = "${fonts}/share/consolefonts/opendyslexic-mono-8x16.psf";
  };
  i18n.defaultLocale = "C.UTF-8";

  # ---- users and auto-start --------------------------------------------------------------
  users.users.player = {
    isNormalUser = true;
    uid = 1000;                             # fixed, so the SD cards can be mounted as player's
    group = "users";
    extraGroups = [ "wheel" "input" "video" ];
    initialPassword = "";
  };
  users.users.root.initialPassword = "";    # no network on this image; set real passwords before adding one
  security.sudo.wheelNeedsPassword = false;
  # Console display only: log in on tty1 and start Sant OS from the login shell (see kiosk.nix for the other way).
  services.getty.autologinUser = lib.mkIf (config.sant_os.display == "console") "player";
  # No login banner or hints on the screen before Sant OS starts.
  services.getty.greetingLine = "";
  services.getty.helpLine = lib.mkForce "";
  services.getty.extraArgs = [ "--noissue" "--nohostname" "--nohints" ];
  users.motd = "";

  environment.systemPackages = [ santOs santPad santVolume ] ++ lib.optional (!config.sant_os.trim.enable) pkgs.nano;
  environment.defaultPackages = lib.mkForce [ ];
  documentation.enable = false;

  # Sant OS on the main screen. Quitting it (q) drops to a shell.
  programs.bash.loginShellInit = lib.mkIf (config.sant_os.display == "console") ''
    if [ "$(tty)" = /dev/tty1 ]; then
      . /etc/sant_os/root.sh
      sant_os
    fi
  '';

  # The buttons become keyboard keys.
  # --log records every button press (with its real event code) in button-log.txt on the FAT partition.
  # ---- battery and sleep ---------------------------------------------------------------
  # Closing the lid or a short press of the power button puts the handheld to sleep; holding the
  # power button switches it off. sant-pad also puts it to sleep after 10 minutes with no button
  # pressed (not while focus mode plays, or while a game runs: sant-pad is stopped then).
  services.logind.settings.Login = {
    HandleLidSwitch = "suspend";
    HandleLidSwitchExternalPower = "suspend";
    HandlePowerKey = "suspend";
    HandlePowerKeyLongPress = "poweroff";
  };
  # battery-log.txt on the FAT partition: the battery level at every sleep and wake, so standby
  # drain can be measured (percent lost per hour asleep).
  systemd.services.sant_os-sleep-log = {
    description = "Sant OS: note the battery level at sleep and wake";
    wantedBy = [ "sleep.target" ];
    before = [ "sleep.target" ];
    unitConfig.StopWhenUnneeded = true;
    serviceConfig = { Type = "oneshot"; RemainAfterExit = true; ExecStart = "${batteryLog} sleep"; ExecStop = "${batteryLog} wake"; };
  };

  # Crash evidence on the root partition's journal (copied to journal-previous.txt at the next boot):
  # the journal reaches the card every 15 s instead of every 5 minutes, so a sudden power cut loses
  # little, and the battery is noted there every minute, so a battery that sags shows before the end.
  services.journald.settings.Journal.SyncIntervalSec = "15s";
  systemd.services.sant_os-battery-watch = {
    description = "Sant OS: note the battery in the journal every minute";
    wantedBy = [ "multi-user.target" ];
    serviceConfig = { Type = "simple"; Nice = 10; };
    script = "while :; do ${batteryNow}; sleep 60; done";
  };

  systemd.services.sant-pad = {
    description = "Sant OS: gamepad buttons as keyboard keys";
    wantedBy = [ "multi-user.target" ];
    wants = [ "boot-firmware.mount" ];
    after = [ "boot-firmware.mount" ];
    serviceConfig = {
      ExecStart = "${santPad}/bin/sant-pad --idle-suspend 600 --log /boot/firmware/button-log.txt";
      Environment = [ "SANT_VOLUME=${santVolume}/bin/sant-volume" "SANT_AWAKE=/run/user/1000/sant_os-awake" ];
      Restart = "always";
      RestartSec = 2;
    };
  };

  systemd.services.sant_os-bootlog = {
    description = "Sant OS: copy boot diagnostics to the SD card";
    wantedBy = [ "multi-user.target" ];
    wants = [ "boot-firmware.mount" ];
    after = [ "boot-firmware.mount" ];
    path = [ pkgs.util-linux pkgs.coreutils pkgs.gzip pkgs.procps config.systemd.package ];
    serviceConfig = {
      Type = "simple";
      ExecStart = bootlog;
    };
  };

  # ---- the SD card -----------------------------------------------------------------------
  # Partition 1 is FAT so you can read and write it from a Mac or PC: boot files, plus a
  # "sant-files" folder for your own files (that is Sant OS's root folder on the device).
  # Mounted as player's, so Sant OS can save its settings and reading places there.
  fileSystems."/boot/firmware".noCheck = true;  # no fsck of the FAT partition at every boot
  fileSystems."/boot/firmware".options = lib.mkForce [ "nofail" "uid=1000" "gid=100" fmask "dmask=0022" ];

  # The files card: a FAT32 or exFAT card in the second slot (TF2). Its whole card is Sant OS's
  # files folder; Sant OS keeps its state in a hidden ".sant_os" folder there. Without a card,
  # Sant OS uses the "sant-files" folder on the system card. A card put in after boot is mounted
  # too (the udev rule); restart Sant OS (Menu, or quit) to switch to it.
  fileSystems."/media/sant_files" = {
    device = "/dev/disk/by-path/platform-4022000.mmc-part1";
    fsType = "auto";
    options = [ "nofail" "x-systemd.device-timeout=3s" "uid=1000" "gid=100" fmask "dmask=0022"
                "iocharset=utf8" "noatime" ];
  };
  services.udev.extraRules = ''
    SUBSYSTEM=="block", ENV{ID_PATH}=="platform-4022000.mmc", ENV{ID_PART_ENTRY_NUMBER}=="1", ENV{SYSTEMD_WANTS}+="media-sant_files.mount"
  '';
  environment.etc."sant_os/root.sh".text = ''
    if grep -q " /media/sant_files " /proc/mounts; then SANT_ROOT=/media/sant_files
    else SANT_ROOT=/boot/firmware/sant-files; fi
    # Sant OS itself follows the card in and out while it runs (SANT_CARD), and keeps its
    # settings on the system card (SANT_HOME), whichever card holds the files.
    export SANT_ROOT SANT_CARD=/media/sant_files SANT_HOME=/boot/firmware/sant-files
  '';

  image.baseName = "sant_os-rg35xx-sp";

  sdImage = {
    compressImage = false;
    firmwareSize = 512;
    firmwarePartitionName = "SANT_OS";

    populateFirmwareCommands = ''
      mkdir -p ./firmware/dtbs ./firmware/sant-files
      cp ${toplevel}/kernel ./firmware/Image
      cp ${toplevel}/initrd ./firmware/initrd
      cp ${kernel}/dtbs/allwinner/${dtbV1} ./firmware/dtbs/
      if [ -f ${kernel}/dtbs/allwinner/${dtbV2} ]; then
        cp ${kernel}/dtbs/allwinner/${dtbV2} ./firmware/dtbs/
      fi
      cp ${bootCmd} ./firmware/boot.cmd
      ${mkimage} -A arm64 -O linux -T script -C none -d ${bootCmd} ./firmware/boot.scr
      cat > ./firmware/sant-files/README.txt <<'TXT'
      Put your files in this folder: books (.epub), notes (.md .txt), pictures (.png .jpg .gif .bmp),
      contacts (.vcf), and later .ics .csv .mkv .flac.
      Sant OS reads them from here.
      TXT
    '';

    # The root filesystem also carries a normal NixOS boot menu (extlinux), used as a fallback.
    populateRootCommands = ''
      mkdir -p ./files/boot
      ${config.boot.loader.generic-extlinux-compatible.populateCmd} -c ${toplevel} -d ./files/boot
    '';

    # The Allwinner boot ROM looks for U-Boot's SPL 8 KiB into the card (the same place ROCKNIX
    # and the working RG35XX-H build put it). The first partition starts at 8 MiB, so they don't overlap.
    postBuildCommands = ''
      dd if=${uboot}/u-boot-sunxi-with-spl.bin of=$img bs=1024 seek=8 conv=notrunc
      ${pkgs.util-linux}/bin/sfdisk --activate $img 1 2 || true
    '';
  };
}
