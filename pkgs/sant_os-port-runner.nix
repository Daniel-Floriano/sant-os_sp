# Sant OS's built-in port runner: what a PortMaster-style port's launch script expects to find in
# its PortMaster folder, so ports run as they come with no PortMaster on the card. Installed at
# /opt/tools/PortMaster (see nixos/games.nix). The scripts are in pkgs/sant_play/runner/.
{ runCommand, gptokeyb, _7zz }:

runCommand "sant_os-port-runner" { } ''
  mkdir -p $out
  cp -r ${./sant_play/runner}/. $out/
  chmod -R u+w $out
  ln -s ${gptokeyb}/bin/gptokeyb $out/gptokeyb
  ln -s ${_7zz}/bin/7zz $out/7zzs.aarch64
  # Runtimes (<name>.squashfs) sit at the files card's root; /roms/ports is that root.
  ln -s /roms/ports $out/libs
  mkdir -p $out/libs.aarch64
  : > $out/gamecontrollerdb.txt
  echo sant_os > $out/version
''
