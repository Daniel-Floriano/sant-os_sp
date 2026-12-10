# The kiosk display (sant_os.display = "kiosk", the default): Sant OS runs in the foot terminal,
# full screen under cage (a one-window Wayland compositor). Same text program as on the console,
# but with real fonts: OpenDyslexic Mono, colour emoji (Noto Color Emoji), and pictures drawn
# with sixel graphics. Software rendering (pixman), so no GPU driver or Mesa is needed.
{ config, lib, pkgs, ... }:

let
  fonts = pkgs.callPackage ../pkgs/opendyslexic-mono-psf.nix { };

  # cage without Xwayland: no X11 programs here, and it keeps X and GTK out of the image.
  wlroots = pkgs.wlroots_0_20.override { enableXWayland = false; };
  cage = pkgs.cage.override { wlroots_0_20 = wlroots; xwayland = null; };

  # Only the one DejaVu face, for the symbols OpenDyslexic Mono lacks (▲ ▼ ← → ↑ ↓ and so on).
  dejavuMono = pkgs.runCommand "dejavu-sans-mono" { } ''
    install -Dm444 ${pkgs.dejavu_fonts}/share/fonts/truetype/DejaVuSansMono.ttf $out/share/fonts/truetype/DejaVuSansMono.ttf
  '';

  # What cage runs: Sant OS in a foot window, at the text size chosen in Sant OS's settings
  # (Menu button). A new size opens a new foot window at that size while the old one stays on
  # screen; the new Sant OS carries on the music from where it was and opens on Settings, and the
  # old window closes once the new one has drawn (Sant OS sends SIGUSR1; see handoff in c/main.c).
  # Quitting Sant OS (q) leaves a shell, for looking around.
  session = pkgs.writeShellScript "sant_os-session" ''
    export SANT_SESSION=kiosk SANT_SESSION_PID=$$
    rt=''${XDG_RUNTIME_DIR:-/tmp}
    flag=$rt/sant_os-restart ready=$rt/sant_os-ready
    start() {
      . /etc/sant_os/root.sh                 # the TF2 files card if it is in, else the system card
      case $(sed -n 's/^text_size=//p' $SANT_HOME/.sant_os/settings 2>/dev/null) in
        medium) px=14 lh=15 ;;               # 64 x 24 cells
        large)  px=16 lh=18 ;;               # 53 x 20 cells
        *)      px=11 lh=12 ;;               # 80 x 30 cells, the same grid as the text console
      esac
      rm -f "$flag" "$ready"
      ${pkgs.foot}/bin/foot --config=${footIni} \
        -o "main.font=OpenDyslexicMono:pixelsize=$px,DejaVu Sans Mono:pixelsize=$px,Noto Color Emoji:pixelsize=$px" \
        -o "main.line-height=$lh" sant_os &
      pid=$!
    }
    trap 'switch=1' USR1
    start
    while :; do
      switch=
      wait "$pid"                            # returns early when Sant OS asks for a new size
      if [ -n "$switch" ]; then
        old=$pid
        start
        i=0
        while [ ! -e "$ready" ] && [ $i -lt 100 ] && kill -0 "$pid" 2>/dev/null; do sleep 0.1; i=$((i + 1)); done
        kill "$old" 2>/dev/null
        continue
      fi
      kill -0 "$pid" 2>/dev/null && continue
      [ -e "$flag" ] && { start; continue; }   # the older way (the Rust build): Sant OS left to change size
      break
    done
    exec ${pkgs.foot}/bin/foot --config=${footIni} ${pkgs.bashInteractive}/bin/bash -l
  '';

  # 640x480 at 8x16 pixels per cell: an 80x30 screen, the same grid as the text console.
  footIni = pkgs.writeText "foot.ini" ''
    [main]
    font=OpenDyslexicMono:pixelsize=11,DejaVu Sans Mono:pixelsize=11,Noto Color Emoji:pixelsize=11
    dpi-aware=no
    line-height=12
    pad=0x0 center
    [scrollback]
    lines=0
    [cursor]
    blink=no
    [csd]
    preferred=none
    [colors-dark]
    # Nord (nordtheme.com): nord0 background, nord4 text
    background=2e3440
    foreground=d8dee9
  '';
in
lib.mkIf (config.sant_os.display == "kiosk") {
  services.cage = {
    enable = true;
    package = cage;
    user = "player";
    program = "${session}";
    environment = {
      WLR_RENDERER = "pixman";              # software rendering: no GPU driver needed
      WLR_LIBINPUT_NO_DEVICES = "1";        # start even before the buttons' virtual keyboard exists
    };
  };
  systemd.services."cage-tty1" = {
    wants = [ "boot-firmware.mount" ];
    # Not after the files card's mount: with no card in TF2 that waited 3 s for it on every boot.
    # Sant OS follows the card in and out while it runs, so it can come up first.
    after = [ "boot-firmware.mount" ];
    serviceConfig = { Restart = "always"; RestartSec = 2; };
    # If the kiosk cannot start (three failures in two minutes, say the display will not do KMS),
    # fall back to Sant OS on the text console, so the screen is never left black. Its log is in
    # journal.txt on the SD card (copied there by sant_os-bootlog).
    unitConfig = { StartLimitIntervalSec = 120; StartLimitBurst = 3; OnFailure = [ "sant_os-console.service" ]; };
  };
  systemd.services.sant_os-console = {
    description = "Sant OS on the text console (the kiosk's fallback)";
    conflicts = [ "getty@tty1.service" ];
    environment = { TERM = "linux"; };
    serviceConfig = {
      ExecStartPre = "-${pkgs.kbd}/bin/setfont -C /dev/tty1 ${fonts}/share/consolefonts/opendyslexic-mono-8x16.psf";
      ExecStart = "${pkgs.bash}/bin/bash -c '. /etc/sant_os/root.sh; exec /run/current-system/sw/bin/sant_os'";
      User = "player";
      TTYPath = "/dev/tty1"; TTYReset = "yes"; TTYVHangup = "yes";
      StandardInput = "tty-force"; StandardOutput = "tty"; StandardError = "journal";
      Restart = "always"; RestartSec = 1;
    };
  };
  systemd.defaultUnit = "graphical.target";
  # The kiosk covers the text console, so it is not set up at boot (systemd-vconsole-setup took
  # 2.6 s on the way to the kiosk). The fallback above loads the console font itself.
  console.enable = false;
  hardware.graphics.enable = lib.mkDefault false;   # pixman needs no Mesa drivers (games.nix adds them)

  fonts = {
    enableDefaultPackages = false;
    packages = [ fonts dejavuMono pkgs.noto-fonts-color-emoji ];
    fontconfig.defaultFonts = {
      monospace = [ "OpenDyslexicMono" "DejaVu Sans Mono" ];
      emoji = [ "Noto Color Emoji" ];
    };
  };
}
