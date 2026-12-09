#!/usr/bin/env python3
"""sant_inbox.py: name new files and file them into the Sant OS library, then copy them to the card.

Runs on the Mac, not on the handheld. Python 3 standard library only.

    python3 sant_inbox.py              show what it would do, change nothing
    python3 sant_inbox.py --go         do it
    python3 sant_inbox.py --sync       copy new library files to the files card (add --go to copy)
    python3 sant_inbox.py --sync --card /Volumes/NAME    name the card yourself

The files card goes in the handheld's second slot (TF2); its whole root is Sant OS's files folder.
--sync finds it by the .sant_os folder Sant OS leaves on it (put one there yourself on a new card:
mkdir /Volumes/NAME/.sant_os), else uses the old /Volumes/SANT_OS/sant-files.
It only adds files: it never renames, changes or deletes anything on the card, never touches
.sant_os (reading places are kept by path) or ports/ (PortMaster), and copies bytes only, so no ._ files are made.

Folders, under ~/sant_os (or --base):
    inbox/      drop new files here
    library/    named copies, in folders (the same layout goes onto the card)
    review/     files it could not name with confidence, left for you, with review/why.txt
    originals/  every original, untouched, after its copy is filed
    sant_inbox.log   one line per file: time, original, where it went

It reads what is already in the file first (EPUB metadata, PDF text, photo dates, contact names,
the first line of a note), and uses OCR only for scans and pictures without a camera date:
macOS Vision through ocr.swift, else tesseract, else none. The rules for the new name are in
naming.py. It never deletes or overwrites a file.
"""
import datetime, glob, os, re, shutil, struct, subprocess, sys, tempfile, zipfile
import naming

HERE = os.path.dirname(os.path.abspath(__file__))
KEEP_OFF = ("ports",)                      # card folders that belong to something else (PortMaster): never written
OLD_CARD = "/Volumes/SANT_OS/sant-files"   # the system card's files folder (old layout)


def find_card():
    """The files card in the second slot: its whole root is the files folder, and Sant OS has left a
    .sant_os folder there once it has run. Else the old folder on the system card."""
    cards = sorted(glob.glob("/Volumes/*/.sant_os"))
    if len(cards) == 1:
        return os.path.dirname(cards[0])
    if len(cards) > 1:
        sys.exit("More than one Sant OS card: %s. Pick one with --card." % ", ".join(os.path.dirname(c) for c in cards))
    return OLD_CARD
KINDS = {".epub": "book", ".vcf": "person", ".ics": "event", ".md": "note", ".txt": "note",
         ".png": "picture", ".jpg": "picture", ".jpeg": "picture", ".gif": "picture", ".bmp": "picture",
         ".heic": "picture", ".pdf": "document", ".tif": "picture", ".tiff": "picture"}


def run(cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=120).stdout
    except (OSError, subprocess.SubprocessError):
        return ""


def iso(s):
    """The first date in a string, as 2026-12-09, or ''."""
    m = re.search(r"((?:19|20)\d\d)[-:/]?(\d\d)[-:/]?(\d\d)", s or "")
    if not m:
        return ""
    try:
        return datetime.date(*map(int, m.groups())).isoformat()
    except ValueError:
        return ""


# ---------- reading what is already there ----------
def read_epub(p, info):
    with zipfile.ZipFile(p) as z:
        cont = z.read("META-INF/container.xml").decode("utf-8", "replace")
        opf = z.read(re.search(r'full-path="([^"]+)"', cont).group(1)).decode("utf-8", "replace")
    tag = lambda t: (re.search(r"<dc:%s[^>]*>([^<]*)<" % t, opf) or [None, ""])[1].strip()
    info.update(title=tag("title"), author=tag("creator"), date=iso(tag("date")), how="metadata")


def read_pdf(p, info):
    meta = run(["pdfinfo", "-isodates", p]) or run(["mdls", "-name", "kMDItemTitle", "-name", "kMDItemContentCreationDate", p])
    t = re.search(r'^(?:Title:\s*|kMDItemTitle\s*=\s*")(.+?)"?$', meta, re.M)
    info["title"] = t.group(1).strip() if t and t.group(1).strip() != "(null)" else ""
    d = re.search(r"(?:CreationDate:|kMDItemContentCreationDate\s*=)\s*(.+)", meta)
    info["date"] = iso(d.group(1)) if d and re.search(r"\d{4}-\d\d-\d\d", d.group(1)) else ""
    text = run(["pdftotext", "-l", "3", p, "-"]) if shutil.which("pdftotext") else run(["mdls", "-raw", "-name", "kMDItemTextContent", p])
    if len(text.strip()) > 40:                    # a date written in the document beats the file's own
        info.update(text=text[:4000], how="text", date=iso(text[:4000]) or info["date"])


def exif_date(p):
    """DateTimeOriginal (or DateTime) from a JPEG's EXIF, or ''."""
    with open(p, "rb") as f:
        data = f.read(256 * 1024)
    i = data.find(b"Exif\0\0")
    if i < 0:
        return ""
    t = data[i + 6:]
    e = "<" if t[:2] == b"II" else ">"
    def ifd(off):
        out = {}
        n = struct.unpack(e + "H", t[off:off + 2])[0]
        for k in range(n):
            tag, typ, cnt, val = struct.unpack(e + "HHII", t[off + 2 + 12 * k: off + 14 + 12 * k])
            out[tag] = (typ, cnt, val)
        return out
    try:
        main = ifd(struct.unpack(e + "I", t[4:8])[0])
        tags = dict(main)
        if 0x8769 in main:
            tags.update(ifd(main[0x8769][2]))
        for tag in (0x9003, 0x0132):
            if tag in tags:
                v = tags[tag][2]
                return iso(t[v:v + 19].decode("ascii", "replace"))
    except (struct.error, IndexError):
        pass
    return ""


