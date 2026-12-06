# Linux for the Anbernic RG35XX SP: mainline 7.3.5 + ROCKNIX's H700 patch set (this is what adds the
# display pipeline: DE33, TCON, PWM backlight, the generic MIPI panel driver), ROCKNIX's device
# trees, and the panel init sequences built into the kernel as firmware.
#
# This mirrors what ROCKNIX does and what the working RG35XX-H build at
# github.com/GregoryPletnev/rg35xxh-debian13 (build-kernel-v15.sh) does:
#   - apply projects/ROCKNIX/devices/H700/patches/linux/*.patch in order
#   - copy ROCKNIX's device trees (projects/ROCKNIX/devices/H700/linux/dts/allwinner) into the tree
#   - build panel firmware in (the panel driver probes before the root filesystem is mounted)
{ lib, buildLinux, applyPatches, runCommand, perl, rocknix, linux-src
  # Passed in by NixOS (boot.kernelPackages runs kernel.override with these); forward them to buildLinux.
, kernelPatches ? [ ], features ? { }, randstructSeed ? ""
  # Patches that need ROCKNIX's out-of-tree joypad driver. The working H build skips them, and
  # mainline gpio-keys / adc-joystick keep the buttons working without it.
, skipPatches ? [ "joypad" "0140-" "0150-" ]
}:

