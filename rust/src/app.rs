//! The screens, drawn the same way as the C version: each frame is drawn from scratch into a cell
//! grid, and only the changed cells go to the terminal. Day and month views follow the Bash
//! prototype (v0.9.1); the reader, contents, focus mode, pictures and settings are new.

use crate::cal::*;
use crate::doc::{self, Doc};
use crate::files::{self, Files};
use crate::image;
use crate::places::{Place, Places};
use crate::sound;
use crate::term::{Key, Screen, Term, BOLD, DIM, QUIT, RESIZED, REV, UNDER};
use crate::text::{clip, dwidth, nchars, wrap};
use crate::vcf::{Person, RS};
use core::sync::atomic::Ordering;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[path = "net.rs"]
mod net;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const TITLE_1: &str = "█▄ █ █▀█ █ █ █▀█ █▀"; // "Nouns" in two rows of block letters
const TITLE_2: &str = "█ ▀█ █▄█ █▄█ █ █ ▄█";
const ITEMS: [&str; 3] = ["People", "Places", "Things"];
const PEOPLE: usize = 0;
const THINGS: usize = 2;
const GAP: i64 = 12;
const LABW: usize = 8;
const PW_MIN: i64 = 30;
const PW_MAX: i64 = 48;
const MONTHS: [&str; 12] = ["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST",
    "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"];
const DAYNAMES: [&str; 7] = ["MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY"];
/// One colour per kind of noun (Nord palette): People nord12, Places nord14, Things nord8. Text only.
const HUE: [u32; 3] = [0xd08770, 0xa3be8c, 0x88c0d0];
const SIZES: [&str; 3] = ["small", "medium", "large"];
const SIZE_NOTE: [&str; 3] = ["80 × 30 characters", "64 × 24 characters", "53 × 20 characters"];

/// Block letters for the month heading: 4 pixel rows per glyph ('#' on), the same table as c/views.c.
const BLOCKS: [&str; 37] = [
    "A###|#.#|###|#.#", "B##.|###|#.#|###", "C###|#..|#..|###", "D##.|#.#|#.#|##.", "E###|##.|#..|###",
    "F###|##.|#..|#..", "G###|#..|#.#|###", "H#.#|###|#.#|#.#", "I###|.#.|.#.|###", "J..#|..#|#.#|###",
    "K#.#|##.|#.#|#.#", "L#..|#..|#..|###", "M#...#|##.##|#.#.#|#...#", "N#..#|##.#|#.##|#..#",
    "O###|#.#|#.#|###", "P###|#.#|###|#..", "Q###|#.#|###|..#", "R###|#.#|##.|#.#", "S###|#..|..#|###",
    "T###|.#.|.#.|.#.", "U#.#|#.#|#.#|###", "V#.#|#.#|#.#|.#.", "W#...#|#.#.#|##.##|#...#", "X#.#|.#.|.#.|#.#",
    "Y#.#|#.#|.#.|.#.", "Z###|..#|#..|###", "0###|#.#|#.#|###", "1.#.|##.|.#.|###", "2##.|..#|#..|###",
    "3###|.##|..#|###", "4#.#|#.#|###|..#", "5###|##.|..#|##.", "6#..|###|#.#|###", "7###|..#|.#.|.#.",
    "8###|###|#.#|###", "9###|#.#|###|..#", " ..|..|..|..",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum View { Day, Month, Reader, Contents, Focus, Picture, Settings, Library, Network, Wifi, Keys, Bt }

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThingKind { Book, Picture, Note, Port }

struct Thing {
    path: PathBuf,
    kind: ThingKind,
    day: Option<i64>, // from a name that starts YYYY-MM-DD
    meta: bool,
    title: String,
    author: String,
    err: String,
    parts: usize,
    size: Option<(usize, usize)>,
}

struct Word { w: String, blk: usize }

/// An open book or note: the wrapped part, and the words of the part for focus mode.
struct Reader {
    path: PathBuf,
    doc: Doc,
    p: Place,
    lines: Vec<(String, usize, bool)>, // text, paragraph, bold
    wrapped: Option<(usize, usize)>,   // (width, part) the lines were made for
    top: usize,
    words: Vec<Word>,
    words_ch: Option<usize>,
    wi: usize,
    playing: bool,
    due: Instant,
    fview: u8, // 0 word, 1 sentence, 2 page
    page0: usize,
    csel: usize,
}

pub struct App {
    t: Term,
    s: Screen,
    w: i64, h: i64,
    y1: i64, ltop: i64, lbot: i64, ih: i64, slots: i64, lx: i64, lw: i64, px: i64, pw: i64,
    view: View,
    home_view: View, // where B leaves a book or picture: the day view or the library
    item: usize,
    lsel: [usize; 3],
    libsel: usize,
    root_arg: Option<String>,
    selday: i64,
    today: i64,
    th: i32, tn: i32,
    msg: String,
    help: bool,
    quit: bool,
    root_dir: Option<PathBuf>,
    root_err: String,
    files: Files,
    people: Vec<Person>,
    things: Vec<Thing>,
    places: Places,
    r: Option<Reader>,
    pic: usize,
    fb: Option<image::Fb>,
    size_cur: usize,
    size_sel: usize,
    snd_on: bool,        // sound: button sounds, the music (a piece or none) and one volume; these apply at once
    mus: Option<usize>,
    volume: i32,
    row: usize,          // the settings row chosen
    net: net::Net,       // Menu > Network
    pane: Vec<(String, usize, String, char)>, // label, indent, text, style (b d n r)
}

/// The battery as one heart that changes colour every 25%: 💚 💛 🧡 ❤ (empty with no battery).
/// SANT_BATTERY names a capacity file instead, for tests.
fn battery_heart() -> &'static str {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|s| s.split_whitespace().next()?.parse::<i32>().ok());
    let cap = match std::env::var("SANT_BATTERY").ok().filter(|s| !s.is_empty()) {
        Some(f) => read(f.into()),
        None => std::fs::read_dir("/sys/class/power_supply").ok().and_then(|d| d.flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .find(|e| std::fs::read_to_string(e.path().join("type")).map_or(false, |t| t.starts_with("Battery")))
            .and_then(|e| read(e.path().join("capacity")))),
    };
    match cap { None => "", Some(c) if c > 75 => "💚", Some(c) if c > 50 => "💛", Some(c) if c > 25 => "🧡", _ => "❤" }
}

impl App {
    pub fn new(root_arg: Option<String>, root_dir: Option<PathBuf>, root_err: String, files: Files, people: Vec<Person>) -> App {
        let places = Places::load(root_dir.as_deref());
        let mut a = App {
            t: Term::new(), s: Screen::new(), w: 80, h: 24, y1: 0, ltop: 0, lbot: 0, ih: 2, slots: 1, lx: 0, lw: 24, px: 0, pw: 30,
            view: View::Day, home_view: View::Day, item: 0, lsel: [0; 3], libsel: 0, root_arg, selday: 0, today: 0, th: 0, tn: 0,
            msg: String::new(), help: true, quit: false, root_dir, root_err, files, people, things: Vec::new(), places, r: None,
            pic: 0, fb: None, size_cur: 0, size_sel: 0, snd_on: true, mus: Some(0), volume: 6, row: 0, net: Default::default(), pane: Vec::new(),
        };
        a.build_things();
        a
    }

