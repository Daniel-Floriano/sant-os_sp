# gptokeyb: turns gamepad buttons into keyboard keys, from a port's .gptk file, for games that only
# take a keyboard. PortMaster's own tool (GPL-2.0), built from source against Sant OS's SDL2.
{ stdenv, lib, fetchFromGitHub, cmake, pkg-config, SDL2, libevdev }:

stdenv.mkDerivation {
  pname = "gptokeyb";
  version = "0-unstable-2026-03-01";
  src = fetchFromGitHub {
    owner = "PortsMaster";
    repo = "gptokeyb";
    rev = "5b1284e1502548d476aa38e5979b0a8f48cb7b94";
    hash = "sha256-NzScswthojTg/tx5WRL/gKNw7T32fZNpJvTi4dz8bZc=";
  };
  nativeBuildInputs = [ cmake pkg-config ];
  buildInputs = [ SDL2 libevdev ];
  # Its CMake file asks for 3.0, which current CMake no longer accepts as a minimum.
  cmakeFlags = [ "-DCMAKE_POLICY_VERSION_MINIMUM=3.5" ];
  installPhase = ''
    install -Dm755 gptokeyb $out/bin/gptokeyb
  '';
  meta.license = lib.licenses.gpl2Only;
}
