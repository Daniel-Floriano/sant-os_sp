"""naming.py: Daniel's naming convention, in one place.

From the "File naming rules handoff" doc (renaming project, 2026-12-10). sant_inbox.py reads a file
and hands decide() what it found; decide() answers with the new name and any flags, or with None
and the reason, which sends the file to review. Change only this file to change the convention.

Parts are joined by " - ". Date parts are joined by dots and zero-padded.
  Documents, frequent (receipts, invoices, statements, letters, emails):
      YYYY.MM.DD[.HH.MM] - Type - Sender[ - Person]          2026.12.07.03.38 - Receipt - Anthropic
  Documents, infrequent or official (agencies, schools, certificates, licenses):
      YYYY.MM.DD[.HH.MM] - Source - [Sub-unit - ]Type[ - Signed][ - Person]
                          2025.10.31 - State of Alaska - Dept. of Motor Vehicles - Temporary Drivers License
  Photos:  YYYY.MM.DD.HH.MM.SS[-n].ext   from EXIF DateTimeOriginal, local time, extension as it was
  Books:   (YYYY) - Author, Author - (Series)[##] - Title.epub
Not in the handoff yet (my stopgap, same style): events YYYY.MM.DD[.HH.MM] - Summary.ics,
notes YYYY.MM.DD - Title.md, contacts Full Name.vcf.

Daniel has no folders: everything sits at the card's root and Sant OS reads the day off the start
of the name for the calendar. On a clash: photos get -n, everything else " (n)"; never overwrite.

info has: name (the original file name), ext (as it was, ".JPG"), kind ("book" "photo" "document"
"note" "event" "person" "other"), text, and per kind:
  photo     taken "2022:05:28 06:23:29" (EXIF DateTimeOriginal)
  book      title, authors [..], editors [..], series, series_index, year, added_year
  event     title, start "20261224T180000"
  person    title
  document  title, text_date, name_date, meta_date: each (YYYY.MM.DD, HH.MM or "")
"""
import re

# Documents. Grow these lists as new kinds of mail come in; a document is named only when its type
# and its sender are both found, otherwise it goes to review for Daniel.
FREQUENT_TYPES = ["Receipt", "Invoice", "Statement", "Letter", "Email"]
OFFICIAL_TYPES = ["Temporary Drivers License", "License Renewal", "Syllabus", "Certificate", "License"]
SENDERS = {  # text to look for (lowercase) -> the name parts, broadest first
    "anthropic": "Anthropic",
    "division of motor vehicles": "State of Alaska - Dept. of Motor Vehicles",
    "office of children's services": "State of Alaska - Dept. of Health and Social Services - Office of Child Services",
    "nazarene bible college": "Nazarene Bible College",
}
PEOPLE = ["Daniel Santos"]   # full names to end a document with when it is about them

MAX = 255


def safe(s):
    """Drop what macOS and the FAT card refuse in a name. Apostrophes, ampersands and commas stay."""
    s = re.sub(r'[/\\:*?"<>|\x00-\x1f]', "", s)
    return re.sub(r"\s+", " ", s).strip()


def title_text(t):
    """A colon becomes ' - ', except in a verse reference, where it becomes a dot (Mark 1-8:26)."""
    t = re.sub(r"(\d):(\d)", r"\1.\2", t)
    return safe(re.sub(r"\s*:\s*", " - ", t))


def person(n):
    """'Charlesworth, James H.' or 'Charlesworth| James H.;' -> 'James H. Charlesworth'."""
    n = n.replace("|", ",").strip(" ;")
    if n.count(",") == 1 and not re.search(r",\s*(Jr|Sr|I+|IV)\.?$", n):
        last, first = [x.strip() for x in n.split(",")]
        n = first + " " + last
    return safe(n)


def series_number(i):
    x = float(i)
    return "%02d" % x if x == int(x) else "%04.1f" % x


