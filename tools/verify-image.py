#!/usr/bin/env python3
"""
verify-image.py: check a Sant OS SD-card image BEFORE you flash it.

It looks at the raw bytes of the .img file and answers: is U-Boot in the right place, is the
partition table what the boot script expects, and are the boot files on the FAT partition real
kernel/device-tree/script files and not empty or truncated placeholders?

    python3 tools/verify-image.py IMAGE.img [--uboot u-boot-sunxi-with-spl.bin]

Exit status 0 = every required check passed, 1 = something is wrong (the report says what).
Checks that need the `mtools` package (listing files inside the FAT partition) are skipped with a
note if it is not installed. Python 3 standard library only.
"""
import os, struct, subprocess, sys, shutil

SECTOR = 512
SPL_OFFSET = 8 * 1024            # the Allwinner boot ROM looks here (same place ROCKNIX uses)
EXPECT_P1_START = 8 * 1024 * 1024 // SECTOR   # first partition starts at 8 MiB
REQUIRED_FILES = [               # (path inside the FAT partition, check name)
    "boot.scr", "Image", "initrd", "boot.cmd",
    "dtbs/sun50i-h700-anbernic-rg35xx-sp.dtb", "sant-files/README.txt",
]

results = []                      # (status, text)  status in OK / FAIL / WARN / NOTE
def ok(t):   results.append(("OK", t))
def fail(t): results.append(("FAIL", t))
def warn(t): results.append(("WARN", t))
def note(t): results.append(("NOTE", t))

def read_at(f, off, n):
    f.seek(off); return f.read(n)

def check_mbr(f, size):
    mbr = read_at(f, 0, SECTOR)
    if len(mbr) < SECTOR or mbr[510:512] != b"\x55\xaa":
        fail("partition table: no 0x55AA boot signature in sector 0"); return None
    ok("partition table: valid MBR signature")
    parts = []
    for i in range(4):
        e = mbr[446 + 16 * i: 446 + 16 * (i + 1)]
        active, ptype = e[0], e[4]
        start, count = struct.unpack("<II", e[8:16])
        if ptype: parts.append(dict(n=i + 1, active=active == 0x80, type=ptype, start=start, count=count))
    for p in parts:
        note(f"partition {p['n']}: type 0x{p['type']:02x}, starts at sector {p['start']} "
             f"({p['start'] * SECTOR / 2**20:.1f} MiB), {p['count'] * SECTOR / 2**20:.0f} MiB, "
             f"{'active' if p['active'] else 'not active'}")
    if len(parts) < 2: fail("partition table: expected 2 partitions (FAT boot + ext4 root)"); return None
    p1, p2 = parts[0], parts[1]
    if p1["start"] != EXPECT_P1_START: fail(f"partition 1 starts at sector {p1['start']}, the boot script/U-Boot layout expects {EXPECT_P1_START} (8 MiB)")
    else: ok("partition 1 starts at 8 MiB (clear of U-Boot, which lives in the first 8 MiB)")
    if p1["type"] not in (0x0b, 0x0c): fail(f"partition 1 type 0x{p1['type']:02x} is not FAT32 (0x0b/0x0c)")
    else: ok("partition 1 is FAT32")
    if p2["type"] != 0x83: fail(f"partition 2 type 0x{p2['type']:02x} is not Linux (0x83)")
    else: ok("partition 2 is a Linux partition")
    if (p2["start"] + p2["count"]) * SECTOR > size: fail("partition 2 runs past the end of the image file (truncated image?)")
    else: ok("partitions fit inside the image file")
    return p1, p2

def check_uboot(f, uboot_path):
    head = read_at(f, SPL_OFFSET, 64)
    if not head or head == b"\x00" * len(head): fail("U-Boot: nothing written 8 KiB into the image; the card will not boot at all"); return
    ok("U-Boot: data present at the 8 KiB offset")
    if head[4:12] == b"eGON.BT0": ok("U-Boot: Allwinner SPL header (eGON.BT0) found where the boot ROM looks")
    else: warn("U-Boot: no 'eGON.BT0' header at the usual place (bytes 4-12); fine only if the build is known to differ")
    if uboot_path:
        ub = open(uboot_path, "rb").read()
        f.seek(SPL_OFFSET); got = f.read(len(ub))
        if got == ub: ok(f"U-Boot: the {len(ub) // 1024} KiB in the image is byte-for-byte the freshly built u-boot-sunxi-with-spl.bin")
        else: fail("U-Boot: the bytes in the image differ from the built u-boot-sunxi-with-spl.bin")

