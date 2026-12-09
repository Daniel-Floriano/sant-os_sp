"""naming.py: the naming convention, in one place.

sant_inbox.py reads a file and hands decide() what it found. decide() answers with the new name,
or with None and a reason, which sends the file to review. Every file sits at the card's root (no
folders), so the name alone has to say what the file is and keep it unique. Change only this file to
change the convention.

THESE RULES ARE PLACEHOLDERS until Daniel's handoff file from the renaming project replaces them.
For now: the day first (2026-12-09), then the title, lowercase with underscores (CLAUDE.md).

What the app needs (from c/files.c and rust/src/files.rs, both versions alike):
  - It reads every file under sant-files/, in any folder, and sorts it by extension only.
    People = .vcf, Things = .epub (books), .png .jpg .jpeg .gif .bmp (pictures), .md .txt (notes).
    .ics .csv .mkv .flac .ffv1 are counted but not shown yet. Places is not built yet.
    PDF, DOCX and the rest are not shown at all.
  - The app ignores folders, and on the files card everything sits at the root, so the name alone
    tells files apart. Names starting with a dot are skipped.
  - Lists are sorted by file name, case ignored, and notes and pictures show the name without its
    extension as the title. Books show the title inside the EPUB, not the file name.
  - The card is FAT, so : * ? " < > | \\ are not allowed in names.
  - Your place in a book is kept by its path, so a book should keep its name once it is on the card.

info has: path, ext (".pdf"), kind ("book" "picture" "note" "person" "event" "document" "other"),
title, author, date ("2026-12-09" or ""), text (first part of the text, or OCR), how ("metadata",
"text", "ocr" or "").
"""
import datetime, re

KINDS = ("person", "event", "book", "picture", "note", "document")   # kinds it names; the rest go to review


def clean(s, n=60):
    """Lowercase with underscores, safe on FAT: 'Ada Lovelace: Notes' -> 'ada_lovelace_notes'."""
    s = re.sub(r"[^\w]+", "_", s.lower(), flags=re.UNICODE).strip("_")
    return s[:n].rstrip("_")


def first_line(text):
    for line in text.splitlines():
        line = line.strip(" #\t")
        if len(line) >= 3:
            return line
    return ""


def decide(info):
    """Every name starts with its day, 2026-12-09, because Sant OS puts each file in the calendar
    on the day its name starts with. Books and contacts have no day of their own that fits, so
    they get the day they were filed. Anything else without a sure date goes to review."""
    if info["kind"] not in KINDS:
        return None, "not a kind Sant OS knows"
    title = info["title"] or first_line(info["text"])
    date = info["date"]
    if info["kind"] in ("book", "person"):
        if not title:
            return None, "%s with no %s" % (("book", "title") if info["kind"] == "book" else ("contact", "name"))
        date = datetime.date.today().isoformat()
        parts = [date, clean(info["author"], 30), clean(title)]
    elif info["kind"] == "picture" and info["how"] == "metadata":
        parts = [date, clean(title) or "photo"]
    else:
        if not title or not date:
            return None, "no %s found" % ("title" if not title else "date")
        parts = [date, clean(title)]
    if not re.match(r"\d{4}-\d\d-\d\d$", parts[0] or ""):
        return None, "no date found"
    return "_".join(p for p in parts if p) + info["ext"], ""
