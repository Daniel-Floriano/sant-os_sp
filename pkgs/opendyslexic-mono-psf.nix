# OpenDyslexic Mono as a Linux console font (PSF2, 8x16: the SP's 640x480 screen stays 80x30).
# Upstream ships the Mono variant only as a Glyphs source, so compile it with fontmake, then
# rasterize it with tools/make-psf.py (which also draws the box and block characters Sant OS uses).
{ stdenvNoCC, fetchgit, python3, python3Packages }:

stdenvNoCC.mkDerivation {
  pname = "opendyslexic-mono-psf";
  version = "2025-08-11";

  src = fetchgit {
    url = "https://github.com/antijingoist/opendyslexic";
    rev = "1824da5c0e41dc3e13ffc7f3a636dcaf695d61b7";
    hash = "sha256-9Ge06RKG3Ol+AX8+CSeGh8GH+rRPmN0jTEtK+w9ELqk=";
  };

  nativeBuildInputs = [ python3Packages.fontmake (python3.withPackages (p: [ p.pillow ])) ];

  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR
    # --feature-writer None: the source's mark anchors make the generated mark feature fail to
    # compile, and a console font does not need it.
    fontmake -g sources/opendyslexic-mono/OpenDyslexic-Mono.glyphs -o ttf \
      --output-dir ttf --feature-writer None
    python3 ${../tools/make-psf.py} ttf/OpenDyslexicMono-Regular.ttf 8 16 opendyslexic-mono-8x16.psf
    runHook postBuild
  '';

  installPhase = ''
    install -Dm444 opendyslexic-mono-8x16.psf $out/share/consolefonts/opendyslexic-mono-8x16.psf
    install -Dm444 OFL.txt $out/share/doc/opendyslexic/OFL.txt
  '';
}