let
  h700 = "${rocknix}/projects/ROCKNIX/devices/H700";
  patchDir = "${h700}/patches/linux";
  dtsDir = "${h700}/linux/dts/allwinner";

  need = p:
    if builtins.pathExists p then p
    else throw "sant-os: ROCKNIX file or folder not found: ${p}. ROCKNIX may have moved it; see README, 'If a build fails'.";

  skip = name: lib.any (p: lib.hasInfix p name) skipPatches;
  allPatchNames = lib.sort (a: b: a < b)
    (lib.filter (n: lib.hasSuffix ".patch" n) (builtins.attrNames (builtins.readDir (need patchDir))));
  patchNames = lib.filter (n: !(skip n)) allPatchNames;
  patches = map (n: "${patchDir}/${n}") patchNames;

  # Panel init sequences ("*.panel"). ROCKNIX keeps them in its kernel-firmware package (its linux
  # package.mk copies them from there into EXTRA_FIRMWARE for the H700). The panel driver asks for
  # "panels/<compatible>.panel"; the SP v1 panel uses "anbernic,rg35xx-plus-panel", v2 has its own.
  # If ROCKNIX moves them, fall back to searching its whole projects folder.
  panelDir = "${rocknix}/projects/ROCKNIX/packages/linux-firmware/kernel-firmware/extra-firmware/panels";
  findPanels = root:
    lib.filter (f: lib.hasSuffix ".panel" f) (lib.filesystem.listFilesRecursive root);
  panelFiles =
    if builtins.pathExists panelDir && findPanels panelDir != [ ] then findPanels panelDir
    else lib.warn "sant-os: no .panel files in ${panelDir}; searching all of ROCKNIX (slow)"
      (findPanels "${rocknix}/projects/ROCKNIX");
  panelNames = lib.unique (map (f: "panels/${baseNameOf f}") panelFiles);

  panelFirmware = runCommand "sant-panel-firmware" { } ''
    mkdir -p $out/panels
    ${lib.concatMapStringsSep "\n" (f: "cp \"${f}\" $out/panels/") panelFiles}
  '';

  patchedSrc = applyPatches {
    name = "linux-7.3.5-rocknix-h700";
    src = linux-src;
    inherit patches;
    nativeBuildInputs = [ perl ];
    postPatch = ''
      dts=arch/arm64/boot/dts/allwinner

      # ROCKNIX's own device trees (e.g. the SP "v2 panel" variant) are not part of its patch set;
      # ROCKNIX's build copies them in, so do the same and register them in the Makefile.
      if [ -d ${dtsDir} ]; then
        for f in ${dtsDir}/*.dts; do
          b=$(basename "$f" .dts)
          cp "$f" $dts/
          grep -q "$b.dtb" $dts/Makefile || echo 'dtb-$(CONFIG_ARCH_SUNXI) +=' "$b.dtb" >> $dts/Makefile
        done
      fi

      # Start from a defconfig that already has the display, backlight and input stack built in.
      # nixpkgs answers "make config" in menu order, and the DRM panel question comes before the
      # backlight one, so BACKLIGHT_CLASS_DEVICE is still =m (selected by other drivers) when it asks
      # for DRM_PANEL_MIPI=y, and the generator loops. These values match ROCKNIX's H700 config.
      cat >> arch/arm64/configs/defconfig <<'CFG'
      CONFIG_BACKLIGHT_CLASS_DEVICE=y
      CONFIG_SPI=y
      CONFIG_DRM_MIPI_DBI=y
      CONFIG_DRM_PANEL_MIPI=y
      CONFIG_DRM_SUN4I=y
      CONFIG_PWM=y
      CONFIG_PWM_SUN8I=y
      CONFIG_IIO=y
      CONFIG_AXP20X_ADC=y
      CONFIG_SUN20I_GPADC=y
      CONFIG_KEYBOARD_GPIO=y
      CONFIG_INPUT_JOYSTICK=y
      CONFIG_JOYSTICK_ADC=y
      CONFIG_INPUT_UINPUT=y
      CFG
      sed -i 's/^ *CONFIG_/CONFIG_/' arch/arm64/configs/defconfig

      # Some device trees reference the out-of-tree joypad driver we skip; drop those nodes.
      if ! grep -rq 'joypad:' $dts; then
        for f in $dts/sun50i-h700-*.dts; do
          if grep -q '&joypad' "$f"; then
            perl -0pi -e 's/\n&joypad \{.*?\n\};\n//gs' "$f"
          fi
        done
      fi
    '';
  };
  kernel = buildLinux {
    inherit kernelPatches features randstructSeed;
    version = "7.3.5";
    modDirVersion = "7.3.5";
    src = patchedSrc;

    # Keep going if an option name below does not exist in this kernel; the README says how to check.
    ignoreConfigErrors = true;
    autoModules = false;

    structuredExtraConfig = with lib.kernel; {
      # Display pipeline, built in so the console shows up before the root filesystem is mounted.
      DRM_SUN4I = lib.mkForce yes;
      DRM_SUN8I_MIXER = lib.mkForce yes;
      DRM_SUN8I_TCON_TOP = lib.mkForce yes;
      DRM_PANEL_MIPI = lib.mkForce (option yes);                 # ROCKNIX's generic MIPI panel driver
      DRM_PANEL_NEWVISION_NV3052C = lib.mkForce no;
      DRM_PANEL_MIPI_DBI = lib.mkForce no;
      BACKLIGHT_CLASS_DEVICE = lib.mkForce yes;  # nixpkgs makes it a module, which caps the panel driver at m
      BACKLIGHT_PWM = lib.mkForce yes;
      PWM_SUN8I = lib.mkForce (option yes);
      DRM_FBDEV_EMULATION = lib.mkForce yes;
      FRAMEBUFFER_CONSOLE = lib.mkForce yes;
      FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER = lib.mkForce no;  # show the console immediately (nixpkgs defaults it to y)
      FONT_8x16 = lib.mkForce yes;                             # 640x480 screen -> an 80x30 text console

      # Panel init sequences, compiled in as firmware.
      EXTRA_FIRMWARE = freeform (lib.concatStringsSep " " panelNames);
      EXTRA_FIRMWARE_DIR = freeform "${panelFirmware}";

      # Storage and filesystems, built in (no modules needed to reach the root filesystem).
      MMC_SUNXI = lib.mkForce yes;
      EXT4_FS = lib.mkForce yes;
      VFAT_FS = lib.mkForce yes;
      FAT_FS = lib.mkForce yes;
      NLS_CODEPAGE_437 = lib.mkForce yes;
      NLS_ISO8859_1 = lib.mkForce yes;

      # Buttons, and the virtual keyboard that sant-pad creates.
      KEYBOARD_GPIO = lib.mkForce yes;
      INPUT_EVDEV = lib.mkForce yes;
      INPUT_UINPUT = lib.mkForce yes;
      INPUT_JOYSTICK = lib.mkForce yes;
      JOYSTICK_ADC = lib.mkForce (option yes);

      # Lets the running system write the kernel's final .config to the SD card (see README), which
      # shows which of the options above were really applied.
      IKCONFIG = lib.mkForce yes;
      IKCONFIG_PROC = lib.mkForce yes;
    };

    # What was applied, for the CI report (nix eval .#lib.santInfo). Kept in passthru so it survives
    # the kernel.override that NixOS applies.
    extraPassthru.santInfo = {
      applied = patchNames;
      skipped = lib.filter skip allPatchNames;
      panelFiles = panelNames;
    };
  };
in
kernel