def read_picture(p, info):
    d = exif_date(p) if info["ext"] in (".jpg", ".jpeg") else ""
    if not d and sys.platform == "darwin":       # HEIC and others: ask Spotlight for the photo's date
        out = run(["mdls", "-raw", "-name", "kMDItemContentCreationDate", p])
        d = iso(out) if run(["mdls", "-raw", "-name", "kMDItemAcquisitionModel", p]).strip() not in ("", "(null)") else ""
    if d:
        info.update(date=d, how="metadata")     # a camera photo: no OCR


def read_vcf(p, info):
    t = open(p, encoding="utf-8", errors="replace").read()
    m = re.search(r"^FN[^:]*:(.+)$", t, re.M)
    info.update(title=m.group(1).strip() if m else "", how="metadata")


def read_ics(p, info):
    t = open(p, encoding="utf-8", errors="replace").read()
    s = re.search(r"^SUMMARY[^:]*:(.+)$", t, re.M)
    d = re.search(r"^DTSTART[^:]*:(\d{8})", t, re.M)
    info.update(title=s.group(1).strip() if s else "", date=iso(d.group(1)) if d else "", how="metadata")


def read_note(p, info):
    info.update(text=open(p, encoding="utf-8", errors="replace").read(4000), how="text")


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
    ext = os.path.splitext(p)[1].lower()
    info = dict(path=p, ext=ext, kind=KINDS.get(ext, "other"), title="", author="", date="", text="", how="")
    readers = {"book": read_epub, "document": read_pdf, "picture": read_picture, "person": read_vcf,
               "event": read_ics, "note": read_note}
    try:
        if info["kind"] in readers:
            readers[info["kind"]](p, info)
    except Exception as e:                        # a damaged file goes to review, it does not stop the run
        info["error"] = str(e)
        return info
    if info["kind"] in ("document", "picture") and not info["how"]:
        info["text"] = ocr(p)[:4000]
        info["how"] = "ocr" if info["text"].strip() else ""
        if info["how"] and not info["date"]:
            info["date"] = iso(info["text"])
    return info


# ---------- moving files, never overwriting ----------
def free_name(path):
    base, ext = os.path.splitext(path)
    n = 2
    while os.path.exists(path):
        path = "%s_%d%s" % (base, n, ext)
        n += 1
    return path


def put(src, dest, go, move=False):
    dest = free_name(dest)
    if go:
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        (shutil.move if move else shutil.copy2)(src, dest)
    return dest


def file_all(base, go):
    inbox, log = os.path.join(base, "inbox"), os.path.join(base, "sant_inbox.log")
    os.makedirs(inbox, exist_ok=True)
    names = sorted(f for f in os.listdir(inbox) if not f.startswith(".") and os.path.isfile(os.path.join(inbox, f)))
    if not names:
        print("Nothing in", inbox)
    for f in names:
        p = os.path.join(inbox, f)
        info = read(p)
        folder, name = naming.decide(info) if "error" not in info else (None, "could not read: " + info["error"])
        now = datetime.datetime.now().isoformat(timespec="seconds")
        if folder:
            dest = put(p, os.path.join(base, "library", folder, name), go)
            put(p, os.path.join(base, "originals", f), go, move=True)
            line = "%s\t%s\tfiled\t%s" % (now, f, os.path.relpath(dest, base))
        else:
            dest = put(p, os.path.join(base, "review", f), go, move=True)
            line = "%s\t%s\treview\t%s" % (now, f, name)
            if go:
                with open(os.path.join(base, "review", "why.txt"), "a") as w:
                    w.write("%s\t%s\n" % (os.path.basename(dest), name))
        print(("" if go else "would: ") + line.split("\t", 1)[1].replace("\t", "  "))
        if go:
            with open(log, "a") as w:
                w.write(line + "\n")
    if names and not go:
        print("\nNothing changed. Run again with --go to do it.")


def sync(base, card, go):
    """Copy library files that are not on the card yet. Nothing on the card is changed or deleted."""
    lib = os.path.join(base, "library")
    if not os.path.isdir(card):
        sys.exit("Card not found at %s (is it in the Mac? Name it with --card /Volumes/NAME)" % card)
    n = 0
    for d, dirs, files in os.walk(lib):
        dirs[:] = [x for x in dirs if not x.startswith(".") and not (d == lib and x.lower() in KEEP_OFF)]
        for f in files:
            if f.startswith("."):
                continue
            src = os.path.join(d, f)
            dest = os.path.join(card, os.path.relpath(src, lib))
            if os.path.exists(dest):
                continue
            print(("copy " if go else "would copy ") + os.path.relpath(src, lib))
            if go:
                os.makedirs(os.path.dirname(dest), exist_ok=True)
                shutil.copyfile(src, dest)        # FAT has no Mac metadata: copy the bytes only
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
