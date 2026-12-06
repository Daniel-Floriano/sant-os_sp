# Flash it and boot it: Sant OS on the Anbernic RG35XX SP

This gets you from nothing to Sant OS on the screen with no software to install, except a flashing
tool. A free cloud machine builds the SD-card image; you download it and flash it.

> **Honest status.** Nothing in this project has been built or booted yet; no machine I had access to
> could do it. The recipe copies what ROCKNIX (a distribution that already runs on this device) does,
> and the build checks itself at several points, but **the first run may fail and need a fix**. If it
> does, the log and the report files described below tell me exactly what to change. Your SP is not
> at risk: everything lives on the SD card, and your normal card still works when you swap it back.

## Before you start

- An **Anbernic RG35XX SP**. (The newer "RG SP" and the RG34XX SP are different machines; this image is not for them.)
- A **spare microSD card** (8 GB or bigger, 16 to 32 GB is plenty). **Not your game card.**
- A free **GitHub** account.
- **balenaEtcher** (free, balena.io/etcher) to write the card. It reads `.xz` files directly.
- Recommended: keep a **ROCKNIX card** as a known-good fallback.

## Step 1: Build the image (about 1 to 3 hours, mostly waiting)

1. On github.com create a **new public repository** (public matters: free ARM build machines are
   only free for public repositories). Nothing private is in these files.
2. Put this folder's contents in it, including the hidden `.github` folder. In Terminal:
   ```
   tar xzf sant_os-sp.tar.gz && cd sant_os-sp
   git init -b main && git add -A && git commit -m "Sant OS image"
   git remote add origin https://github.com/YOUR-NAME/YOUR-REPO.git
   git push -u origin main
   ```
3. Open the repository's **Actions** tab. A run called **Build Sant OS image (RG35XX SP)** starts by
   itself after the push (or choose it and press **Run workflow**).
4. Wait. It has two jobs: **1. Quick checks** (a few minutes) and **2. Build the SD-card image**.
   If job 1 fails, nothing is wasted: open it and read the red step; it names the problem.
5. When both turn green, open the run and scroll to **Artifacts**. Download
   **sant_os-rg35xx-sp-image**. Unzip it. Inside: `sant_os-rg35xx-sp.img.xz` (the image),
   `verify-report.txt` (the pre-flash check), a checksum, and `flake.lock`.
6. Open `verify-report.txt`. It must end with **IMAGE LOOKS GOOD**. If it says
   *"do not flash this image"*, don't; send me that file.

## Step 2: Flash the card

1. Put the spare microSD card in your computer.
2. Open balenaEtcher: **Flash from file** > choose `sant_os-rg35xx-sp.img.xz` > **Select target** >
   your microSD card (double-check it is the right one) > **Flash**.
3. When it finishes, eject the card.

Command-line alternative on a Mac (be certain of the disk number; the wrong one erases it):
```
diskutil list                       # find your card, for example /dev/disk4
diskutil unmountDisk /dev/disk4
xz -dc sant_os-rg35xx-sp.img.xz | sudo dd of=/dev/rdisk4 bs=4m
```

## Step 3: Boot

1. Power the SP off. Put the new card in the **TF1** slot (the one the system normally boots from).
2. Power on. **The first boot is slower**: the card's second partition grows to fill the card.
   Give it a couple of minutes.
3. You should see text scroll by and then **Sant OS**: the block-letter title, People / Places /
   Things, and a message that no `.vcf` files were found yet.
4. Use the **D-pad** to move, **A** to open, **B** to go back (up to the month calendar).

## Step 4: Put your own files on it

Plug the card into your Mac or PC. A small volume called **SANT_OS** appears (it is the FAT part of
the card). Copy your `.vcf`, `.ics`, `.csv`, `.md`, `.txt`, `.mkv`, `.flac` and `.ffv1` files into
its **`sant-files`** folder, eject, and put the card back in the SP.

## If it doesn't work

Work through these in order.

**A. Screen stays black.** Wait two minutes, power off, then:
1. Put the card in your computer and look at the **SANT_OS** volume. If it now contains
   **`dmesg.txt`**, **`system-info.txt`**, **`kernel-config.txt`**, **`journal.txt`** and
   **`input-devices.txt`**, Linux *did* start, and only the screen is the problem. Send me those
   files. (The system writes them there a few times after boot.)
2. Create an **empty file named `panel-v2`** on the SANT_OS volume (the SP has two panel
   versions) and try again.

**B. No files appear on SANT_OS at all.** The kernel didn't reach the point of writing them: the
problem is earlier (the bootloader or the kernel itself). First check that your device really is the
**RG35XX SP**; ROCKNIX's notes say the newer RG SP uses different memory and needs a different
bootloader. Then tell me exactly what the screen did (stayed black? backlight on? a logo?).

**C. It boots and shows Sant OS but the buttons do nothing (or the wrong thing).** Press every button
a few times, power off, and send me **`button-log.txt`** from the SANT_OS volume. It records the real
code of every button, so I can fix the mapping.

**D. The build failed.** In the Actions tab open the red step and send me the last 60 lines. The
common causes are a ROCKNIX file that moved (the error names it) or a kernel patch that didn't apply.

**E. The build ran out of disk.** The failed run prints where the space went. Send it.

## Going back

Take the card out. Put your original card (or the ROCKNIX card) back in TF1. Nothing was changed on
the SP itself.

## What the files on SANT_OS are

| File | What it is |
|---|---|
| `dmesg.txt`, `journal.txt` | what Linux did while starting |
| `system-info.txt` | kernel, devices, memory, any failed services |
| `kernel-config.txt` | the kernel's final settings (shows which options really got applied) |
| `input-devices.txt`, `button-log.txt` | the buttons, and every press with its real code |
| `boot.cmd`, `boot.scr`, `Image`, `initrd`, `dtbs/` | boot files; leave them alone |
| `sant-files/` | **your files** |
