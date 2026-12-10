# The games switch (sant_os.games.enable): runs native games, such as the recompiled and decompiled
# games from github.com/JeodC/RHH-Ports, on the handheld. No emulators: each game is its own
# Linux program running straight on the CPU and GPU.
#
# What it adds to the image (about 60 MB): the Mali-G31 GPU driver (Mesa, Panfrost only), SDL2 on
# SDL3 with KMS/DRM and ALSA only, sound, nix-ld (so prebuilt Linux programs can find their
# libraries on NixOS), 7-Zip, and the port runner and sant_play launcher below.
#
# The port runner (pkgs/sant_play/runner, at /opt/tools/PortMaster) answers the calls that a
# PortMaster-style port's launch script makes, so ports run exactly as they come, with no
# PortMaster on the card. Everything sits at the root of the files card (Daniel's layout):
#   <Game>.sh               a port's launch script, as it comes in the port's zip
#   <game>/                 that port's folder, with your game data added
#   <runtime>.squashfs      a runtime file, for the few ports that need one (GameMaker, Solarus, ...)
# Ports expect all of that in /roms/ports, so /roms/ports points at the card's root.
#
# sant_play <card>/<Game>.sh pauses Sant OS and its button-to-keys service, runs the script as
# root straight on the screen through the GPU, and brings Sant OS back when the game quits.
# Select + Start together always ends the game. Each run's output goes to
# <card>/.sant_os/sant_play.log.
{ config, lib, pkgs, ... }:

let
  cfg = config.sant_os;
  santPad = pkgs.callPackage ../pkgs/sant-pad.nix { };
  gptokeyb = pkgs.callPackage ../pkgs/gptokeyb.nix { SDL2 = stack.sdl2'; };
  runner = pkgs.callPackage ../pkgs/sant_os-port-runner.nix { inherit gptokeyb; };
  stack = pkgs.callPackage ../pkgs/sant_os-games-stack.nix { };

  padMapping = pkgs.writeShellApplication {
    name = "sant_play-pad-mapping";
    runtimeInputs = [ pkgs.coreutils ];
    text = builtins.readFile ../pkgs/sant_play/sant_play-pad-mapping.sh;
    checkPhase = "";   # shellcheck is not in the trimmed image's build; the script is plain bash
  };

  # Offline image: some setup steps look for a download tool even when everything they need is on
  # the card. This stand-in answers "could not connect", so they take their offline path.
  # With sant_os.network.enable, the real curl is used instead.
  curl = if cfg.network.enable then pkgs.curlMinimal
         else pkgs.writeShellScriptBin "curl" ''echo "curl: Sant OS is offline" >&2; exit 7'';

  # 7-Zip for first-time setup steps (Link's Awakening DX HD unpacks your zip with it), under the
  # names those steps look for.
  sevenZip = pkgs.runCommand "sant_os-7z" { } ''
    mkdir -p $out/bin
    for n in 7zz 7zzs 7z; do ln -s ${pkgs._7zz}/bin/7zz $out/bin/$n; done
  '';

  # What player runs (from Sant OS's files view): asks the root service below to start the port.
  sant_play = pkgs.writeShellScriptBin "sant_play" ''
    set -eu
    script=$(${pkgs.coreutils}/bin/realpath -e -- "''${1:?usage: sant_play <card>/<name>.sh}")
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

    # Ports' paths: /roms/ports/<game> and /roms/ports/<runtime>.squashfs are on the card's root.
    [ -L /roms ] && rm -f /roms
    mkdir -p /roms
    ln -sfn "$SANT_ROOT" /roms/ports

    # Pause Sant OS: the game gets the screen, the GPU and the buttons to itself.
    systemctl stop ${lib.concatStringsSep " " sessionUnits} sant-pad.service
    chvt 1 2>/dev/null || true
    printf '\033[2J\033[H\033[?25l' > /dev/tty1

    # The buttons as a gamepad, worked out from the kernel's description of them.
    SDL_GAMECONTROLLERCONFIG=$(sant_play-pad-mapping 2>/dev/null || true)
    export SDL_GAMECONTROLLERCONFIG

    {
      echo "=== $(date '+%F %T') $script"
      echo "pad: $SDL_GAMECONTROLLERCONFIG"
      cd "$(dirname "$script")"
      # The game in its own process group, so Select + Start can end all of it.
      setsid ${pkgs.bash}/bin/bash "$script" < /dev/null &
      game=$!
      SANT_VOLUME=/run/current-system/sw/bin/sant-volume ${santPad}/bin/sant-pad --quit-combo &
      combo=$!
      wait -n "$game" "$combo"
      if kill -0 "$game" 2>/dev/null; then
        echo "=== Select + Start: ending the game"
        kill -TERM -- "-$game" 2>/dev/null
        for _ in 1 2 3 4 5 6; do kill -0 "$game" 2>/dev/null || break; sleep 0.5; done
        kill -KILL -- "-$game" 2>/dev/null
      else
        wait "$game"; echo "=== exit $?"
      fi
      kill "$combo" 2>/dev/null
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
  # dmix lets more than one program play at once; plug converts sample rates.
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

  # ---- prebuilt Linux programs (the games) on NixOS -------------------------------------------
  # nix-ld stands in for /lib/ld-linux-aarch64.so.1 and gives them these libraries. mkForce: the
  # module's own default list adds curl, OpenSSL, libssh and others that games do not need.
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
  # Launch files and setup scripts start with #!/bin/bash.
  systemd.tmpfiles.rules = [
    "L+ /bin/bash - - - - ${pkgs.bash}/bin/bash"
    "d /run/sant_play 0755 player users -"
    # Where ports look for their PortMaster folder: the built-in port runner.
    "L+ /opt/tools/PortMaster - - - - ${runner}"
  ];

  # 1 GB of memory: compressed swap in memory gives the larger games room.
  zramSwap = { enable = true; memoryPercent = 50; };

  environment.systemPackages = [ sant_play padMapping curl sevenZip pkgs.alsa-utils ];

  # ---- the launcher ---------------------------------------------------------------------------
  systemd.paths.sant_play = {
    description = "Sant OS: wait for a game to start";
    wantedBy = [ "multi-user.target" ];
    pathConfig.PathExists = "/run/sant_play/request";
  };
  systemd.services.sant_play = {
    description = "Sant OS: run a game";
    path = [ padMapping curl sevenZip pkgs.bash pkgs.coreutils pkgs.findutils pkgs.gawk pkgs.gnugrep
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
