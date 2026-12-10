#!/usr/bin/env python3
"""sant_inbox.py: name new files by Daniel's convention, file them, then copy them to the card.

Runs on the Mac, not on the handheld. Python 3 standard library only.

    python3 sant_inbox.py              preview: writes preview.csv and prints it, changes nothing
    python3 sant_inbox.py --go         do it, after you have looked at the preview
    python3 sant_inbox.py --sync       show what would be copied to the files card (add --go to copy)
    python3 sant_inbox.py --sync --card /Volumes/NAME    name the card yourself

Folders, under ~/sant_os (or --base):
    inbox/      drop new files here
    library/    the named copies, all in one folder, no subfolders (the card's root gets the same)
    review/     files it could not name with confidence, for you, with the reason in review/why.txt
    originals/  every original, untouched, after its copy is filed
    preview.csv      new name, original name, source path, flags (why to look twice)
    rename_log.csv   every rename: time, original name, new name, flags
On a Mac each named copy also keeps its original name in its Finder comment.

It reads what is already in the file first (EPUB metadata, PDF text, EXIF DateTimeOriginal, contact
names, event dates), and uses OCR only for scans and pictures without a camera date: macOS Vision
through ocr.swift, else tesseract. The naming rules are in naming.py. It never deletes or
overwrites a file.

The files card goes in the handheld's second slot (TF2); its whole root is Sant OS's files folder.
--sync finds it by the .sant_os folder Sant OS leaves on it (on a new card: mkdir /Volumes/NAME/.sant_os),
else uses the old /Volumes/SANT_OS/sant-files. It only adds files at the card's root: it never
renames, changes or deletes anything there, never enters a folder (.sant_os, PortMaster, a port's
folder), and copies bytes only, so no ._ files are made.
"""
import csv, datetime, glob, os, re, shutil, struct, subprocess, sys, tempfile, zipfile
import xml.etree.ElementTree as ET
import naming

HERE = os.path.dirname(os.path.abspath(__file__))
OLD_CARD = "/Volumes/SANT_OS/sant-files"   # the system card's files folder (old layout)
KINDS = {".epub": "book", ".vcf": "person", ".ics": "event", ".md": "note", ".txt": "note", ".pdf": "document",
         ".jpg": "photo", ".jpeg": "photo", ".heic": "photo", ".png": "photo", ".gif": "photo",
         ".bmp": "photo", ".tif": "photo", ".tiff": "photo"}
MONTHS = "jan feb mar apr may jun jul aug sep oct nov dec".split()


def find_card():
    """The files card in the second slot: its whole root is the files folder, and Sant OS has left a
    .sant_os folder there once it has run. Else the old folder on the system card."""
    cards = sorted(glob.glob("/Volumes/*/.sant_os"))
    if len(cards) > 1:
        sys.exit("More than one Sant OS card: %s. Pick one with --card." % ", ".join(os.path.dirname(c) for c in cards))
    return os.path.dirname(cards[0]) if cards else OLD_CARD


def run(cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=120).stdout
    except (OSError, subprocess.SubprocessError):
        return ""


# ---------- dates ----------
def ymd(y, m, d, hh=None, mm=None, ampm=None):
    """('2026', '12', '7', '3', '38', None) -> ('2026.12.07', '03.38'), or None if it is no real date."""
    try:
        day = datetime.date(int(y), int(m), int(d))
    except ValueError:
        return None
    t = ""
    if hh is not None:
        h = int(hh) % 12 + (12 if ampm and ampm.lower() == "pm" else 0) if ampm else int(hh)
        if h < 24 and int(mm) < 60:
            t = "%02d.%02d" % (h, int(mm))
    return day.strftime("%Y.%m.%d"), t