    /// Things: books, then pictures, then notes, then games (ports), each sorted by name.
    fn build_things(&mut self) {
        let mut notes = self.files.md.clone();
        notes.extend(self.files.txt.iter().cloned());
        files::sort_by_name(&mut notes);
        self.things.clear();
        let f = &self.files;
        for (list, kind) in [(&f.epub, ThingKind::Book), (&f.pictures, ThingKind::Picture), (&notes, ThingKind::Note), (&f.ports, ThingKind::Port)] {
            for path in list.iter().cloned() {
                let mut title = files::base_name(&path);
                let b = title.as_bytes();
                let mut day = None;
                // the day it belongs to: a name starting YYYY.MM.DD (Daniel's naming: "2026.12.24.18.00 - Dinner -
                // Mum.ics") or YYYY-MM-DD, then the end or one of '.', ' ', '-', '_'
                if b.len() >= 10 && (b[4] == b'.' || b[4] == b'-') && b[7] == b[4] && (b.len() == 10 || b". -_".contains(&b[10]))
                    && (0..10).all(|i| i == 4 || i == 7 || b[i].is_ascii_digit()) {
                    let (y, m, d): (i64, i64, i64) = (title[..4].parse().unwrap(), title[5..7].parse().unwrap(), title[8..10].parse().unwrap());
                    if (1..=12).contains(&m) && d >= 1 && d <= month_len(y, m) { day = Some(days_from_civil(y, m, d)); }
                }
                if kind == ThingKind::Port { if let Some(i) = title.rfind('.') { title.truncate(i); } }
                self.things.push(Thing { path, kind, day, meta: false, title, author: String::new(), err: String::new(), parts: 0, size: None });
            }
        }
    }

    /// The files card went in or out: read the files again from the folder that should be shown.
    /// The same card, read again (a news sync has put new books on it).
    fn reload_files(&mut self) {
        let Some(root) = self.root_dir.clone() else { return };
        self.files = Files::scan(&root);
        self.people = crate::vcf::load(&self.files.vcf);
        self.build_things();
    }

    fn follow_card(&mut self) {
        let want = files::pick_root(self.root_arg.as_deref());
        if self.root_arg.is_some() { return; }
        let Some(w) = want else { return };
        let same = std::fs::canonicalize(&w).ok().zip(self.root_dir.clone()).map_or(false, |(a, b)| a == b);
        if same { return; }
        if self.view == View::Picture { self.image_hide(); }
        self.reader_close();
        if self.view != View::Month { self.view = View::Day; }
        let (root, err) = files::resolve_root(Some(&w));
        self.files = root.as_deref().map(Files::scan).unwrap_or_default();
        self.people = crate::vcf::load(&self.files.vcf);
        self.places = Places::load(root.as_deref());
        self.root_dir = root;
        self.root_err = err;
        self.build_things();
        self.lsel = [0; 3];
        self.msg = if std::env::var("SANT_CARD").map_or(false, |c| c == w) { "Files card in." } else { "Files card out: showing the system card's files." }.into();
    }

    fn put(&mut self, y: i64, x: i64, s: &str, at: u8) { self.s.put(y, x, s, at); }

    fn update_today(&mut self) {
        let (d, h, m) = now_local();
        self.today = d;
        self.th = h;
        self.tn = m;
    }