def check_fat_header(f, p1):
    bs = read_at(f, p1["start"] * SECTOR, SECTOR)
    if len(bs) < SECTOR: fail("FAT partition: the image file ends before the partition starts (truncated download?)"); return
    if bs[510:512] != b"\x55\xaa": fail("FAT partition: no boot-sector signature (not formatted?)"); return
    if bs[82:87] != b"FAT32": warn("FAT partition: boot sector does not say FAT32")
    else: ok("FAT partition: FAT32 boot sector")
    label = bs[71:82].decode("ascii", "replace").strip()
    note(f"FAT partition label: {label!r} (shows up as this name when you plug the card into a Mac or PC)")

def check_ext4(f, p2):
    sb = read_at(f, p2["start"] * SECTOR + 1024, 1024)
    if len(sb) < 58: fail("root partition: the image file ends before the partition does (truncated download?)"); return
    if struct.unpack("<H", sb[56:58])[0] == 0xEF53: ok("root partition: ext4 superblock found")
    else: fail("root partition: no ext2/3/4 superblock magic (not formatted?)")

def mtools(args, off, image):
    env = dict(os.environ, MTOOLS_SKIP_CHECK="1")
    return subprocess.run(args[:1] + ["-i", f"{image}@@{off}"] + args[1:], capture_output=True, env=env)

def check_files(image, p1):
    if not shutil.which("mdir"): note("FAT contents: skipped (install 'mtools' to list and check the boot files)"); return
    off = p1["start"] * SECTOR
    r = mtools(["mdir", "-b", "::/"], off, image)
    if r.returncode != 0: fail("FAT contents: could not read the FAT filesystem: " + r.stderr.decode(errors="replace").strip()[:200]); return
    for path in REQUIRED_FILES:
        c = mtools(["mcopy", f"::/{path}", "-"], off, image)
        if c.returncode != 0 or not c.stdout:
            fail(f"boot file missing or empty: {path}"); continue
        d, n = c.stdout, len(c.stdout)
        if path == "boot.scr":
            if struct.unpack(">I", d[:4])[0] == 0x27051956: ok(f"boot.scr: valid U-Boot script image ({n} bytes)")
            else: fail("boot.scr: not a U-Boot image (bad magic); U-Boot would ignore it")
        elif path == "Image":
            if d[56:60] == b"ARM\x64": ok(f"Image: ARM64 kernel image ({n / 2**20:.1f} MiB)")
            else: fail("Image: no ARM64 kernel magic at offset 56; this is not a kernel Image")
            if n < 4 * 2**20: warn(f"Image is only {n / 2**20:.1f} MiB, which is small for this kernel")
        elif path.endswith(".dtb"):
            if d[:4] == b"\xd0\x0d\xfe\xed": ok(f"{path}: valid device tree ({n} bytes)")
            else: fail(f"{path}: not a device tree (bad magic)")
        elif path == "initrd":
            ok(f"initrd: {n / 2**20:.1f} MiB") if n > 1024 * 1024 else warn(f"initrd is only {n} bytes")
        else:
            ok(f"{path}: present ({n} bytes)")
    v2 = mtools(["mcopy", "::/dtbs/sun50i-h700-anbernic-rg35xx-sp-v2-panel.dtb", "-"], off, image)
    if v2.returncode == 0 and v2.stdout[:4] == b"\xd0\x0d\xfe\xed": ok("v2-panel device tree is included (for the panel-v2 marker file)")
    else: warn("v2-panel device tree is NOT in the image: a v2-panel SP would get no picture")

def main():
    args = [a for a in sys.argv[1:]]
    if not args or args[0] in ("-h", "--help"): print(__doc__); return 2
    image = args[0]; uboot = None
    if "--uboot" in args: uboot = args[args.index("--uboot") + 1]
    size = os.path.getsize(image)
    note(f"image: {image}, {size / 2**20:.0f} MiB")
    with open(image, "rb") as f:
        parts = check_mbr(f, size)
        check_uboot(f, uboot)
        if parts:
            p1, p2 = parts
            check_fat_header(f, p1); check_ext4(f, p2)
    if parts: check_files(image, parts[0])
    width = max(len(s) for s, _ in results)
    for s, t in results: print(f"{s:<{width}}  {t}")
    bad = sum(1 for s, _ in results if s == "FAIL")
    print(f"\n{'IMAGE LOOKS GOOD' if not bad else f'{bad} PROBLEM(S): do not flash this image'}")
    return 1 if bad else 0

if __name__ == "__main__":
    sys.exit(main())
