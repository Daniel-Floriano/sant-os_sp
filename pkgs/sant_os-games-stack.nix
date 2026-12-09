# The graphics and sound libraries behind the games switch (nixos/games.nix), cut down to what the
# RG35XX SP can use. The stock nixpkgs builds carry every GPU driver and every display and sound
# system; these keep only the Mali-G31 (Panfrost) driver, KMS/DRM output and ALSA.
{ lib, mesa, sdl3, sdl2-compat, vulkan-loader }:

rec {
  # Mesa with only Panfrost (the Mali-G31 in the H700). OpenGL ES and EGL on GBM, no X11 or Wayland
  # platforms, no Vulkan. Games draw straight to the screen through KMS/DRM.
  mesa' = (mesa.override {
    galliumDrivers = [ "panfrost" ];
    vulkanDrivers = [ ];
    vulkanLayers = [ ];
    eglPlatforms = [ ];
    enablePatentEncumberedCodecs = false;
    withValgrind = false;
  }).overrideAttrs (old: {
    # nixpkgs turns every optional Mesa feature on, and many need X11 or another GPU's driver.
    # "auto" builds only those that fit Panfrost and this build's inputs.
    mesonAutoFeatures = "auto";
    # No LLVM at run time (it is 600 MB): Panfrost compiles shaders with its own compiler. The
    # OpenCL parts are left out, and the small shader-building tools come ready-made from the
    # stock Mesa package (as nixpkgs does when cross-compiling).
    mesonFlags = lib.filter (f: !(lib.any (o: lib.hasInfix o f)
        [ "install-mesa-clc" "install-precomp-compiler" "-Dtools=" "gallium-rusticl" "clang-libdir" "teflon" ]))
      old.mesonFlags ++ [
        "-Dglx=disabled"
        "-Dllvm=disabled"
        "-Dgallium-rusticl=false"
        "-Dteflon=false"
        "-Dmesa-clc=system"
        "-Dprecomp-compiler=system"
      ];
    nativeBuildInputs = old.nativeBuildInputs ++ [ mesa.cross_tools ];
    # Nothing goes into the tools output (they came ready-made); the OpenCL and Vulkan fix-ups
    # have nothing to fix.
    postInstall = old.postInstall + ''
      mkdir -p $cross_tools
    '';
    postFixup = lib.replaceStrings
      [ "patchelf --add-rpath ${vulkan-loader}/lib $out/lib/libgallium*.so $opencl/lib/libRusticlOpenCL.so" ]
      [ "" ] old.postFixup;
  });

  # SDL3 with only what a game on this handheld needs: KMS/DRM video with OpenGL ES, ALSA sound,
  # udev for the buttons. No X11, Wayland, PipeWire, PulseAudio, JACK, D-Bus, IBus or Vulkan.
  sdl3' = (sdl3.override {
    x11Support = false;
    waylandSupport = false;
    libdecorSupport = false;
    pipewireSupport = false;
    pulseaudioSupport = false;
    jackSupport = false;
    dbusSupport = false;
    ibusSupport = false;
    libusbSupport = false;
    traySupport = false;
    vulkanSupport = false;
  }).overrideAttrs (old: {
    doCheck = false;   # its test suite expects a display system to be there
  });

  # SDL2 (what PortMaster ports are built against) is sdl2-compat on top of the SDL3 above.
  sdl2' = (sdl2-compat.override { x11Support = false; sdl3 = sdl3'; }).overrideAttrs (old: {
    doCheck = false;
  });
}
