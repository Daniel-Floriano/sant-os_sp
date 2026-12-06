# Linux for the Anbernic RG35XX SP: mainline 7.2 + ROCKNIX's H700 patch set (this is what adds the
# display pipeline: DE33, TCON, PWM backlight, the generic MIPI panel driver), ROCKNIX's device
# trees, and the panel init sequences built into the kernel as firmware.
#
# This mirrors what ROCKNIX does and what the working RG35XX-H build at
# github.com/GregoryPletnev/rg35xxh-debian13 (build-kernel-v15.sh) does:
#   - apply projects/ROCKNIX/devices/H700/patches/linux/*.patch in order
#   - copy ROCKNIX's device trees (projects/ROCKNIX/devices/H700/linux/dts/allwinner) into the tree
#   - build panel firmware in (the panel driver probes before the root filesystem is mounted)
{ lib, buildLinux, applyPatches, runCommand, perl, rocknix, linux-src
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

  # Panel init sequences ("*.panel"). They live somewhere under ROCKNIX's H700 device folder; if
  # they are not there, look through the rest of ROCKNIX's projects folder.
  findPanels = root:
    lib.filter (f: lib.hasSuffix ".panel" f) (lib.filesystem.listFilesRecursive root);
  panelFiles =
    let inH700 = findPanels h700;
    in if inH700 != [ ] then inH700
       else lib.warn "sant-os: no .panel files under ${h700}; searching all of ROCKNIX (slow)"
         (findPanels "${rocknix}/projects/ROCKNIX");
  panelNames = lib.unique (map (f: "panels/${baseNameOf f}") panelFiles);

  panelFirmware = runCommand "sant-panel-firmware" { } ''
    mkdir -p $out/panels
    ${lib.concatMapStringsSep "\n" (f: "cp \"${f}\" $out/panels/") panelFiles}
  '';

  patchedSrc = applyPatches {
    name = "linux-7.2-rocknix-h700";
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
    version = "7.2";
    modDirVersion = "7.2.0";
    src = patchedSrc;

    # Keep going if an option name below does not exist in this kernel; the README says how to check.
    ignoreConfigErrors = true;
    autoModules = false;

    structuredExtraConfig = with lib.kernel; {
      # Display pipeline, built in so the console shows up before the root filesystem is mounted.
      DRM_SUN4I = yes;
      DRM_SUN8I_MIXER = yes;
      DRM_SUN8I_TCON_TOP = yes;
      DRM_PANEL_MIPI = option yes;                 # ROCKNIX's generic MIPI panel driver
      DRM_PANEL_NEWVISION_NV3052C = no;
      DRM_PANEL_MIPI_DBI = no;
      BACKLIGHT_PWM = yes;
      PWM_SUN8I = option yes;
      DRM_FBDEV_EMULATION = yes;
      FRAMEBUFFER_CONSOLE = yes;
      FRAMEBUFFER_CONSOLE_DEFERRED_TAKEOVER = no;  # show the console immediately
      FONT_8x16 = yes;                             # 640x480 screen -> an 80x30 text console

      # Panel init sequences, compiled in as firmware.
      EXTRA_FIRMWARE = freeform (lib.concatStringsSep " " panelNames);
      EXTRA_FIRMWARE_DIR = freeform "${panelFirmware}";

      # Storage and filesystems, built in (no modules needed to reach the root filesystem).
      MMC_SUNXI = yes;
      EXT4_FS = yes;
      VFAT_FS = yes;
      FAT_FS = yes;
      NLS_CODEPAGE_437 = yes;
      NLS_ISO8859_1 = yes;

      # Buttons, and the virtual keyboard that sant-pad creates.
      KEYBOARD_GPIO = yes;
      INPUT_EVDEV = yes;
      INPUT_UINPUT = yes;
      INPUT_JOYSTICK = yes;
      JOYSTICK_ADC = option yes;

      # Lets the running system write the kernel's final .config to the SD card (see README), which
      # shows which of the options above were really applied.
      IKCONFIG = yes;
      IKCONFIG_PROC = yes;
    };

  };
in
# What was applied, for the CI report (nix eval .#lib.santInfo).
kernel // {
  santInfo = {
    applied = patchNames;
    skipped = lib.filter skip allPatchNames;
    panelFiles = panelNames;
  };
}