def text_date(s):
    """The first date written in a text (2026-12-07, 12/07/2026, Dec 7, 2026, 7 December 2026), with
    the time when one follows it closely."""
    pats = [(r"\b((?:19|20)\d\d)[-./](\d\d?)[-./](\d\d?)\b", "ymd"),
            (r"\b(\d\d?)/(\d\d?)/((?:19|20)\d\d)\b", "mdy"),
            (r"\b(%s)[a-z]*\.? (\d\d?)(?:st|nd|rd|th)?,? ((?:19|20)\d\d)\b" % "|".join(MONTHS), "Mdy"),
            (r"\b(\d\d?) (%s)[a-z]* ((?:19|20)\d\d)\b" % "|".join(MONTHS), "dMy")]
    found = []
    for pat, order in pats:
        for m in re.finditer(pat, s, re.I):
            g = m.groups()
            mon = lambda x: MONTHS.index(x[:3].lower()) + 1
            y, mo, d = ((g[0], g[1], g[2]) if order == "ymd" else (g[2], g[0], g[1]) if order == "mdy"
                        else (g[2], mon(g[0]), g[1]) if order == "Mdy" else (g[2], mon(g[1]), g[0]))
            t = re.match(r"[^\n\d]{0,12}(\d\d?):(\d\d)(?::\d\d)?\s*([ap]m)?", s[m.end():m.end() + 30], re.I)
            r = ymd(y, mo, d, *(t.groups() if t else ()))
            if r:
                found.append((m.start(), r))
                break
    return min(found)[1] if found else None


def name_date(n):
    """A date in an old file name: IMG261207033823 -> 2026.12.07 03.38, 20261207_033823, 2026-12-07."""
    m = re.search(r"IMG_?(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)\d\d", n) or re.search(
        r"((?:19|20)\d\d)[-_.]?(\d\d)[-_.]?(\d\d)(?:[-_. T]?(\d\d)[-_.]?(\d\d))?", n)
    if not m:
        return None
    y, mo, d, hh, mm = m.groups()
    return ymd(("20" + y) if len(y) == 2 else y, mo, d, hh, mm) if hh else ymd(y, mo, d)


# ---------- reading what is already there ----------
def read_epub(p, info):
    with zipfile.ZipFile(p) as z:
        cont = z.read("META-INF/container.xml").decode("utf-8", "replace")
        opf = ET.fromstring(z.read(re.search(r'full-path="([^"]+)"', cont).group(1)))
    local = lambda e: e.tag.rsplit("}", 1)[-1]
    attr = lambda e, a: next((v for k, v in e.attrib.items() if k.rsplit("}", 1)[-1] == a), "")
    els = list(opf.iter())
    roles = {attr(e, "refines").lstrip("#"): (e.text or "").strip() for e in els
             if local(e) == "meta" and attr(e, "property") == "role"}
    meta = {attr(e, "name"): attr(e, "content") for e in els if local(e) == "meta" and attr(e, "name")}
    for e in els:
        tag, text = local(e), (e.text or "").strip()
        if tag == "title" and not info["title"]:
            info["title"] = text
        elif tag == "creator" and text:
            role = attr(e, "role") or roles.get(attr(e, "id"), "aut")
            if role == "aut":
                info["authors"].append(text)
            elif role == "edt":
                info["editors"].append(text)
        elif tag == "date" and text and attr(e, "event") in ("", "publication") and not info["year"]:
            info["year"] = text[:4] if text[:4] not in ("0101", "0001", "0000") else ""
        elif tag == "meta" and attr(e, "property") == "belongs-to-collection":
            info["series"] = text
        elif tag == "meta" and attr(e, "property") == "group-position":
            info["series_index"] = text
    info["series"] = meta.get("calibre:series", info["series"])
    info["series_index"] = meta.get("calibre:series_index", info["series_index"])
    info["added_year"] = meta.get("calibre:timestamp", "")[:4]


def exif_taken(p):
    """EXIF DateTimeOriginal from a JPEG, '2022:05:28 06:23:29' (the camera's local time), or ''."""
    with open(p, "rb") as f:
        data = f.read(256 * 1024)
    i = data.find(b"Exif\0\0")
    if i < 0:
        return ""
    t = data[i + 6:]
    e = "<" if t[:2] == b"II" else ">"
    def ifd(off):
        n = struct.unpack(e + "H", t[off:off + 2])[0]
        return {tag: val for tag, typ, cnt, val in
                (struct.unpack(e + "HHII", t[off + 2 + 12 * k: off + 14 + 12 * k]) for k in range(n))}
    try:
        main = ifd(struct.unpack(e + "I", t[4:8])[0])
        sub = ifd(main[0x8769]) if 0x8769 in main else {}
        if 0x9003 in sub:
            return t[sub[0x9003]:sub[0x9003] + 19].decode("ascii", "replace")
    except (struct.error, IndexError, KeyError):
        pass
    return ""


