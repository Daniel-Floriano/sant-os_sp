# U-Boot for the Anbernic RG35XX SP (Allwinner H700, LPDDR4), built the way ROCKNIX builds it:
#   upstream U-Boot v2026.01 + ROCKNIX's DRAM patch + ROCKNIX's AXP717 (PMIC) patch,
#   ROCKNIX's LPDDR4 defconfig, and ARM Trusted Firmware (BL31) for the H616 family.
# Source of the recipe: ROCKNIX projects/ROCKNIX/devices/H700/packages/u-boot-DDR4, as used by
# the working RG35XX-H build at github.com/GregoryPletnev/rg35xxh-debian13 (build-uboot-rk.sh).
{ buildUBoot, armTrustedFirmwareAllwinnerH616, rocknix, uboot-src }:

let
  rk = "${rocknix}/projects/ROCKNIX/devices/H700/packages/u-boot-DDR4";
  need = p:
    if builtins.pathExists p then p
    else throw "sant-os: ROCKNIX file not found: ${p}. ROCKNIX may have moved it; see README, 'If a build fails'.";
in
(buildUBoot {
  version = "2026.01";
  src = uboot-src;
  defconfig = "anbernic_rg35xx_h700_lpddr4_defconfig";
  extraPatches = [
    (need "${rk}/patches/0001-Update-dram_sun50i_h616.c.patch")
    (need "${rk}/patches/0002-sunxi-axp717-charge-only-boot.patch")
  ];
  # Must be an environment variable: binman reads BL31 from the environment (as nixpkgs does for
  # the H616 Orange Pi Zero 2).
  env.BL31 = "${armTrustedFirmwareAllwinnerH616}/bl31.bin";
  filesToInstall = [ "u-boot-sunxi-with-spl.bin" ];
  # Lets boot.scr write a checkpoint file to the FAT partition (see nixos/sp.nix).
  extraConfig = ''
    CONFIG_FAT_WRITE=y
  '';
  extraMeta.platforms = [ "aarch64-linux" ];
}).overrideAttrs (old: {
  # ROCKNIX's defconfig is not in upstream U-Boot, so drop it into the tree before configuring.
  postPatch = (old.postPatch or "") + ''
    cp ${need "${rk}/sources/configs/anbernic_rg35xx_h700_lpddr4_defconfig"} configs/anbernic_rg35xx_h700_lpddr4_defconfig
  '';
})