    // ---------- frame, header, footer ----------
    fn draw_header(&mut self) {
        self.update_today();
        let (y, m, d) = civil_from_days(self.selday);
        let moon = moon_face(self.selday * 86400 + 43200);
        let heart = battery_heart();
        let heart = if heart.is_empty() { String::new() } else { format!("  {}", heart) };
        let line = if self.selday == self.today {
            let home = std::env::var("HOME").unwrap_or_default();
            let wf = std::env::var("SANT_WEATHER_FILE").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| {
                match std::env::var("XDG_DATA_HOME").ok().filter(|s| !s.is_empty()) {
                    Some(x) => format!("{}/sant-os/weather", x),
                    None => format!("{}/.local/share/sant-os/weather", home),
                }
            });
            let weather: String = std::fs::read(&wf).ok().map(|b| {
                String::from_utf8_lossy(&b).split('\n').next().unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect()
            }).unwrap_or_default();
            format!("{:04}.{:02}.{:02}  {:02}:{:02}  {}{}{}{}", y, m, d, self.th, self.tn, moon, heart, if weather.is_empty() { "" } else { "  " }, weather)
        } else {
            format!("{:04}.{:02}.{:02}  {}{}", y, m, d, moon, heart)
        };
        let x = (self.w - dwidth(&line) as i64) / 2;
        self.put(1, x, &line, 0);
    }

    fn draw_frame(&mut self) {
        let (w, h) = (self.w, self.h);
        self.put(0, 0, "┌", 0); self.s.fill(0, 1, "─", w - 2, 0); self.put(0, w - 1, "┐", 0);
        for y in 1..h - 1 { self.put(y, 0, "│", 0); self.put(y, w - 1, "│", 0); }
        self.put(h - 1, 0, "└", 0); self.s.fill(h - 1, 1, "─", w - 2, 0); self.put(h - 1, w - 1, "┘", 0);
        let v = format!(" v{} ", VERSION);
        self.put(h - 1, w - 2 - v.len() as i64, &v, 0); // ends two cells before the corner, like the prototype
        self.s.fill(2, 3, "─", w - 6, 0);
        self.draw_header();
    }

    /// The footer: button help (hidden with Select) or a message on the left, and `right` at the right.
    fn draw_msg(&mut self, help: &str, right: &str) {
        let mut maxw = self.w - 6;
        if !right.is_empty() {
            let rw = dwidth(right) as i64;
            self.put(self.h - 2, self.w - 3 - rw, right, DIM);
            maxw -= rw + 2;
        }
        if self.msg.is_empty() && !self.help { return; }
        let s = clip(if self.msg.is_empty() { help } else { &self.msg }, maxw.max(2) as usize);
        self.put(self.h - 2, 3, &s, DIM);
    }

    // ---------- layout of the list and the pane ----------
    fn compute_layout(&mut self) {
        let y0 = (self.h * 3 / 10).max(5);
        self.y1 = y0 + 3;
        self.ltop = self.y1 + 2;
        self.lbot = self.h - 4;
        let rows = self.lbot - self.ltop + 1;
        self.ih = if rows >= 6 { 2 } else { 1 };
        self.slots = (rows / self.ih).max(1);
        for lw in [24, 20, 16] {
            self.lw = lw;
            self.lx = self.w / 2 - 4;
            self.px = self.lx + self.lw + 3;
            self.pw = self.w - 3 - self.px;
            if self.pw >= PW_MIN { break; }
        }
        if self.pw < PW_MIN {
            self.pw = PW_MIN;
            self.px = self.w - 3 - self.pw;
            self.lx = self.px - self.lw - 3;
            if self.lx < 3 { self.lx = 3; self.lw = self.px - 3 - self.lx; }
        }
        self.pw = self.pw.min(PW_MAX);
    }

    // ---------- the detail pane ----------
    fn pane_add(&mut self, label: &str, indent: usize, text: &str, style: char) {
        self.pane.push((label.into(), indent, text.into(), style));
    }

    fn pane_text(&mut self, label: &str, indent: usize, text: &str, width: usize, style: char) {
        for (i, l) in wrap(text, width).iter().enumerate() { self.pane_add(if i == 0 { label } else { "" }, indent, l, style); }
    }

    fn build_person_pane(&mut self, i: usize, w: usize) {
        let tw = w - LABW;
        let p = &self.people[i];
        let (name, src) = (p.name.clone(), p.src.clone());
        let fields: Vec<_> = p.fields.iter().map(|f| (f.kind.clone(), f.label.clone(), f.value.clone())).collect();
        self.pane.clear();
        self.pane_text("", 0, &name, w, 'b');
        self.pane_add("", 0, "", 'r');
        let mut note = None;
        for (kind, lab, val) in fields {
            if kind == "note" { note = Some(val); continue; }
            let v = val.replace(RS, " / ");
            let txt = if lab.is_empty() { v } else { format!("{} ({})", v, lab) };
            let kind = match kind.as_str() { "nick" => "aka", "rev" => "updated", k => k };
            self.pane_text(&kind.to_string(), LABW, &txt, tw, 'n');
        }
        if let Some(n) = note {
            self.pane_add("", 0, "", 'r');
            self.pane_text("", 0, &n.replace(RS, "\n"), w, 'n');
        }
        self.pane_add("", 0, "", 'n');
        self.pane_text("file", LABW, &src, tw, 'd');
    }

    fn build_info_pane(&mut self, w: usize) {
        self.pane.clear();
        self.pane_text("", 0, ITEMS[self.item], w, 'b');
        self.pane_add("", 0, "", 'r');
        self.pane_text("", 0, "Not built yet.", w, 'n');
        self.pane_add("", 0, "", 'n');
        if let Some(d) = self.root_dir.clone() {
            self.pane_text("", 0, &format!("Looking in {}", d.display()), w, 'd');
            self.pane_add("", 0, "", 'n');
            let f = &self.files;
            let rows = [("vcf", f.vcf.len(), "contact files"), ("ics", f.ics.len(), "calendar files"), ("csv", f.csv.len(), "tables"),
                ("md", f.md.len(), "notes"), ("txt", f.txt.len(), "text files"), ("epub", f.epub.len(), "books"),
                ("img", f.pictures.len(), "pictures"), ("mkv", f.mkv.len(), "videos"), ("flac", f.flac.len(), "audio files"),
                ("ffv1", f.ffv1.len(), "video files")];
            for (l, n, what) in rows { self.pane_add(l, LABW, &format!("{} {}", n, what), 'd'); }
        }
    }

    fn build_empty_pane(&mut self, w: usize) {
        self.pane.clear();
        let (head, what) = if self.item == PEOPLE { ("No contacts yet", ".vcf files") } else { ("Nothing here yet", "books, pictures or notes") };
        self.pane_text("", 0, head, w, 'b');
        self.pane_add("", 0, "", 'r');
        let t = if !self.root_err.is_empty() { self.root_err.clone() }
            else if let Some(d) = &self.root_dir { format!("No {} found in {}", what, d.display()) }
            else { "No folder found. Make a folder named sample next to this program, or start with: sant_os /path/to/folder".into() };
        self.pane_text("", 0, &t, w, 'n');
    }

    fn thing_meta(&mut self, i: usize) {
        let t = &mut self.things[i];
        if t.meta { return; }
        t.meta = true;
        match t.kind {
            ThingKind::Book => match doc::epub_meta(&t.path) {
                Some(m) if !m.spine.is_empty() => {
                    if !m.title.is_empty() { t.title = m.title; }
                    t.author = m.author;
                    t.parts = m.spine.len();
                }
                Some(_) => t.err = "This book has no chapters.".into(),
                None => t.err = "This does not look like an EPUB book.".into(),
            },
            ThingKind::Picture => {
                t.size = image::dimensions(&t.path);
                if t.size.is_none() { t.err = "This picture could not be read.".into(); }
            }
            ThingKind::Note | ThingKind::Port => {}
        }
    }

    fn build_thing_pane(&mut self, i: usize, w: usize) {
        let tw = w - LABW;
        self.thing_meta(i);
        self.pane.clear();
        let t = &self.things[i];
        let (title, err, author, parts, kind, size, path) = (t.title.clone(), t.err.clone(), t.author.clone(), t.parts, t.kind, t.size, t.path.clone());
        self.pane_text("", 0, &title, w, 'b');
        self.pane_add("", 0, "", 'r');
        if !err.is_empty() { self.pane_text("", 0, &err, w, 'n'); }
        match kind {
            ThingKind::Book => {
                if !author.is_empty() { self.pane_text("by", LABW, &author, tw, 'n'); }
                if parts > 0 { self.pane_text("length", LABW, &format!("{} {}", parts, if parts == 1 { "part" } else { "parts" }), tw, 'n'); }
            }
            ThingKind::Picture => if let Some((pw, ph)) = size { self.pane_text("size", LABW, &format!("{} × {} pixels", pw, ph), tw, 'n') },
            ThingKind::Port => self.pane_text("type", LABW, "game", tw, 'n'),
            ThingKind::Note => {
                let md = path.to_string_lossy().contains(".md") || path.to_string_lossy().contains(".MD");
                self.pane_text("type", LABW, if md { "Markdown note" } else { "text" }, tw, 'n');
            }
        }
        if let Some(day) = self.things[i].day {
            let (y, m, d) = civil_from_days(day);
            self.pane_text("day", LABW, &format!("{} {} {}", d, MONTHS[(m - 1) as usize], y), tw, 'n');
        }
        if kind != ThingKind::Picture && kind != ThingKind::Port {
            if let Some(p) = self.places.get(&path).filter(|p| p.chapter > 0 || p.para > 0) {
                let s = if kind == ThingKind::Book && parts > 0 { format!("part {} of {}", p.chapter + 1, parts) } else { format!("paragraph {}", p.para + 1) };
                self.pane_text("place", LABW, &s, tw, 'n');
            }
        }
        self.pane_add("", 0, "", 'n');
        self.pane_text("file", LABW, &files::base_name(&path), tw, 'd');
        self.pane_add("", 0, "", 'n');
        self.pane_text("", 0, match kind { ThingKind::Picture => "[A] to look", ThingKind::Port => "[A] to play", _ => "[A] to read" }, w, 'd');
    }

    fn draw_pane_lines(&mut self) {
        let avail = (self.lbot - self.ltop + 1) as usize;
        let lines = core::mem::take(&mut self.pane);
        for (r, (label, indent, text, style)) in lines.iter().enumerate().take(avail) {
            let y = self.ltop + r as i64;
            if lines.len() > avail && r == avail - 1 {
                self.put(y, self.px, &format!("… {} more lines", lines.len() - r), DIM);
                break;
            }
            let mut x = self.px;
            if !label.is_empty() {
                let l = format!("{:<7} ", label);
                self.put(y, x, &l, DIM);
                x += dwidth(&l) as i64;
            } else {
                x += *indent as i64;
            }
            match style {
                'b' => { self.s.color(HUE[self.item]); self.put(y, x, text, BOLD); self.s.color(0); }
                'd' => self.put(y, x, text, DIM),
                'r' => self.s.fill(y, x, "─", self.pw, DIM),
                _ => self.put(y, x, text, 0),
            }
        }
        self.pane = lines;
    }

    // ---------- day view ----------
    // The day view lists the things whose names start with that day; the library lists every thing.
    fn lib(&self) -> bool { self.view == View::Library }

    fn shown(&self) -> Vec<usize> {
        (0..self.things.len()).filter(|&i| self.lib() || self.things[i].day == Some(self.selday)).collect()
    }

    fn sel(&mut self) -> &mut usize { if self.view == View::Library { &mut self.libsel } else { &mut self.lsel[self.item] } }

    fn list_count(&self) -> usize {
        if self.lib() || self.item == THINGS { return self.shown().len(); }
        if self.item == PEOPLE { self.people.len() } else { 0 }
    }

    fn row_text(&mut self, i: usize) -> (String, String) {
        if self.item == PEOPLE && !self.lib() { return (self.people[i].name.clone(), self.people[i].sub.clone()); }
        let i = self.shown()[i];
        self.thing_meta(i);
        let t = &self.things[i];
        let sub = match t.kind {
            ThingKind::Book => if t.author.is_empty() { "book".into() } else { t.author.clone() },
            ThingKind::Picture => t.size.map_or("picture".into(), |(w, h)| format!("picture, {} × {}", w, h)),
            ThingKind::Note => "note".into(),
            ThingKind::Port => "game".into(),
        };
        (t.title.clone(), sub)
    }

    fn draw_day(&mut self) {
        self.compute_layout();
        self.draw_frame();
        if self.lib() {
            let it = self.item;
            self.item = THINGS; // the library is all things, in Things' colour
            self.block_text(4, 4, "DATA", true);
            self.draw_list();
            self.item = it;
            return self.draw_msg("[A] Open  [B] Calendar  [Start] Today  [Menu] Settings", "");
        }
        self.put(4, 4, TITLE_1, 0);
        self.put(5, 4, TITLE_2, 0);
        // The row slides: the selected item is always in the middle; nothing wraps around.
        for (i, name) in ITEMS.iter().enumerate() {
            let text = format!(" {} ", name);
            let len = text.len() as i64;
            let x = self.w / 2 + (i as i64 - self.item as i64) * GAP - len / 2;
            if x < 1 || x + len > self.w - 1 { continue; }
            self.s.color(HUE[i]);
            self.put(self.y1, x, &text, if i == self.item { REV | BOLD } else { 0 });
            self.s.color(0);
        }
        self.draw_list();
        self.draw_msg("[A] Open  [B] Month  [L/R] Day  [Start] Today  [Menu] Settings", "");
    }

    fn draw_list(&mut self) {
        for y in self.ltop..=self.lbot { self.put(y, self.px - 2, "│", DIM); }
        let n = self.list_count();
        let lw = (self.lw - 2).max(0) as usize;
        let lib = self.lib();
        if n > 0 {
            let sel = (*self.sel()).min(n - 1);
            *self.sel() = sel;
            // The selected row is always the top slot, so the list rises as you press Down.
            for k in 0..(self.slots as usize).min(n - sel) {
                let (name, sub) = self.row_text(sel + k);
                let y = self.ltop + k as i64 * self.ih;
                let name = clip(&name, lw);
                self.s.color(HUE[self.item]);
                if k == 0 { self.put(y, self.lx, &format!(" {} ", name), REV | BOLD); } else { self.put(y, self.lx, &format!(" {}", name), 0); }
                self.s.color(0);
                if self.ih == 2 { let s = clip(&sub, lw); self.put(y + 1, self.lx + 1, &s, DIM); }
            }
            if sel > 0 { self.put(self.ltop - 1, self.lx, &format!("▲ {}", sel), DIM); }
            let below = n as i64 - sel as i64 - self.slots;
            if below > 0 { self.put(self.lbot + 1, self.lx, &format!("▼ {}", below), DIM); }
            if self.item == PEOPLE && !lib { self.build_person_pane(sel, self.pw as usize); } else { let i = self.shown()[sel]; self.build_thing_pane(i, self.pw as usize); }
        } else if self.item == PEOPLE || self.item == THINGS || lib {
            let t = if self.item == PEOPLE && !lib { "(no contacts)" } else if lib { "(nothing yet)" } else { "(nothing this day)" };
            self.put(self.ltop, self.lx, t, DIM);
            self.build_empty_pane(self.pw as usize);
        } else {
            self.build_info_pane(self.pw as usize);
        }
        self.draw_pane_lines();
    }

    fn day_key(&mut self, k: Key) {
        let n = self.list_count();
        let lib = self.lib();
        match k {
            Key::Left if !lib => self.item = self.item.saturating_sub(1),
            Key::Right if !lib => self.item = (self.item + 1).min(2),
            Key::Down => if *self.sel() + 1 < n { *self.sel() += 1 },
            Key::Up => *self.sel() = self.sel().saturating_sub(1),
            Key::Enter if n > 0 && (lib || self.item == THINGS) => {
                let i = self.shown()[*self.sel()];
                self.home_view = self.view;
                match self.things[i].kind {
                    ThingKind::Picture => self.picture_open(i),
                    ThingKind::Port => self.port_play(i),
                    kind => self.reader_open(i, kind == ThingKind::Book),
                }
            }
            Key::Enter if n > 0 => { let i = *self.sel(); self.msg = format!("{}: full view not built yet", self.people[i].name); }
            Key::Enter if self.item == 1 => self.msg = format!("{}: not built yet", ITEMS[self.item]),
            Key::Back => self.view = View::Month,
            k if !lib => self.day_step(k),
            _ => {}
        }
    }

    /// Games: a port's .sh runs through sant_play, which pauses Sant OS until the game ends.
    fn port_play(&mut self, i: usize) {
        use std::process::{Command, Stdio};
        let path = self.things[i].path.clone();
        sound::pause(true); // the game gets the sound device
        let st = Command::new("sant_play").arg(&path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        self.msg = match st {
            Ok(s) if s.success() => format!("Starting {}…", files::base_name(&path)),
            Ok(s) if s.code() == Some(127) => "Games are not installed on this system.".into(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Games are not installed on this system.".into(),
            _ => "The game could not start.".into(),
        };
        sound::pause(false);
    }

    /// L1/R1 move a day on the home and month screens (L2/R2 are kept for the public/private switch).
    fn day_step(&mut self, k: Key) {
        match k { Key::PgUp => self.selday -= 1, Key::PgDn => self.selday += 1, _ => {} }
    }

    // ---------- month view ----------
    fn hline(&mut self, row: i64, gl: i64, cw: i64, l: &str, m: &str, r: &str) {
        let mut x = gl;
        self.put(row, x, l, 0);
        x += 1;
        for k in 0..7 {
            self.s.fill(row, x, "─", cw, 0);
            x += cw;
            self.put(row, x, if k < 6 { m } else { r }, 0);
            x += 1;
        }
    }

    /// Text in block letters two rows tall at (y, x).
    fn block_text(&mut self, y: i64, x: i64, text: &str, draw: bool) {
        let mut w = 0;
        for c in text.chars() {
            let Some(g) = BLOCKS.iter().find(|g| g.starts_with(c)) else { continue };
            let rows: Vec<&[u8]> = g[1..].split('|').map(str::as_bytes).collect();
            let gw = rows[0].len() as i64;
            for k in 0..gw as usize {
                for half in 0..2 {
                    if !draw { break; }
                    let (top, bot) = (rows[half * 2][k] == b'#', rows[half * 2 + 1][k] == b'#');
                    let ch = match (top, bot) { (true, true) => "█", (true, false) => "▀", (false, true) => "▄", _ => " " };
                    self.put(y + half as i64, x + w + k as i64, ch, 0);
                }
            }
            w += gw + 1;
        }
    }

    fn draw_month(&mut self) {
        self.draw_frame();
        self.update_today();
        let (y, m, d) = civil_from_days(self.selday);
        let off = weekday_mon0(days_from_civil(y, m, 1));
        let mlen = month_len(y, m);
        let weeks = (off + mlen + 6) / 7;
        let cw = ((self.w - 16) / 7).clamp(3, 16);
        // "CALENDAR" in block letters where the day view has "Nouns", then the month name and year,
        // the weekday names and the grid. On a short screen (large text) the block title is left out.
        let title = self.h >= 24;
        let mrow = if title { 7 } else { 3 };
        let top = mrow + 2;
        let ch = ((self.h - top - 3) / 6 - 1).max(1); // sized for 6 weeks so it never jumps
        let gl = ((self.w - (7 * cw + 8)) / 2).max(1);
        if title { self.block_text(4, 4, "CALENDAR", true); }
        self.put(mrow, gl, &format!("{} {}", MONTHS[(m - 1) as usize], y), BOLD);
        for (i, name) in DAYNAMES.iter().enumerate() {
            self.put(mrow + 1, gl + i as i64 * (cw + 1) + 2, if cw < 10 { &name[..3] } else { name }, 0);
        }
        for j in 0..weeks {
            let ry = top + j * (ch + 1);
            if j == 0 { self.hline(ry, gl, cw, "┌", "┬", "┐"); } else { self.hline(ry, gl, cw, "├", "┼", "┤"); }
            for r in 0..ch {
                let (mut x, yy) = (gl, ry + 1 + r);
                self.put(yy, x, "│", 0);
                x += 1;
                for c in 0..7 {
                    let dnum = j * 7 + c - off + 1;
                    if r == 0 && dnum >= 1 && dnum <= mlen {
                        let today = self.selday - (d - 1) + (dnum - 1) == self.today;
                        self.put(yy, x + 1, &dnum.to_string(), if today { UNDER } else { 0 });
                        let day = self.selday - (d - 1) + (dnum - 1);
                        let nd = self.things.iter().filter(|t| t.day == Some(day)).count();
                        if nd > 0 { // how many things that day: "•3"
                            let c = format!("•{}", nd);
                            let cx = x + 2 + dnum.to_string().len() as i64;
                            if cx + dwidth(&c) as i64 <= x + cw { self.s.color(HUE[THINGS]); self.put(yy, cx, &c, 0); self.s.color(0); }
                        }
                    }
                    x += cw;
                    self.put(yy, x, "│", 0);
                    x += 1;
                }
            }
        }
        self.hline(top + weeks * (ch + 1), gl, cw, "└", "┴", "┘");
        // heavy border around the selected day
        let sel = off + d - 1;
        let (x0, y0) = (gl + (sel % 7) * (cw + 1), top + (sel / 7) * (ch + 1));
        let (x1, y1) = (x0 + cw + 1, y0 + ch + 1);
        self.put(y0, x0, "┏", 0); self.s.fill(y0, x0 + 1, "━", cw, 0); self.put(y0, x1, "┓", 0);
        for yy in y0 + 1..y1 { self.put(yy, x0, "┃", 0); self.put(yy, x1, "┃", 0); }
        self.put(y1, x0, "┗", 0); self.s.fill(y1, x0 + 1, "━", cw, 0); self.put(y1, x1, "┛", 0);
        self.put(y0 + 1, x0 + 2, &d.to_string(), BOLD); // keep the selected number bold
        self.draw_msg("[A] Open day  [←→] Day  [↑↓] Week  [B] Data", "");
    }

    fn month_key(&mut self, k: Key) {
        match k {
            Key::Left => self.selday -= 1,
            Key::Right => self.selday += 1,
            Key::Up => self.selday -= 7,
            Key::Down => self.selday += 7,
            Key::Enter => self.view = View::Day,
            Key::Back => self.view = View::Library,
            k => self.day_step(k),
        }
    }

    // ---------- settings (the Menu button) ----------
    // Text size is foot's font size, so it only works on the kiosk display: the choice is saved in
    // $SANT_ROOT/.sant_os/settings, and Sant OS restarts in a new foot window with that size.
    /// Settings live on the system card (SANT_HOME), whichever card holds the files.
    fn settings_dir(&self) -> Option<PathBuf> {
        std::env::var("SANT_HOME").ok().filter(|h| !h.is_empty()).map(PathBuf::from).or_else(|| self.root_dir.clone())
    }
    fn settings_path(&self) -> Option<PathBuf> { self.settings_dir().map(|r| r.join(".sant_os").join("settings")) }

    fn settings_load(&mut self) {
        self.size_cur = 0;
        if let Some(text) = self.settings_path().and_then(|p| std::fs::read_to_string(p).ok()) {
            for line in text.lines() {
                let line = line.trim_end();
                if let Some(v) = line.strip_prefix("text_size=") {
                    if let Some(i) = SIZES.iter().position(|s| v == *s) { self.size_cur = i; }
                }
                if let Some(v) = line.strip_prefix("sound=") { self.snd_on = v != "off"; }
                if let Some(v) = line.strip_prefix("volume=") { self.volume = v.parse::<i32>().unwrap_or(6).clamp(0, 10); }
                if let Some(v) = line.strip_prefix("music=") { self.mus = sound::pieces().iter().position(|p| p.key == v); }
            }
        }
    }

    fn settings_save(&self, size: usize) -> bool {
        let dir = self.settings_dir().unwrap_or_else(|| ".".into()).join(".sant_os");
        let _ = std::fs::create_dir_all(&dir);
        let text = format!("text_size={}\nsound={}\nmusic={}\nvolume={}\n", SIZES[size], if self.snd_on { "on" } else { "off" },
            self.mus.map_or("off", |i| sound::pieces()[i].key), self.volume);
        self.settings_path().map_or(false, |p| std::fs::write(p, text).is_ok())
    }

    fn settings_open(&mut self) {
        self.settings_load();
        self.size_sel = self.size_cur;
        self.row = 0;
        self.view = View::Settings;
    }

    fn settings_row(&mut self, y: i64, row: usize, label: &str, value: &str, note: &str) {
        let on = row == self.row;
        self.put(y, 4, label, if on { BOLD } else { 0 });
        self.put(y, 18, &if on { format!(" ◄ {} ► ", value) } else { format!("   {}   ", value) }, if on { REV | BOLD } else { 0 });
        if !note.is_empty() { self.put(y + 1, 21, note, DIM); }
    }

    fn draw_settings(&mut self) {
        self.draw_frame();
        self.put(3, 3, "Settings", BOLD);
        self.settings_row(5, 0, "Text size", SIZES[self.size_sel], SIZE_NOTE[self.size_sel]);
        self.settings_row(8, 1, "Button sounds", if self.snd_on { "on" } else { "off" }, "");
        let m = self.mus.map_or("off", |i| sound::pieces()[i].title);
        self.settings_row(10, 2, "Music", m, "");
        let bar: String = (0..10).map(|i| if i < self.volume { '■' } else { '□' }).collect();
        self.settings_row(12, 3, "Volume", &format!("{} {}", bar, self.volume), "");
        let on = self.row == 4;
        self.put(14, 4, "Network", if on { BOLD } else { 0 });
        self.put(14, 18, if on { " Wi-Fi, VPN, Bluetooth, news ► " } else { "   Wi-Fi, VPN, Bluetooth, news   " }, if on { REV | BOLD } else { 0 });
        self.draw_msg(match self.row { 0 => "[↑↓] Choose  [←→] Change  [A] Apply  [B] Back", 4 => "[↑↓] Choose  [A] Open  [B] Back",
            _ => "[↑↓] Choose  [←→] Change  [B] Back" }, "");
    }

    fn settings_key(&mut self, k: Key) {
        let d: i32 = match k { Key::Left => -1, Key::Right => 1, _ => 0 };
        match k {
            Key::Up => self.row = self.row.saturating_sub(1),
            Key::Down => self.row = (self.row + 1).min(4),
            Key::Back | Key::Menu => self.view = View::Day,
            Key::Enter | Key::Right if self.row == 4 => self.network_open(),
            _ if self.row == 4 => {}
            Key::Left | Key::Right if self.row == 0 => self.size_sel = (self.size_sel as i32 + d).clamp(0, 2) as usize,
            Key::Left | Key::Right | Key::Enter if self.row > 0 => {
                match self.row {
                    1 => self.snd_on = !self.snd_on,
                    2 => { // the pieces, then off
                        let n = sound::pieces().len() as i32 + 1;
                        let cur = self.mus.map_or(-1, |i| i as i32);
                        let next = ((cur + 1 + if d != 0 { d } else { 1 }) % n + n) % n - 1;
                        self.mus = if next < 0 { None } else { Some(next as usize) };
                    }
                    _ => self.volume = (self.volume + d).clamp(0, 10),
                }
                sound::apply(self.snd_on, self.mus, self.volume);
                if !self.settings_save(self.size_cur) { self.msg = "Could not save the setting.".into(); }
            }
            Key::Enter => {
                if std::env::var("SANT_SESSION").map_or(true, |s| s != "kiosk") {
                    self.msg = "Text size only changes on the kiosk display.".into();
                    return;
                }
                if self.size_sel == self.size_cur { self.view = View::Day; return; }
                let saved = self.settings_save(self.size_sel);
                let rt = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/tmp".into());
                let _ = std::fs::write(PathBuf::from(rt).join("sant_os-restart"), "");
                if !saved { self.msg = "Could not save the setting.".into(); return; }
                self.quit = true; // leave; the session starts Sant OS again
            }
            _ => {}
        }
    }

    // ---------- the reader ----------
    fn rows(&self) -> usize { (self.h - 7).max(1) as usize }
    fn text_width(&self) -> usize { (self.w - 8).clamp(10, 72) as usize }

    fn reader_open(&mut self, i: usize, book: bool) {
        self.reader_close();
        let path = self.things[i].path.clone();
        let Some(doc) = (if book { doc::load_epub(&path) } else { doc::load_note(&path) }) else {
            self.msg = if book { "This does not look like an EPUB book." } else { "Could not read the file." }.into();
            return;
        };
        let mut p = self.places.get(&path).unwrap_or(Place { chapter: 0, para: 0, wpm: 250 });
        if p.chapter >= doc.chapters.len() { p.chapter = 0; p.para = 0; }
        self.r = Some(Reader { path, doc, p, lines: Vec::new(), wrapped: None, top: 0, words: Vec::new(), words_ch: None,
            wi: 0, playing: false, due: Instant::now(), fview: 0, page0: 0, csel: 0 });
        self.seek_blk(p.para);
        self.view = View::Reader;
    }

    fn reader_close(&mut self) {
        if self.r.is_none() { return; }
        self.save();
        self.r = None;
    }

    /// Wrap the current part: each paragraph, then one blank line (none after the last).
    fn wrap_part(&mut self) {
        let tw = self.text_width();
        let Some(r) = self.r.as_mut() else { return };
        if r.wrapped == Some((tw, r.p.chapter)) { return; }
        r.lines.clear();
        let paras = &r.doc.chapters[r.p.chapter].paras;
        for (b, para) in paras.iter().enumerate() {
            for l in wrap(&para.text, tw) { r.lines.push((l, b, para.heading)); }
            if b + 1 < paras.len() { r.lines.push((String::new(), b, false)); }
        }
        r.wrapped = Some((tw, r.p.chapter));
    }

    fn max_top(&self) -> usize { self.r.as_ref().map_or(0, |r| r.lines.len().saturating_sub(self.rows())) }

    fn seek_blk(&mut self, blk: usize) {
        self.wrap_part();
        let mt = self.max_top();
        if let Some(r) = self.r.as_mut() {
            r.top = r.lines.iter().position(|l| l.1 >= blk).unwrap_or(0).min(mt);
        }
    }

    fn top_blk(&self) -> usize { self.r.as_ref().and_then(|r| r.lines.get(r.top).or(r.lines.last()).map(|l| l.1)).unwrap_or(0) }

    fn save(&mut self) {
        let blk = self.top_blk();
        let Some(r) = self.r.as_mut() else { return };
        if r.lines.is_empty() { return; }
        r.p.para = blk;
        let (path, p) = (r.path.clone(), r.p);
        self.places.set(&path, p);
    }

    fn part_title(&self, i: usize) -> String {
        let r = self.r.as_ref().unwrap();
        r.doc.chapters[i].title.clone().unwrap_or_else(|| format!("Part {}", i + 1))
    }

    fn go_part(&mut self, ch: usize, blk: usize, at_end: bool) {
        self.save();
        if let Some(r) = self.r.as_mut() { r.p.chapter = ch; r.wrapped = None; }
        self.seek_blk(blk);
        if at_end { let mt = self.max_top(); if let Some(r) = self.r.as_mut() { r.top = mt; } }
        self.save();
    }

    fn draw_top(&mut self, right: &str) {
        let rw = dwidth(right) as i64;
        let t = clip(&self.r.as_ref().unwrap().doc.title, (self.w - 8 - rw - 2).max(2) as usize);
        self.put(3, 3, &t, BOLD);
        if !right.is_empty() { self.put(3, self.w - 3 - rw, right, DIM); }
    }

    fn reader_draw(&mut self) {
        if self.r.is_none() { self.view = self.home_view; return; }
        self.draw_frame();
        match self.view {
            View::Focus => return self.draw_focus(),
            View::Contents => return self.draw_contents(),
            _ => {}
        }
        if self.r.as_ref().unwrap().wrapped.map(|w| w.0) != Some(self.text_width()) { let b = self.top_blk(); self.seek_blk(b); } // the screen changed size
        let r = self.r.as_ref().unwrap();
        let nch = r.doc.chapters.len();
        let right = if nch > 1 { clip(&self.part_title(r.p.chapter), (self.w / 3).max(2) as usize) } else { String::new() };
        self.draw_top(&right);
        let x = (self.w - self.text_width() as i64) / 2;
        let rows = self.rows();
        let r = self.r.take().unwrap();
        for (k, (text, _, bold)) in r.lines.iter().skip(r.top).take(rows).enumerate() {
            self.put(5 + k as i64, x, text, if *bold { BOLD } else { 0 });
        }
        let frac = if r.lines.is_empty() { 1.0 } else { (r.top + rows) as f64 / r.lines.len() as f64 };
        let done = ((r.p.chapter as f64 + frac) / nch as f64).min(1.0);
        self.r = Some(r);
        self.draw_msg("[A]/[X] Focus  [Y] Contents  [L/R] Page  [B] Back", &format!("{}%", (done * 100.0 + 0.5) as i64));
    }

    fn reader_key(&mut self, k: Key) {
        match self.view {
            View::Focus => return self.focus_key(k),
            View::Contents => return self.contents_key(k),
            _ => {}
        }
        let (rows, mt) = (self.rows(), self.max_top());
        let r = self.r.as_mut().unwrap();
        let (ch, nch) = (r.p.chapter, r.doc.chapters.len());
        match k {
            Key::Down if r.top < mt => r.top += 1,
            Key::Down if ch + 1 < nch => self.go_part(ch + 1, 0, false),
            Key::Up if r.top > 0 => r.top -= 1,
            Key::Up if ch > 0 => self.go_part(ch - 1, 0, true),
            Key::Right | Key::PgDn if r.top < mt => r.top = (r.top + rows - 1).min(mt),
            Key::Right | Key::PgDn if ch + 1 < nch => self.go_part(ch + 1, 0, false),
            Key::Left | Key::PgUp if r.top > 0 => r.top = r.top.saturating_sub(rows - 1),
            Key::Left | Key::PgUp if ch > 0 => self.go_part(ch - 1, 0, true),
            Key::Enter | Key::X => self.focus_start(),
            Key::Y => self.contents_open(),
            Key::Back => { self.reader_close(); self.view = self.home_view; }
            _ => {}
        }
    }

    // ---------- contents ----------
    fn toc_count(&self) -> usize {
        let r = self.r.as_ref().unwrap();
        if r.doc.toc.is_empty() { r.doc.chapters.len() } else { r.doc.toc.len() }
    }

    fn contents_open(&mut self) {
        let blk = self.top_blk();
        let r = self.r.as_mut().unwrap();
        r.csel = if r.doc.toc.is_empty() { r.p.chapter } else {
            let ch = r.p.chapter;
            r.doc.toc.iter().rposition(|e| e.chapter < ch || (e.chapter == ch && e.blk <= blk)).unwrap_or(0)
        };
        self.view = View::Contents;
    }

    fn draw_contents(&mut self) {
        self.draw_top("contents");
        let n = self.toc_count() as i64;
        let rows = self.rows() as i64 + 1;
        let csel = self.r.as_ref().unwrap().csel as i64;
        let first = (csel - rows / 2).min(n - rows).max(0);
        for k in 0..rows.min(n - first) {
            let i = (first + k) as usize;
            let (depth, title) = {
                let r = self.r.as_ref().unwrap();
                if r.doc.toc.is_empty() { (0, self.part_title(i)) } else { (r.doc.toc[i].depth.min(4) as i64, r.doc.toc[i].label.clone()) }
            };
            let c = clip(&title, (self.w - 10 - depth * 2).max(2) as usize);
            self.put(5 + k, 4 + depth * 2, &format!(" {} ", c), if i as i64 == csel { REV | BOLD } else { 0 });
        }
        self.draw_msg("[A] Go  [B] Back", "");
    }

    fn contents_key(&mut self, k: Key) {
        let (n, rows) = (self.toc_count(), self.rows());
        let r = self.r.as_mut().unwrap();
        match k {
            Key::Up => r.csel = r.csel.saturating_sub(1),
            Key::Down => if r.csel + 1 < n { r.csel += 1 },
            Key::PgUp => r.csel = r.csel.saturating_sub(rows),
            Key::PgDn => r.csel = (r.csel + rows).min(n - 1),
            Key::Enter => {
                let (ch, blk) = if r.doc.toc.is_empty() { (r.csel, 0) } else { (r.doc.toc[r.csel].chapter, r.doc.toc[r.csel].blk) };
                self.go_part(ch, blk, false);
                self.view = View::Reader;
            }
            Key::Back | Key::Y => self.view = View::Reader,
            _ => {}
        }
    }

    // ---------- focus mode: one word at a time (after fltrdr) ----------
    fn load_words(&mut self) {
        let r = self.r.as_mut().unwrap();
        r.words.clear();
        for (b, p) in r.doc.chapters[r.p.chapter].paras.iter().enumerate() {
            r.words.extend(p.text.split(' ').filter(|w| !w.is_empty()).map(|w| Word { w: w.to_string(), blk: b }));
        }
        r.words_ch = Some(r.p.chapter);
    }

    fn focus_start(&mut self) {
        if self.r.as_ref().unwrap().words_ch != Some(self.r.as_ref().unwrap().p.chapter) { self.load_words(); }
        let blk = self.top_blk();
        let r = self.r.as_mut().unwrap();
        r.wi = r.words.iter().position(|w| w.blk >= blk).unwrap_or(0);
        r.playing = true;
        r.due = Instant::now() + Duration::from_millis(600); // a moment to find the word first
        self.view = View::Focus;
    }

    fn focus_leave(&mut self) {
        let r = self.r.as_mut().unwrap();
        r.playing = false;
        let blk = r.words.get(r.wi).map(|w| w.blk);
        if let Some(b) = blk { self.seek_blk(b); }
        self.save();
        self.view = View::Reader;
    }

    fn word_ms(&self, w: &str, last_in_par: bool) -> u64 {
        let wpm = self.r.as_ref().map_or(250, |r| if r.p.wpm > 0 { r.p.wpm } else { 250 }) as u64;
        let mut ms = 60000 / wpm;
        let core = w.trim_end_matches(['"', '\'', ')', ']', '}', '”', '’']);
        let last = core.chars().last().unwrap_or(' ');
        if last_in_par { ms = ms * 5 / 2; }
        else if matches!(last, '.' | '!' | '?') { ms *= 2; }
        else if matches!(last, ',' | ';' | ':') || ('\u{2500}'..='\u{253f}').contains(&last) || matches!(last, '—' | '–') { ms = ms * 3 / 2; }
        if nchars(w) > 8 { ms = ms * 5 / 4; }
        ms
    }

    fn focus_step(&mut self) {
        let r = self.r.as_mut().unwrap();
        if r.wi + 1 < r.words.len() { r.wi += 1; return; }
        if r.p.chapter + 1 < r.doc.chapters.len() {
            r.p.chapter += 1;
            self.load_words();
            let r = self.r.as_mut().unwrap();
            r.wi = 0;
            if r.words.is_empty() { r.playing = false; }
            return;
        }
        r.playing = false;
        self.msg = "The end.".into();
    }

    fn reader_due(&self) -> Option<Duration> {
        let r = self.r.as_ref()?;
        if self.view != View::Focus || !r.playing { return None; }
        Some(r.due.saturating_duration_since(Instant::now()))
    }

    fn reader_tick(&mut self) {
        let Some(r) = self.r.as_ref() else { return };
        if self.view != View::Focus || !r.playing || r.words.is_empty() || Instant::now() < r.due { return; }
        self.focus_step();
        let r = self.r.as_ref().unwrap();
        if let Some(w) = r.words.get(r.wi) {
            let last = r.words.get(r.wi + 1).map_or(true, |n| n.blk != w.blk);
            let ms = self.word_ms(&w.w.clone(), last);
            self.r.as_mut().unwrap().due = Instant::now() + Duration::from_millis(ms);
        }
    }

    fn ends_sentence(w: &str) -> bool {
        w.trim_end_matches(['"', '\'', ')', ']', '}']).trim_end_matches(['”', '’']).ends_with(['.', '!', '?'])
    }

    fn sentence_start(&self, mut i: usize) -> usize {
        let wd = &self.r.as_ref().unwrap().words;
        while i > 0 && wd[i - 1].blk == wd[i].blk && !Self::ends_sentence(&wd[i - 1].w) { i -= 1; }
        i
    }

    /// Lay out words from..=to in rows y0..=y1, a blank line between paragraphs, the current word
    /// reversed. Returns the last word that fit (from - 1 when none did).
    fn lay_words(&mut self, from: usize, to: usize, y0: i64, y1: i64, x0: i64, tw: i64, others: u8) -> i64 {
        let r = self.r.take().unwrap();
        let (mut y, mut x, mut last) = (y0, 0i64, from as i64 - 1);
        for i in from..=to.min(r.words.len().saturating_sub(1)) {
            if i > from && r.words[i].blk != r.words[i - 1].blk { y += 2; x = 0; }
            let w = dwidth(&r.words[i].w) as i64;
            if x > 0 && x + 1 + w > tw { y += 1; x = 0; }
            if y > y1 { break; }
            if x > 0 { x += 1; }
            self.put(y, x0 + x, &r.words[i].w, if i == r.wi { REV | BOLD } else { others });
            x += w;
            last = i as i64;
        }
        self.r = Some(r);
        last
    }

    fn draw_focus(&mut self) {
        let (ch, nch) = { let r = self.r.as_ref().unwrap(); (r.p.chapter, r.doc.chapters.len()) };
        let right = format!("part {} of {}", ch + 1, nch);
        self.draw_top(&right);
        let ct = clip(&self.part_title(ch), (self.w - 6).max(2) as usize);
        self.put(4, 3, &ct, DIM);
        let tw = self.text_width() as i64;
        let x0 = (self.w - tw) / 2;
        let (nw, wi, fview) = { let r = self.r.as_ref().unwrap(); (r.words.len(), r.wi, r.fview) };
        if fview == 2 && nw > 0 {
            let r = self.r.as_mut().unwrap();
            if r.wi < r.page0 || r.page0 >= nw { r.page0 = r.wi; }
            let p0 = r.page0;
            if self.lay_words(p0, nw - 1, 6, self.h - 4, x0, tw, 0) < wi as i64 { // the word ran off the page: turn it
                let p0 = self.sentence_start(wi);
                self.r.as_mut().unwrap().page0 = p0;
                self.s.clear();
                self.draw_frame();
                self.draw_top(&right);
                self.put(4, 3, &ct, DIM);
                self.lay_words(p0, nw - 1, 6, self.h - 4, x0, tw, 0);
            }
        } else {
            let mut cy = if fview == 1 { 5 + (self.h - 8) / 4 } else { self.h / 2 };
            if cy - 2 < 5 { cy = 7; }
            let px = self.w / 2 - 2;
            self.s.fill(cy - 2, x0, "─", tw, DIM); self.put(cy - 2, px, "┬", DIM);
            self.s.fill(cy + 2, x0, "─", tw, DIM); self.put(cy + 2, px, "┴", DIM);
            if nw > 0 {
                let w = self.r.as_ref().unwrap().words[wi].w.clone();
                let cs: Vec<char> = w.chars().collect();
                let letter = |c: &char| c.is_ascii_alphanumeric() || *c as u32 >= 0xc0;
                let a = cs.iter().take_while(|c| !letter(c)).count();
                let z = cs.len() - cs[a..].iter().rev().take_while(|c| !letter(c)).count();
                let len = z - a;
                let pv = if len == 0 { cs.len() / 2 } else { a + match len { 1 => 0, 2..=5 => 1, 6..=9 => 2, 10..=13 => 3, _ => 4 } };
                for (i, c) in cs.iter().enumerate() {
                    self.put(cy, px - pv as i64 + i as i64, &c.to_string(), if i == pv { BOLD | UNDER } else { 0 });
                }
                if fview == 1 { // the whole sentence the word is in
                    let a = self.sentence_start(wi);
                    let r = self.r.as_ref().unwrap();
                    let mut z = wi;
                    while z + 1 < nw && r.words[z + 1].blk == r.words[wi].blk && !Self::ends_sentence(&r.words[z].w) { z += 1; }
                    self.lay_words(a, z, cy + 4, self.h - 4, x0, tw, DIM);
                }
            }
        }
        let r = self.r.as_ref().unwrap();
        let right = format!("{}{} wpm  {}%", if r.playing { "" } else { "paused  " }, r.p.wpm, if nw > 0 { wi * 100 / nw } else { 0 });
        self.draw_msg("[A] Play  [↑↓] Speed  [←→] Paragraph  [Y] View  [B] Back", &right);
    }

    fn focus_key(&mut self, k: Key) {
        let soon = Instant::now() + Duration::from_millis(600);
        let r = self.r.as_mut().unwrap();
        let nw = r.words.len();
        match k {
            Key::Enter => { r.playing = !r.playing; if r.playing { r.due = Instant::now() + Duration::from_millis(300); } }
            Key::Up => if r.p.wpm < 1000 { r.p.wpm += 25 },
            Key::Down => if r.p.wpm > 100 { r.p.wpm -= 25 },
            Key::Left | Key::PgUp if nw > 0 => { // start of this paragraph, or the one before
                let b = r.words[r.wi].blk;
                let mut i = r.wi;
                while i > 0 && r.words[i - 1].blk == b { i -= 1; }
                if i == r.wi && i > 0 { let b = r.words[i - 1].blk; while i > 0 && r.words[i - 1].blk == b { i -= 1; } }
                r.wi = i;
                r.due = soon;
            }
            Key::Right | Key::PgDn if nw > 0 => {
                let b = r.words[r.wi].blk;
                let mut i = r.wi;
                while i + 1 < nw && r.words[i].blk == b { i += 1; }
                if r.words[i].blk != b { r.wi = i; }
                r.due = soon;
            }
            Key::Y => {
                r.fview = (r.fview + 1) % 3;
                let wi = r.wi;
                let p0 = if nw > 0 { self.sentence_start(wi) } else { 0 };
                self.r.as_mut().unwrap().page0 = p0;
            }
            Key::Back | Key::X => self.focus_leave(),
            _ => {}
        }
    }

    // ---------- pictures ----------
    /// Shows a picture: as sixel on terminals that draw them (the kiosk), else on the framebuffer.
    fn image_show(&mut self, i: usize) -> Result<(), &'static str> {
        let path = self.things[i].path.clone();
        let sixel = image::use_sixel();
        if !sixel && self.fb.is_none() { self.fb = image::Fb::open(); }
        if !sixel && self.fb.is_none() { return Err("Pictures show on the handheld's own screen (no framebuffer here)."); }
        let img = image::decode(&path).ok_or("This picture could not be read.")?;
        if sixel {
            let (cw, chh) = Term::cell_px();
            let (rows, cols) = Term::size();
            let fitted = image::fit(&img, cols * cw, (rows - 1) * chh);
            drop(img);
            let (wc, hc) = (fitted.w.div_ceil(cw), fitted.h.div_ceil(chh));
            self.t.s("\x1b[0m\x1b[2J").at(((rows - 1).saturating_sub(hc) / 2) as i64, (cols.saturating_sub(wc) / 2) as i64);
            image::sixel(&fitted, &mut self.t.out);
            self.t.at(rows as i64 - 1, 3).dim(&format!("{}   [←→] Next   [B] Back", files::base_name(&path)));
            self.t.flush();
        } else {
            let fb = self.fb.as_mut().unwrap();
            let fitted = image::fit(&img, fb.w, fb.h);
            if self.view != View::Picture { image::Fb::graphics(true); }
            self.fb.as_mut().unwrap().show(&fitted);
        }
        Ok(())
    }

    fn image_hide(&mut self) {
        if image::use_sixel() { self.t.s("\x1b[0m\x1b[2J"); } else { image::Fb::graphics(false); }
        self.s.invalidate(); // the text must be drawn again
    }

    fn picture_open(&mut self, i: usize) {
        match self.image_show(i) {
            Ok(()) => { self.pic = i; self.view = View::Picture; }
            Err(e) => { if self.view == View::Picture { self.image_hide(); } self.view = self.home_view; self.msg = e.into(); }
        }
    }

    fn picture_key(&mut self, k: Key) {
        let step: i64 = match k { Key::Right | Key::Down | Key::PgDn => 1, Key::Left | Key::Up | Key::PgUp => -1, _ => 0 };
        if step != 0 {
            // the next picture in the list on screen
            let saved = self.view;
            self.view = self.home_view;
            let v = self.shown();
            self.view = saved;
            let at = v.iter().position(|&i| i == self.pic).unwrap_or(v.len()) as i64;
            let mut i = at + step;
            while i >= 0 && (i as usize) < v.len() {
                if self.things[v[i as usize]].kind == ThingKind::Picture {
                    if self.image_show(v[i as usize]).is_ok() {
                        self.pic = v[i as usize];
                        if self.home_view == View::Library { self.libsel = i as usize; } else { self.lsel[self.item] = i as usize; }
                    }
                    break;
                }
                i += step;
            }
            return;
        }
        if matches!(k, Key::Back | Key::Enter) { self.image_hide(); self.view = self.home_view; }
    }

    // ---------- the main loop ----------
    fn draw(&mut self) {
        if self.view == View::Picture { return; } // the picture owns the screen
        self.s.resize(&mut self.t);
        self.w = self.s.w;
        self.h = self.s.h;
        self.s.clear();
        match self.view {
            View::Day | View::Library => self.draw_day(),
            View::Month => self.draw_month(),
            View::Settings => self.draw_settings(),
            View::Network | View::Wifi | View::Keys | View::Bt => self.network_draw(),
            _ => self.reader_draw(),
        }
        self.s.flush(&mut self.t);
    }

    fn handle_key(&mut self, k: Key) {
        if k == Key::Quit && self.view != View::Picture { self.quit = true; return; }
        sound::key(k);
        self.msg.clear();
        match k {
            Key::Select => self.help = !self.help,
            Key::Menu if self.view != View::Settings && self.view != View::Picture => { self.reader_close(); self.settings_open(); }
            Key::Home if self.view == View::Keys => self.keys_key(k), // Start is "done" on the keyboard
            Key::Home => { // home: today's day view, from anywhere
                if self.view == View::Picture { self.image_hide(); }
                self.reader_close();
                self.view = View::Day;
                self.update_today();
                self.selday = self.today;
            }
            _ => match self.view {
                View::Day | View::Library => self.day_key(k),
                View::Month => self.month_key(k),
                View::Picture => self.picture_key(if k == Key::Quit { Key::Back } else { k }),
                View::Settings => self.settings_key(k),
                View::Network | View::Wifi | View::Keys | View::Bt => self.network_key(k),
                _ => self.reader_key(k),
            },
        }
    }

    pub fn run(&mut self) {
        self.t.start();
        self.settings_load();
        sound::apply(self.snd_on, self.mus, self.volume);
        self.update_today();
        self.selday = self.today;
        self.draw();
        let mut touched = None;
        while !self.quit && !QUIT.load(Ordering::Relaxed) {
            let wait = self.reader_due().map_or(1000, |d| d.as_millis().min(1000) as i32); // keep the clock current
            let key = self.t.key(wait);
            if std::mem::take(&mut self.t.mounts_changed) { self.follow_card(); }
            if let Some(Some(k)) = key {
                self.handle_key(k);
            }
            RESIZED.store(false, Ordering::Relaxed);
            self.reader_tick();
            if self.network_tick() { self.reload_files(); } // new books from a news sync
            if self.reader_due().is_some() && touched.map_or(true, |t: Instant| t.elapsed() > Duration::from_secs(30)) {
                // focus mode is playing: tell sant-pad not to put the handheld to sleep
                let rt = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/tmp".into());
                let _ = std::fs::write(PathBuf::from(rt).join("sant_os-awake"), "");
                touched = Some(Instant::now());
            }
            self.draw();
        }
        if self.view == View::Picture { self.image_hide(); }
        self.reader_close();
        self.t.stop();
    }
}