def read_photo(p, info):
    if info["ext"].lower() in (".jpg", ".jpeg"):
        info["taken"] = exif_taken(p)
    elif shutil.which("exiftool"):               # HEIC and the rest: exiftool reads DateTimeOriginal as written
        info["taken"] = run(["exiftool", "-s3", "-DateTimeOriginal", p]).strip()[:19]


def read_pdf(p, info):
    meta = run(["pdfinfo", "-isodates", p]) or run(["mdls", "-name", "kMDItemContentCreationDate", p])
    d = re.search(r"(?:CreationDate:|kMDItemContentCreationDate\s*=)\s*(\d{4})-(\d\d)-(\d\d)", meta)
    info["meta_date"] = ymd(*d.groups()) if d else None
    text = run(["pdftotext", "-l", "3", p, "-"]) if shutil.which("pdftotext") else run(["mdls", "-raw", "-name", "kMDItemTextContent", p])
    if len(text.strip()) > 40:
        info["text"] = text[:6000]


def read_vcf(p, info):
    m = re.search(r"^FN[^:]*:(.+)$", open(p, encoding="utf-8", errors="replace").read(), re.M)
    info["title"] = m.group(1).strip() if m else ""


def read_ics(p, info):
    t = open(p, encoding="utf-8", errors="replace").read()
    s, d = re.search(r"^SUMMARY[^:]*:(.+)$", t, re.M), re.search(r"^DTSTART[^:]*:(\d{8}(?:T\d{4})?)", t, re.M)
    info["title"], info["start"] = (s.group(1).strip() if s else ""), (d.group(1) if d else "")


def read_note(p, info):
    info["text"] = open(p, encoding="utf-8", errors="replace").read(6000)

def ocr(p):
    """Text from a scan or picture: macOS Vision first, then tesseract."""
    if sys.platform == "darwin" and shutil.which("swift"):
        t = run(["swift", os.path.join(HERE, "ocr.swift"), p])
        if t.strip():
            return t
    if shutil.which("tesseract"):
        if p.lower().endswith(".pdf"):
            if not shutil.which("pdftoppm"):
                return ""
            with tempfile.TemporaryDirectory() as tmp:   # page images go here, not next to the original
                run(["pdftoppm", "-r", "200", "-l", "2", "-png", p, os.path.join(tmp, "page")])
                return "".join(run(["tesseract", os.path.join(tmp, f), "-"]) for f in sorted(os.listdir(tmp)))
        return run(["tesseract", p, "-"])
    return ""



def read(p):
    name = os.path.basename(p)
    ext = os.path.splitext(name)[1]
    info = dict(path=p, name=name, ext=ext, kind=KINDS.get(ext.lower(), "other"), title="", text="",
                authors=[], editors=[], series="", series_index="", year="", added_year="",
                taken="", start="", text_date=None, name_date=name_date(name), meta_date=None)
    readers = {"book": read_epub, "document": read_pdf, "photo": read_photo, "person": read_vcf,
               "event": read_ics, "note": read_note}
    try:
        if info["kind"] in readers:
            readers[info["kind"]](p, info)
    except Exception as e:                        # a damaged file goes to review, it does not stop the run
        info["error"] = str(e)
        return info
    if info["kind"] == "photo" and not info["taken"]:
        info["kind"] = "document"                 # no camera date: a scan or a screenshot
    if info["kind"] == "document" and not info["text"]:
        info["text"] = ocr(p)[:6000]
    info["text_date"] = text_date(info["text"]) if info["text"] else None
    return info


# ---------- filing, never overwriting ----------
def finder_comment(path, text):
    """Keep the original name in the file's Finder comment (macOS only, best effort)."""
    if sys.platform == "darwin":
        run(["osascript", "-e", "on run argv", "-e",
             'tell application "Finder" to set comment of (POSIX file (item 1 of argv) as alias) to (item 2 of argv)',
             "-e", "end run", path, text])


