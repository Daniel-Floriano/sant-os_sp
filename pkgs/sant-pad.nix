{ stdenv }:

stdenv.mkDerivation {
  pname = "sant-pad";
  version = "0.1";
  src = ./sant-pad.c;
  dontUnpack = true;
  buildPhase = ''
    $CC -O2 -Wall -Wextra -o sant-pad $src
  '';
  installPhase = ''
    install -Dm755 sant-pad $out/bin/sant-pad
  '';
}
