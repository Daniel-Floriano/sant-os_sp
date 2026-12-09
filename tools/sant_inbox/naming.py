"""naming.py: the naming convention, in one place.

sant_inbox.py reads a file and hands decide() what it found. decide() answers with the folder and
the new name, or with None and a reason, which sends the file to review. Change only this file to
change the convention.

THESE RULES ARE PLACEHOLDERS until Daniel's handoff file from the renaming project replaces them.
For now: lowercase with underscores (CLAUDE.md), a date first when there is one, then the title.

What the app needs (from c/files.c and rust/src/files.rs, both versions alike):
  - It reads every file under sant-files/, in any folder, and sorts it by extension only.
    People = .vcf, Things = .epub (books), .png .jpg .jpeg .gif .bmp (pictures), .md .txt (notes).
    .ics .csv .mkv .flac .ffv1 are counted but not shown yet. Places is not built yet.
    PDF, DOCX and the rest are not shown at all.
  - Folders are only for you: the app ignores them. Names starting with a dot are skipped.
  - Lists are sorted by file name, case ignored, and notes and pictures show the name without its
    extension as the title. Books show the title inside the EPUB, not the file name.
  - The card is FAT, so : * ? " < > | \\ are not allowed in names.
  - Your place in a book is kept by its path, so a book should keep its name once it is on the card.

info has: path, ext (".pdf"), kind ("book" "picture" "note" "person" "event" "document" "other"),
title, author, date ("2026-12-09" or ""), text (first part of the text, or OCR), how ("metadata",
"text", "ocr" or "").
"""
import re

FOLDERS = {                      # kind -> folder under the library (the app ignores folders)
    "person": "people",
    "event": "days",
    "book": "things/books",
    "picture": "things/pictures",
    "note": "things/notes",
    "document": "things/documents",
}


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
    folder = FOLDERS.get(info["kind"])
    if not folder:
        return None, "not a kind Sant OS knows"
    title = info["title"] or first_line(info["text"])
    date = info["date"]
    if info["kind"] == "book":
        if not title:
            return None, "book with no title"
        parts = [clean(info["author"], 30), clean(title)]
    elif info["kind"] == "person":
        if not title:
            return None, "contact with no name"
        parts = [clean(title)]
    elif info["kind"] == "picture" and info["how"] == "metadata":
        if not date:
            return None, "photo with no date"
        parts = [date, clean(title) or "photo"]
    else:
        if not title or not date:
            return None, "no %s found" % ("title" if not title else "date")
        parts = [date, clean(title)]
    name = "_".join(p for p in parts if p)
    if not name:
        return None, "nothing to name it by"
    return folder, name + info["ext"]
