# Sant OS, the C build: one small static-free binary, $out/bin/sant_os. No dependencies beyond libc
# (pictures and EPUB zip entries are decoded by the bundled stb_image).
{ stdenv, lib }:

stdenv.mkDerivation {
  pname = "sant_os-c";
  version = "0.10.0";
  src = lib.cleanSource ../c;
  makeFlags = [ "CC=${stdenv.cc.targetPrefix}cc" "CFLAGS=-Os" "PREFIX=$(out)" ];
  doCheck = true;
  checkPhase = ''
    ./sant_os --version
    ./sant_os --selftest
  '';
  meta.mainProgram = "sant_os";
}