def book(info, flags):
    if not info["year"]:
        return None, "no publication year in the EPUB (look it up: copyright page, publisher)"
    if info["added_year"] and info["year"] > info["added_year"]:
        return None, "year %s is after the book was added, so it is a placeholder (look it up)" % info["year"]
    names = info["authors"] or info["editors"]
    if not names or not info["title"]:
        return None, "book with no %s" % ("author" if not names else "title")
    if not info["authors"]:
        flags.append("editors used as authors")
    parts = ["(%s)" % info["year"], ", ".join(person(n) for n in names)]
    if info["series"]:
        idx = series_number(info["series_index"]) if info["series_index"] else ""
        parts.append("(%s)%s" % (safe(info["series"]), "[%s]" % idx if idx else ""))
    parts.append(title_text(info["title"]))
    flags.append("named from the EPUB's own metadata")
    return " - ".join(parts), ""


def photo(info, flags):
    m = re.match(r"(\d{4}):(\d\d):(\d\d) (\d\d):(\d\d):(\d\d)", info.get("taken", ""))
    if not m:
        return None, "picture with no camera date: treat it as a scan"
    return ".".join(m.groups()), ""


def stamp(d):
    """(YYYY.MM.DD, HH.MM) -> 'YYYY.MM.DD.HH.MM', or the date alone."""
    return d[0] + ("." + d[1] if d[1] else "")


def document(info, flags):
    when = info["text_date"] or info["name_date"] or info["meta_date"]    # content, old name, metadata
    if not when:
        return None, "no date found in the document, its old name or its metadata"
    if not info["text_date"]:
        flags.append("date from the %s" % ("old file name" if info["name_date"] else "file's metadata"))
    text = info["text"].lower()
    kind = next((t for t in FREQUENT_TYPES + OFFICIAL_TYPES if re.search(r"\b%s\b" % t.lower(), text)), "")
    sender = next((v for k, v in SENDERS.items() if k in text), "")
    if not kind or not sender:
        return None, "found %s; add it to naming.py or name it yourself" % (
            "type %s but no known sender" % kind if kind else "sender %s but no document type" % sender if sender
            else "neither type nor sender")
    parts = [stamp(when)] + ([kind, sender] if kind in FREQUENT_TYPES else [sender, kind])
    if kind not in FREQUENT_TYPES and re.search(r"/s/|\bsigned\b|signature:", text):
        parts.append("Signed")
        flags.append("check 'Signed'")
    who = next((p for p in PEOPLE if p.lower() in text), "")
    if who:
        parts.append(who)
        flags.append("check the person")
    return " - ".join(parts), ""


def event(info, flags):
    m = re.match(r"(\d{4})(\d\d)(\d\d)(?:T(\d\d)(\d\d))?", info.get("start", ""))
    if not m or not info["title"]:
        return None, "event with no %s" % ("date" if not m else "summary")
    d = ".".join(m.groups()[:3]) + ("." + ".".join(m.groups()[3:]) if m.group(4) else "")
    return d + " - " + title_text(info["title"]), ""


def note(info, flags):
    when = info.get("text_date") or info.get("name_date")
    title = next((l.strip(" #\t") for l in info["text"].splitlines() if len(l.strip(" #\t")) >= 3), "")
    if not when or not title:
        return None, "note with no %s" % ("date" if not when else "title")
    return stamp(when) + " - " + title_text(title)[:120], ""


def contact(info, flags):
    return (person(info["title"]), "") if info["title"] else (None, "contact with no name")


RULES = {"book": book, "photo": photo, "document": document, "event": event, "note": note, "person": contact}


def decide(info):
    """(new name with extension, flags) or (None, why it goes to review)."""
    rule = RULES.get(info["kind"])
    if not rule:
        return None, "not a kind Sant OS knows"
    flags = []
    name, why = rule(info, flags)
    if not name:
        return None, why
    name = name + (info["ext"] if info["kind"] == "photo" else info["ext"].lower())
    if len(name.encode()) > MAX:
        return None, "name longer than %d bytes: %s" % (MAX, name)
    return name, "; ".join(flags)


def clash(name, n, kind):
    """The n-th name for a file whose name is taken: photos -n, everything else ' (n)'."""
    base, ext = re.match(r"(.*?)(\.[^.]*)?$", name).groups()
    return "%s%s%d%s%s" % (base, "-" if kind == "photo" else " (", n, "" if kind == "photo" else ")", ext or "")
