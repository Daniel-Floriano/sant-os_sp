# The games switch (sant_os.games.enable, off by default): runs native PortMaster ports, such as the
# recompiled and decompiled games from github.com/JeodC/RHH-Ports, on the handheld. No emulators.
#
# What it adds to the image (about 60 MB): the Mali-G31 GPU driver (Mesa, Panfrost only), SDL2 on
# SDL3 with KMS/DRM and ALSA only, sound, nix-ld (so the ports' prebuilt Linux programs can find
# their libraries on NixOS), and the sant_play launcher. Everything else lives on the files card:
#
# Everything sits at the card's root (Daniel's layout):
#   <card>/PortMaster/            PortMaster itself (from its release zip), with its runtimes in libs/
#   <card>/<game>.sh              a port's launch script, and its folder <card>/<game>/
# PortMaster expects /roms/ports/..., so /roms/ports is linked to the card's root.
#
# sant_play <card>/<game>.sh pauses Sant OS and its button-to-keys service, runs the port as
# root straight on the screen through the GPU, and brings Sant OS back when the game quits
# (Select + Start quits most ports). Each run's output goes to <card>/.sant_os/sant_play.log.
{ config, lib, pkgs, ... }:

let
  cfg = config.sant_os;
  stack = pkgs.callPackage ../pkgs/sant_os-games-stack.nix { };

  padMapping = pkgs.writeShellApplication {
    name = "sant_play-pad-mapping";
    runtimeInputs = [ pkgs.coreutils ];
    text = builtins.readFile ../pkgs/sant_play/sant_play-pad-mapping.sh;
    checkPhase = "";   # shellcheck is not in the trimmed image's build; the script is plain bash
  };

  # Offline image: ports look for a download tool even when they have everything they need on
  # the card. This stand-in answers "could not connect", so they take their offline path.
  # With sant_os.network.enable, the real curl is used instead.
  curl = if cfg.network.enable then pkgs.curlMinimal
         else pkgs.writeShellScriptBin "curl" ''echo "curl: Sant OS is offline" >&2; exit 7'';

  # What player runs (from Sant OS's files view): asks the root service below to start the port.
  sant_play = pkgs.writeShellScriptBin "sant_play" ''
    set -eu
    script=$(${pkgs.coreutils}/bin/realpath -e -- "''${1:?usage: sant_play <card>/<game>.sh}")
    echo "$script" > /run/sant_play/request.new
    mv /run/sant_play/request.new /run/sant_play/request
  '';

  # The root side. Stops Sant OS, runs the port, starts Sant OS again.
  run = pkgs.writeShellScript "sant_play-run" ''
    set -u
    export PATH=${lib.makeBinPath [ pkgs.coreutils pkgs.util-linux pkgs.kbd config.systemd.package ]}:$PATH
    req=/run/sant_play/request
    [ -f "$req" ] || exit 0
    script=$(head -n1 "$req"); rm -f "$req"

    . /etc/sant_os/root.sh                      # SANT_ROOT: the TF2 files card, else the system card
    case "$script" in
      "$SANT_ROOT"/*/*) echo "sant_play: ports go at the card's root: $script" >&2; exit 1 ;;
      "$SANT_ROOT"/*.sh) ;;
      *) echo "sant_play: not a port on the files card: $script" >&2; exit 1 ;;
    esac
    [ -f "$script" ] || { echo "sant_play: no such file: $script" >&2; exit 1; }
    mkdir -p "$SANT_ROOT/.sant_os"; log="$SANT_ROOT/.sant_os/sant_play.log"

    # PortMaster's paths /roms/ports/<game> and /roms/ports/PortMaster are the card's root.
    [ -L /roms ] && rm -f /roms
    mkdir -p /roms && ln -sfn "$SANT_ROOT" /roms/ports
    if [ -d "$SANT_ROOT/PortMaster" ]; then
      cp -f ${../pkgs/sant_play/mod_sant_os.txt} "$SANT_ROOT/PortMaster/mod_sant_os.txt"
    fi

    # Pause Sant OS: the game gets the screen, the GPU and the buttons to itself.
    systemctl stop ${lib.concatStringsSep " " sessionUnits} sant-pad.service
    chvt 1 2>/dev/null || true
    printf '\033[2J\033[H\033[?25l' > /dev/tty1

    {
      echo "=== $(date '+%F %T') $script"
      cd "$(dirname "$script")"
      ${pkgs.bash}/bin/bash "$script" < /dev/null
      echo "=== exit $?"
    } >> "$log" 2>&1
    sync

    printf '\033[2J\033[H' > /dev/tty1
    systemctl start sant-pad.service ${lib.concatStringsSep " " sessionUnits}
  '';

  # Sant OS's own units: the kiosk (cage) or, on the console display, the tty1 login that starts it.
  sessionUnits = if cfg.display == "kiosk" then [ "cage-tty1.service" ] else [ "getty@tty1.service" ];
in
lib.mkIf cfg.games.enable {
  # ---- GPU: Mesa with only the Panfrost driver (Mali-G31) -----------------------------------
  hardware.graphics.enable = true;
  hardware.graphics.package = stack.mesa';

  # ---- sound: the H700's built-in codec through ALSA ----------------------------------------
  # dmix lets a game and PortMaster's sounds play at once; plug converts sample rates.
  environment.etc."asound.conf".text = ''
    pcm.!default { type plug; slave.pcm "sant_dmix"; }
    pcm.sant_dmix {
      type dmix
      ipc_key 5150
      ipc_perm 0666
      slave { pcm "hw:0,0"; rate 48000; period_size 1024; buffer_size 4096; }
    }
    ctl.!default { type hw; card 0; }
  '';
  # The codec starts muted. Turn every playback switch on and the volumes to 80 %, then write
  # what the card has to the SD card (sound-info.txt), so a silent speaker can be looked into.
  systemd.services.sant_os-sound = {
    description = "Sant OS: unmute the speaker";
    wantedBy = [ "multi-user.target" ];
    after = [ "sound.target" "boot-firmware.mount" ];
    path = [ pkgs.alsa-utils pkgs.gnugrep pkgs.gnused pkgs.coreutils ];
    serviceConfig.Type = "oneshot";
    script = ''
      amixer -c 0 scontrols | sed -n "s/^Simple mixer control '\(.*\)',\([0-9]*\)$/\1,\2/p" |
      while IFS= read -r ctl; do
        caps=$(amixer -c 0 sget "$ctl" 2>/dev/null)
        case "$caps" in *pswitch*) amixer -q -c 0 sset "$ctl" unmute || true ;; esac
        case "$caps" in *pvolume*) amixer -q -c 0 sset "$ctl" 80% || true ;; esac
      done
      if [ -d /boot/firmware ]; then
        { aplay -l; echo; amixer -c 0; } > /boot/firmware/sound-info.txt 2>&1 || true
      fi
    '';
  };

  # ---- prebuilt Linux programs (the ports) on NixOS ------------------------------------------
  # nix-ld stands in for /lib/ld-linux-aarch64.so.1 and gives them these libraries. mkForce: the
  # module's own default list adds curl, OpenSSL, libssh and others that ports do not need.
  programs.nix-ld.enable = true;
  programs.nix-ld.libraries = lib.mkForce (with pkgs; [
    stdenv.cc.cc            # libstdc++, libgcc_s
    zlib zstd bzip2 xz
    stack.sdl2' stack.sdl3'
    alsa-lib openal
    libdrm libgbm libglvnd  # libgbm, libEGL, libGLESv2 (Mesa's driver is found through /run/opengl-driver)
    libevdev
    config.systemd.package  # libudev
    libpng freetype libogg libvorbis
  ]);
  # Port scripts start with #!/bin/bash.
  systemd.tmpfiles.rules = [
    "L+ /bin/bash - - - - ${pkgs.bash}/bin/bash"
    "d /run/sant_play 0755 player users -"
  ];

  # PortMaster names the system by os-release's OS_NAME and then reads mod_sant_os.txt.
  system.nixos.extraOSReleaseArgs.OS_NAME = "sant_os";

  # 1 GB of memory: compressed swap in memory gives the larger games room.
  zramSwap = { enable = true; memoryPercent = 50; };

  environment.systemPackages = [ sant_play padMapping curl pkgs.alsa-utils ];

  # ---- the launcher ---------------------------------------------------------------------------
  systemd.paths.sant_play = {
    description = "Sant OS: wait for a game to start";
    wantedBy = [ "multi-user.target" ];
    pathConfig.PathExists = "/run/sant_play/request";
  };
  systemd.services.sant_play = {
    description = "Sant OS: run a game";
    path = [ padMapping curl pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gawk pkgs.gnugrep
             pkgs.gnused pkgs.gnutar pkgs.gzip pkgs.unzip pkgs.procps pkgs.psmisc pkgs.util-linux
             pkgs.kbd pkgs.alsa-utils pkgs.getconf pkgs.which config.systemd.package ];
    environment = {
      HOME = "/root";
      TERM = "linux";
      NIX_LD = "/run/current-system/sw/share/nix-ld/lib/ld.so";
      NIX_LD_LIBRARY_PATH = "/run/current-system/sw/share/nix-ld/lib";
      LD_LIBRARY_PATH = "/run/opengl-driver/lib";
      LIBGL_DRIVERS_PATH = "/run/opengl-driver/lib/dri";
      GBM_BACKENDS_PATH = "/run/opengl-driver/lib/gbm";
      __EGL_VENDOR_LIBRARY_DIRS = "/run/opengl-driver/share/glvnd/egl_vendor.d";
      SDL_VIDEODRIVER = "kmsdrm";
      SDL_AUDIODRIVER = "alsa";
      DOTNET_SYSTEM_GLOBALIZATION_INVARIANT = "1";   # .NET games (Link's Awakening DX HD) without ICU
    };
    serviceConfig = {
      Type = "simple";
      ExecStart = run;
      # The game is on tty1 while Sant OS is paused; its output goes to sant_play.log.
      StandardInput = "null";
      KillMode = "control-group";
    };
  };
}