def file_all(base, go):
    inbox = os.path.join(base, "inbox")
    lib, review, orig = (os.path.join(base, d) for d in ("library", "review", "originals"))
    os.makedirs(inbox, exist_ok=True)
    files = sorted(f for f in os.listdir(inbox) if not f.startswith(".") and os.path.isfile(os.path.join(inbox, f)))
    if not files:
        print("Nothing in", inbox)
        return
    plan = []                                     # [original, info, new name or None, flags or why]
    for f in files:
        info = read(os.path.join(inbox, f))
        new, note = naming.decide(info) if "error" not in info else (None, "could not read: " + info["error"])
        plan.append([f, info, new, note])
    # Photos taken in the same second: -1, -2 ... on every one of them, in original file name order.
    groups = {}
    for row in plan:
        if row[2] and row[1]["kind"] == "photo":
            groups.setdefault(row[2], []).append(row)
    for name, rows in groups.items():
        if len(rows) > 1:
            for n, row in enumerate(rows, 1):
                row[2] = naming.clash(name, n, "photo")
    # Never overwrite: a name already in the library, or taken earlier in this run, gets the next number.
    taken = set(os.listdir(lib)) if os.path.isdir(lib) else set()
    for row in plan:
        if row[2]:
            name, n = row[2], 2
            while name in taken:
                name, n = naming.clash(row[2], n, row[1]["kind"]), n + 1
            row[2] = name
            taken.add(name)

    now = datetime.datetime.now().isoformat(timespec="seconds")
    with open(os.path.join(base, "preview.csv"), "w", newline="") as pv:
        w = csv.writer(pv)
        w.writerow(["new name", "original name", "source path", "flags"])
        for f, info, new, note in plan:
            w.writerow([new or "(review)", f, info["path"], note])
            print("%-40s  %s%s" % (f, new or "REVIEW", "   [%s]" % note if note else ""))
    if not go:
        print("\nNothing changed. Look at preview.csv, then run again with --go.")
        return
    for d in (lib, review, orig):
        os.makedirs(d, exist_ok=True)
    log_new = not os.path.exists(os.path.join(base, "rename_log.csv"))
    with open(os.path.join(base, "rename_log.csv"), "a", newline="") as lg:
        w = csv.writer(lg)
        if log_new:
            w.writerow(["time", "original name", "new name", "flags"])
        for f, info, new, note in plan:
            src = info["path"]
            if new:
                dest = os.path.join(lib, new)
                shutil.copy2(src, dest)
                if os.path.getsize(dest) != os.path.getsize(src):
                    sys.exit("Copy of %s is the wrong size; stopped, nothing else moved." % f)
                finder_comment(dest, f)
                keep = os.path.join(orig, f)
                n = 2
                while os.path.exists(keep):
                    keep, n = os.path.join(orig, naming.clash(f, n, "")), n + 1
                shutil.move(src, keep)
                w.writerow([now, f, new, note])
            else:
                dest, n = os.path.join(review, f), 2
                while os.path.exists(dest):
                    dest, n = os.path.join(review, naming.clash(f, n, "")), n + 1
                shutil.move(src, dest)
                with open(os.path.join(review, "why.txt"), "a") as wy:
                    wy.write("%s\t%s\n" % (os.path.basename(dest), note))
    named = sum(1 for r in plan if r[2])
    print("\n%d named into library/, %d left in review/." % (named, len(plan) - named))


def sync(base, card, go):
    """Copy library files that are not on the card yet, to the card's root. Nothing on the card is
    changed or deleted, and no folder on it (.sant_os, PortMaster, a port's folder) is entered."""
    lib = os.path.join(base, "library")
    if not os.path.isdir(card):
        sys.exit("Card not found at %s (is it in the Mac? Name it with --card /Volumes/NAME)" % card)
    n = 0
    for f in sorted(os.listdir(lib)) if os.path.isdir(lib) else []:
        src, dest = os.path.join(lib, f), os.path.join(card, f)
        if f.startswith(".") or not os.path.isfile(src):
            continue
        if os.path.exists(dest):
            if os.path.getsize(dest) != os.path.getsize(src):
                print("left alone: %s (a different file with this name is already on the card)" % f)
            continue
        print(("copy " if go else "would copy ") + f)
        if go:
            shutil.copyfile(src, dest)            # FAT has no Mac metadata: copy the bytes only
        n += 1
    print("Card: " + card)
    print("%d new file%s for the card." % (n, "" if n == 1 else "s") + ("" if go or not n else " Run again with --go to copy."))


def main():
    a = sys.argv[1:]
    opt = lambda k, d: a[a.index(k) + 1] if k in a and a.index(k) + 1 < len(a) else d
    base = os.path.expanduser(opt("--base", "~/sant_os"))
    if "--sync" in a:
        sync(base, opt("--card", None) or find_card(), "--go" in a)
    else:
        file_all(base, "--go" in a)


if __name__ == "__main__":
    main()
