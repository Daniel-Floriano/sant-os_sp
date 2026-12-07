//! The screens. The day view, month view, frame and header are a direct port of the Bash version
//! (v0.9.1), drawn with the same escape sequences at the same places, so the screens match cell for
//! cell. The reader, contents, focus mode and picture viewer are new.

use crate::cal::*;
use crate::doc::{self, Doc};
use crate::files::{self, Files};
use crate::image;
use crate::places::{Place, Places};
use crate::term::{Key, Term, QUIT, RESIZED};
use crate::text::{clip, dwidth, nchars, take, wrap};
use crate::vcf::{Person, RS};
use core::sync::atomic::Ordering;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const TITLE_1: &str = "█▄ █ █▀█ █ █ █▀█ █▀";
const TITLE_2: &str = "█ ▀█ █▄█ █▄█ █ █ ▄█";
const TITLE_ROW: i64 = 4;
const TITLE_COL: i64 = 4;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum View { Day, Month, Reader, Contents, Focus, Picture }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style { Bold, Dim, Normal, Rule }

struct PaneLine { label: String, indent: usize, text: String, style: Style }

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThingKind { Book, Picture, Note }

struct Thing {
    path: PathBuf,
    kind: ThingKind,
    meta: Option<(String, String, usize)>, // book: title, author, parts (read when first shown)
}

/// One wrapped line of the reader.
struct Line { text: String, para: usize, heading: bool }

struct Reader {
    path: PathBuf,
    doc: Doc,
    chapter: usize,
    top: usize,
    lines: Vec<Line>,
    wrap_w: usize,
    para_line: Vec<usize>, // first line of each paragraph
    total_words: usize,
    // focus mode
    wpm: u32,
    fpara: usize,
    fword: usize,
    playing: bool,
    next_tick: Instant,
    csel: usize, // selected row in the contents
}

pub struct App {
    t: Term,
    w: i64, h: i64, y0: i64,
    ltop: i64, lbot: i64, ih: i64, slots: i64, lx: i64, lw: i64, px: i64, pw: i64,
    view: View,
    item: usize,
    lsel: [usize; 3],
    selday: i64,
    today: i64,
    th: i32, tn: i32,
    msg: String,
    help: bool,
    redraw: bool,
    full: bool,
    pub root_dir: Option<PathBuf>,
    pub root_err: String,
    pub files: Files,
    pub people: Vec<Person>,
    things: Vec<Thing>,
    places: Places,
    reader: Option<Reader>,
    picture: usize,
    fb: Option<image::Fb>,
    wfile: PathBuf,
    pane: Vec<PaneLine>,
}

fn sort_ci(v: &mut [PathBuf]) {
    v.sort_by_key(|p| files::base_name(p).to_lowercase());
}

impl App {
    pub fn new(root_dir: Option<PathBuf>, root_err: String, files: Files, people: Vec<Person>) -> App {
        let mut things = Vec::new();
        let mut add = |v: &[PathBuf], kind| {
            let mut v = v.to_vec();
            sort_ci(&mut v);
            things.extend(v.into_iter().map(|path| Thing { path, kind, meta: None }));
        };
        add(&files.epub, ThingKind::Book);
        add(&files.pictures, ThingKind::Picture);
        let mut notes = files.md.clone();
        notes.extend(files.txt.iter().cloned());
        add(&notes, ThingKind::Note);
        let home = std::env::var("HOME").unwrap_or_default();
        let wfile = std::env::var("SANT_WEATHER_FILE").map(PathBuf::from).unwrap_or_else(|_| {
            let data = std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{}/.local/share", home));
            PathBuf::from(data).join("sant-os").join("weather")
        });
        let places = Places::load(root_dir.as_deref());
        App {
            t: Term::new(), w: 80, h: 24, y0: 7, ltop: 12, lbot: 20, ih: 2, slots: 4, lx: 36, lw: 24, px: 63, pw: 30,
            view: View::Day, item: 0, lsel: [0; 3], selday: 0, today: 0, th: 0, tn: 0, msg: String::new(), help: true,
            redraw: false, full: false, root_dir, root_err, files, people, things, places, reader: None,
            picture: 0, fb: None, wfile, pane: Vec::new(),
        }
    }

    // ---------- small helpers ----------
    fn center(&mut self, row: i64, text: &str) {
        let w = dwidth(text) as i64;
        self.t.at(row, (self.w - w) / 2).s(text);
    }

    fn clear_row(&mut self, row: i64) {
        let n = self.w - 2;
        self.t.at(row, 1).spaces(n);
    }

    fn update_today(&mut self) {
        let (d, h, m) = now_local();
        self.today = d;
        self.th = h;
        self.tn = m;
    }

    // ---------- header ----------
    fn draw_header(&mut self) {
        self.update_today();
        let (y, m, d) = civil_from_days(self.selday);
        let mut line = format!("{:04}.{:02}.{:02}", y, m, d);
        let moon = moon_face(self.selday * 86400 + 43200);
        if self.selday == self.today {
            line += &format!("  {:02}:{:02}  {}", self.th, self.tn, moon);
            let weather = std::fs::read(&self.wfile).ok().map(|b| {
                let s = String::from_utf8_lossy(&b).into_owned();
                let first: String = s.split('\n').next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
                take(&first, 40).to_string()
            }).unwrap_or_default();
            if !weather.is_empty() {
                line += "  ";
                line += &weather;
            }
        } else {
            line += "  ";
            line += moon;
        }
        self.clear_row(1);
        self.center(1, &line);
    }

    /// Header for the reader screens: the book's title (and author), centred.
    fn draw_book_header(&mut self) {
        let Some(r) = &self.reader else { return };
        let mut line = r.doc.title.clone();
        if !r.doc.author.is_empty() { line = format!("{}  ·  {}", line, r.doc.author); }
        let line = clip(&line, (self.w - 6).max(4) as usize);
        self.clear_row(1);
        self.center(1, &line);
    }

    // ---------- layout of the list and the pane ----------
    fn compute_layout(&mut self) {
        let y1 = self.y0 + 3;
        self.ltop = y1 + 2;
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
        if self.pw > PW_MAX { self.pw = PW_MAX; }
    }

    fn list_count(&self) -> usize {
        match self.item { PEOPLE => self.people.len(), THINGS => self.things.len(), _ => 0 }
    }

    // ---------- the detail pane ----------
    fn pane_add(&mut self, label: &str, indent: usize, text: &str, style: Style) {
        self.pane.push(PaneLine { label: label.into(), indent, text: text.into(), style });
    }

    fn pane_text(&mut self, label: &str, indent: usize, text: &str, width: usize, style: Style) {
        for (i, l) in wrap(text, width).iter().enumerate() {
            self.pane_add(if i == 0 { label } else { "" }, indent, l, style);
        }
    }

    fn build_person_pane(&mut self, i: usize, w: usize) {
        let tw = w.saturating_sub(LABW);
        self.pane.clear();
        let name = self.people[i].name.clone();
        self.pane_text("", 0, &name, w, Style::Bold);
        self.pane_add("", 0, "", Style::Rule);
        let mut note = String::new();
        let fields: Vec<(String, String, String)> =
            self.people[i].fields.iter().map(|f| (f.kind.clone(), f.label.clone(), f.value.clone())).collect();
        for (kind, lab, val) in fields {
            if kind == "note" { note = val; continue; }
            let mut txt = val;
            if !lab.is_empty() { txt = format!("{} ({})", txt, lab); }
            let kind = match kind.as_str() { "nick" => "aka".to_string(), "rev" => "updated".to_string(), k => k.to_string() };
            self.pane_text(&kind, LABW, &txt, tw, Style::Normal);
        }
        if !note.is_empty() {
            self.pane_add("", 0, "", Style::Rule);
            let note = note.replace(RS, "\n");
            self.pane_text("", 0, &note, w, Style::Normal);
        }
        self.pane_add("", 0, "", Style::Normal);
        let src = self.people[i].src.clone();
        self.pane_text("file", LABW, &src, tw, Style::Dim);
    }

    fn file_summary(&mut self) {
        let f = &self.files;
        let rows = [
            ("vcf", format!("{} contact files", f.vcf.len())), ("ics", format!("{} calendar files", f.ics.len())),
            ("csv", format!("{} tables", f.csv.len())), ("md", format!("{} notes", f.md.len())),
            ("txt", format!("{} text files", f.txt.len())), ("mkv", format!("{} videos", f.mkv.len())),
            ("flac", format!("{} audio files", f.flac.len())), ("ffv1", format!("{} video files", f.ffv1.len())),
        ];
        for (l, t) in rows { self.pane_add(l, LABW, &t, Style::Dim); }
    }

    fn build_info_pane(&mut self, w: usize) {
        self.pane.clear();
        self.pane_text("", 0, ITEMS[self.item], w, Style::Bold);
        self.pane_add("", 0, "", Style::Rule);
        self.pane_text("", 0, "Not built yet.", w, Style::Normal);
        self.pane_add("", 0, "", Style::Normal);
        if let Some(d) = self.root_dir.clone() {
            self.pane_text("", 0, &format!("Looking in {}", d.display()), w, Style::Dim);
            self.pane_add("", 0, "", Style::Normal);
            self.file_summary();
        }
    }

    fn no_folder_text(&self, what: &str) -> String {
        if !self.root_err.is_empty() {
            self.root_err.clone()
        } else if let Some(d) = &self.root_dir {
            format!("No {} found in {}", what, d.display())
        } else {
            "No folder found. Make a folder named sample next to this program, or start with: sant_os /path/to/folder".into()
        }
    }

    fn build_empty_people_pane(&mut self, w: usize) {
        self.pane.clear();
        self.pane_text("", 0, "No contacts yet", w, Style::Bold);
        self.pane_add("", 0, "", Style::Rule);
        let t = self.no_folder_text(".vcf files");
        self.pane_text("", 0, &t, w, Style::Normal);
    }

    fn build_empty_things_pane(&mut self, w: usize) {
        self.pane.clear();
        self.pane_text("", 0, "No books, pictures or notes yet", w, Style::Bold);
        self.pane_add("", 0, "", Style::Rule);
        let t = self.no_folder_text(".epub, picture or note files");
        self.pane_text("", 0, &t, w, Style::Normal);
        self.pane_add("", 0, "", Style::Normal);
        self.pane_text("", 0, "Books: .epub. Pictures: .png .jpg .gif .bmp. Notes: .md .txt.", w, Style::Dim);
    }

    fn thing_meta(&mut self, i: usize) {
        let t = &mut self.things[i];
        if t.kind == ThingKind::Book && t.meta.is_none() {
            t.meta = Some(match doc::epub_meta(&t.path) {
                Some(m) => (if m.title.is_empty() { files::stem(&t.path) } else { m.title }, m.author, m.spine.len()),
                None => (files::stem(&t.path), String::new(), 0),
            });
        }
    }

    /// The name and the second line of a row in the Things list.
    fn thing_row(&mut self, i: usize) -> (String, String) {
        self.thing_meta(i);
        let t = &self.things[i];
        let ext = t.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match t.kind {
            ThingKind::Book => {
                let (title, author, _) = t.meta.clone().unwrap_or_default();
                (title, if author.is_empty() { "book".into() } else { author })
            }
            ThingKind::Picture => (files::stem(&t.path), format!("picture, {}", ext)),
            ThingKind::Note => (files::stem(&t.path), format!("note, {}", ext)),
        }
    }

    fn build_thing_pane(&mut self, i: usize, w: usize) {
        let tw = w.saturating_sub(LABW);
        self.pane.clear();
        self.thing_meta(i);
        let path = self.things[i].path.clone();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        match self.things[i].kind {
            ThingKind::Book => {
                let (title, author, parts) = self.things[i].meta.clone().unwrap_or_default();
                self.pane_text("", 0, &title, w, Style::Bold);
                self.pane_add("", 0, "", Style::Rule);
                if !author.is_empty() { self.pane_text("author", LABW, &author, tw, Style::Normal); }
                self.pane_text("parts", LABW, &parts.to_string(), tw, Style::Normal);
                match self.places.get(&path) {
                    Some(p) => self.pane_text("place", LABW, &format!("part {}, paragraph {}", p.chapter + 1, p.para + 1), tw, Style::Normal),
                    None => self.pane_text("place", LABW, "not started", tw, Style::Normal),
                }
            }
            ThingKind::Picture => {
                self.pane_text("", 0, &files::stem(&path), w, Style::Bold);
                self.pane_add("", 0, "", Style::Rule);
                if let Some((pw, ph)) = image::dimensions(&path) {
                    self.pane_text("size", LABW, &format!("{} × {}", pw, ph), tw, Style::Normal);
                }
            }
            ThingKind::Note => {
                self.pane_text("", 0, &files::stem(&path), w, Style::Bold);
                self.pane_add("", 0, "", Style::Rule);
                if let Some(d) = doc::load_note(&path) {
                    for (k, p) in d.chapters[0].paras.iter().take(12).enumerate() {
                        if k > 0 { self.pane_add("", 0, "", Style::Normal); }
                        self.pane_text("", 0, &p.text, w, if p.heading { Style::Bold } else { Style::Normal });
                    }
                }
            }
        }
        self.pane_add("", 0, "", Style::Normal);
        let name = files::base_name(&path);
        self.pane_text("file", LABW, &format!("{}, {}", name, files::size_text(size)), tw, Style::Dim);
    }

    fn draw_pane_lines(&mut self) {
        let n = self.pane.len() as i64;
        let avail = self.lbot - self.ltop + 1;
        let rule = "─".repeat(self.pw.max(0) as usize);
        let lines = core::mem::take(&mut self.pane);
        for (r, pl) in lines.iter().enumerate() {
            let r = r as i64;
            if r >= avail { break; }
            self.t.at(self.ltop + r, self.px);
            if n > avail && r == avail - 1 {
                self.t.dim(&format!("… {} more lines", n - r));
                break;
            }
            if !pl.label.is_empty() {
                self.t.dim(&format!("{:<7}", pl.label)).s(" ");
            } else if pl.indent > 0 {
                self.t.spaces(pl.indent as i64);
            }
            match pl.style {
                Style::Bold => { self.t.bold(&pl.text); }
                Style::Dim => { self.t.dim(&pl.text); }
                Style::Rule => { self.t.dim(&rule); }
                Style::Normal => { self.t.s(&pl.text); }
            }
        }
        self.pane = lines;
    }

    // ---------- day view ----------
    fn draw_items(&mut self) {
        let y1 = self.y0 + 3;
        self.clear_row(y1);
        for (i, name) in ITEMS.iter().enumerate() {
            let text = format!(" {} ", name);
            let tl = nchars(&text) as i64;
            let x = self.w / 2 + (i as i64 - self.item as i64) * GAP - tl / 2;
            if x < 1 || x + tl > self.w - 1 { continue; }
            self.t.at(y1, x);
            if i == self.item { self.t.s("\x1b[7;1m").s(&text).s("\x1b[27;22m"); } else { self.t.s(&text); }
        }
    }

    fn draw_list(&mut self) {
        for y in (self.ltop - 1)..=(self.h - 3) { self.clear_row(y); }
        for y in self.ltop..=self.lbot { self.t.at(y, self.px - 2).dim("│"); }
        let n = self.list_count();
        let mut sel = self.lsel[self.item];
        let lw = (self.lw - 2).max(0) as usize;
        if n > 0 && (self.item == PEOPLE || self.item == THINGS) {
            if sel >= n { sel = n - 1; self.lsel[self.item] = sel; }
            // The selected row is always the top slot, so the list rises as you press Down.
            let mut k = 0;
            while k < self.slots as usize && sel + k < n {
                let i = sel + k;
                let y = self.ltop + k as i64 * self.ih;
                let (name, sub) = if self.item == PEOPLE {
                    (self.people[i].name.clone(), self.people[i].sub.clone())
                } else {
                    self.thing_row(i)
                };
                let name = clip(&name, lw);
                self.t.at(y, self.lx);
                if k == 0 { self.t.s("\x1b[7;1m ").s(&name).s(" \x1b[27;22m"); } else { self.t.s(" ").s(&name); }
                if self.ih == 2 {
                    let s = clip(&sub, lw);
                    self.t.at(y + 1, self.lx + 1).dim(&s);
                }
                k += 1;
            }
            if sel > 0 { self.t.at(self.ltop - 1, self.lx).dim(&format!("▲ {}", sel)); }
            let below = n as i64 - sel as i64 - self.slots;
            if below > 0 { self.t.at(self.lbot + 1, self.lx).dim(&format!("▼ {}", below)); }
            if self.item == PEOPLE { self.build_person_pane(sel, self.pw as usize); } else { self.build_thing_pane(sel, self.pw as usize); }
        } else if self.item == PEOPLE {
            self.t.at(self.ltop, self.lx).dim("(no contacts)");
            self.build_empty_people_pane(self.pw as usize);
        } else if self.item == THINGS {
            self.t.at(self.ltop, self.lx).dim("(nothing yet)");
            self.build_empty_things_pane(self.pw as usize);
        } else {
            self.build_info_pane(self.pw as usize);
        }
        self.draw_pane_lines();
    }

    fn draw_day(&mut self) {
        self.t.at(TITLE_ROW, TITLE_COL).s(TITLE_1);
        self.t.at(TITLE_ROW + 1, TITLE_COL).s(TITLE_2);
        self.draw_items();
        self.draw_list();
    }

    // ---------- month view ----------
    fn hline(&mut self, row: i64, gl: i64, seg: &str, l: &str, m: &str, r: &str) {
        let mut s = String::from(l);
        for k in 0..7 {
            s += seg;
            if k < 6 { s += m; }
        }
        s += r;
        self.t.at(row, gl).s(&s);
    }

    fn draw_month(&mut self) {
        self.update_today();
        let (y, m, d) = civil_from_days(self.selday);
        let off = weekday_mon0(days_from_civil(y, m, 1));
        let mlen = month_len(y, m);
        let weeks = (off + mlen + 6) / 7;
        let cw = ((self.w - 16) / 7).min(16).max(3);
        let ch = ((self.h - 8) / 6 - 1).max(1); // sized for 6 weeks so it never jumps
        let gw = 7 * cw + 8;
        let gl = ((self.w - gw) / 2).max(1);
        let top = 5;
        let seg = "─".repeat(cw as usize);

        self.t.at(3, gl).bold(&format!("{} {}", MONTHS[(m - 1) as usize], y));
        for (i, name) in DAYNAMES.iter().enumerate() {
            let name = if cw < 10 { &name[..3] } else { name };
            self.t.at(4, gl + i as i64 * (cw + 1) + 2).s(name);
        }
        for j in 0..weeks {
            let row = top + j * (ch + 1);
            if j == 0 { self.hline(row, gl, &seg, "┌", "┬", "┐"); } else { self.hline(row, gl, &seg, "├", "┼", "┤"); }
            for r in 0..ch {
                let mut s = String::from("│");
                for c in 0..7 {
                    let dnum = j * 7 + c - off + 1;
                    if r == 0 && dnum >= 1 && dnum <= mlen {
                        let mut num = dnum.to_string();
                        let pad = (cw - 1 - num.len() as i64).max(0);
                        if self.selday - (d - 1) + (dnum - 1) == self.today { num = format!("\x1b[4m{}\x1b[24m", num); }
                        s += " ";
                        s += &num;
                        s += &" ".repeat(pad as usize);
                    } else {
                        s += &" ".repeat(cw as usize);
                    }
                    s += "│";
                }
                self.t.at(row + 1 + r, gl).s(&s);
            }
        }
        self.hline(top + weeks * (ch + 1), gl, &seg, "└", "┴", "┘");

        // Heavy border around the selected day.
        let sel_idx = off + d - 1;
        let x0 = gl + (sel_idx % 7) * (cw + 1);
        let x1 = x0 + cw + 1;
        let y0 = top + (sel_idx / 7) * (ch + 1);
        let y1 = y0 + ch + 1;
        let heavy = "━".repeat(cw as usize);
        self.t.at(y0, x0).s("┏").s(&heavy).s("┓");
        for yy in (y0 + 1)..y1 {
            self.t.at(yy, x0).s("┃");
            self.t.at(yy, x1).s("┃");
        }
        self.t.at(y1, x0).s("┗").s(&heavy).s("┛");
        self.t.at(y0 + 1, x0 + 2).bold(&d.to_string());
    }

    // ---------- frame and screens ----------
    fn draw_msg(&mut self) {
        let n = self.w - 6;
        self.t.at(self.h - 2, 3).spaces(n);
        self.t.at(self.h - 2, 3);
        // Button legends for this screen (Select hides them); the right side shows where you are.
        let (hint, right) = if !self.msg.is_empty() {
            (self.msg.clone(), String::new())
        } else if !self.help {
            (String::new(), String::new())
        } else {
            match self.view {
                View::Day => ("[A] Open  [B] Month  [L/R] Day  [Start] Today".into(), String::new()),
                View::Month => ("[A] Open day  [←→] Day  [↑↓] Week  [B] Year".into(), String::new()),
                View::Reader => ("[A]/[X] Focus  [Y] Contents  [L/R] Page  [B] Back".into(), self.reader_status()),
                View::Contents => ("[A] Go  [B] Back".into(), String::new()),
                View::Focus => ("[A] Play/Pause  [↑↓] Speed  [←→] Paragraph  [B] Back".into(), self.focus_status()),
                View::Picture => (String::new(), String::new()),
            }
        };
        let rw = nchars(&right) as i64;
        let hint = clip(&hint, (n - if rw > 0 { rw + 2 } else { 0 }).max(2) as usize);
        self.t.dim(&hint);
        if rw > 0 { self.t.at(self.h - 2, self.w - 3 - rw).dim(&right); }
    }

    fn clear_body(&mut self) {
        for y in 3..=(self.h - 3) { self.clear_row(y); }
    }

    fn draw_body(&mut self) {
        match self.view {
            View::Day => self.draw_day(),
            View::Month => self.draw_month(),
            View::Reader => self.draw_reader(),
            View::Contents => self.draw_contents(),
            View::Focus => self.draw_focus(),
            View::Picture => {}
        }
    }

    fn draw_top(&mut self) {
        if matches!(self.view, View::Day | View::Month) { self.draw_header(); } else { self.draw_book_header(); }
    }

    fn draw_all(&mut self) {
        self.redraw = false;
        self.full = false;
        let (h, w) = Term::size();
        self.h = h as i64;
        self.w = w as i64;
        self.y0 = (self.h * 3 / 10).max(5);
        self.compute_layout();
        self.t.s("\x1b[0m\x1b[2J");
        let (w, h) = (self.w, self.h);
        self.t.at(0, 0).s("┌").rep("─", w - 2).s("┐");
        for y in 1..h - 1 {
            self.t.at(y, 0).s("│");
            self.t.at(y, w - 1).s("│");
        }
        self.t.at(h - 1, 0).s("└").rep("─", w - 2).s("┘");
        let stamp = format!(" v{} ", VERSION);
        self.t.at(h - 1, w - 2 - stamp.len() as i64).s(&stamp); // version stamp, ending where Bash's did
        self.t.at(2, 3).rep("─", w - 6); // rule under the header
        if let Some(r) = self.reader.as_mut() { r.wrap_w = 0; } // re-wrap for the new size
        self.draw_top();
        self.draw_body();
        self.draw_msg();
    }

    // ---------- the reader ----------
    fn text_geom(&self) -> (i64, usize, i64, i64) {
        let tw = (self.w - 8).clamp(10, 72);
        let tx = (self.w - tw) / 2;
        (tx, tw as usize, 3, self.h - 4) // left, width, first row, last row
    }

    fn text_rows(&self) -> usize {
        let (_, _, a, b) = self.text_geom();
        (b - a + 1).max(1) as usize
    }

    /// Wrap the current chapter for the screen width (only when the chapter or width changed).
    fn layout_chapter(&mut self) {
        let (_, tw, _, _) = self.text_geom();
        let Some(r) = self.reader.as_mut() else { return };
        if r.wrap_w == tw && !r.lines.is_empty() { return; }
        r.wrap_w = tw;
        r.lines.clear();
        r.para_line.clear();
        for (pi, p) in r.doc.chapters[r.chapter].paras.iter().enumerate() {
            if pi > 0 { r.lines.push(Line { text: String::new(), para: pi, heading: false }); }
            r.para_line.push(r.lines.len());
            for l in wrap(&p.text, tw) {
                r.lines.push(Line { text: l, para: pi, heading: p.heading });
            }
        }
        if r.lines.is_empty() { r.lines.push(Line { text: String::new(), para: 0, heading: false }); r.para_line.push(0); }
    }

    fn set_chapter(&mut self, ch: usize) {
        if let Some(r) = self.reader.as_mut() {
            r.chapter = ch;
            r.lines.clear();
            r.wrap_w = 0;
            r.top = 0;
        }
        self.layout_chapter();
    }

    fn goto_para(&mut self, para: usize) {
        self.layout_chapter();
        if let Some(r) = self.reader.as_mut() {
            let p = para.min(r.para_line.len().saturating_sub(1));
            r.top = r.para_line.get(p).copied().unwrap_or(0);
        }
    }

    /// The paragraph at the top of the screen (a blank separator line counts as the next paragraph).
    fn top_para(&self) -> usize {
        self.reader.as_ref().and_then(|r| r.lines.get(r.top).map(|l| l.para)).unwrap_or(0)
    }

    fn save_place(&mut self) {
        let para = match self.view { View::Focus => self.reader.as_ref().map_or(0, |r| r.fpara), _ => self.top_para() };
        if let Some(r) = &self.reader {
            let p = Place { chapter: r.chapter, para, wpm: r.wpm };
            let path = r.path.clone();
            self.places.set(&path, p);
        }
    }

    fn open_doc(&mut self, path: PathBuf, book: bool) -> bool {
        let Some(doc) = (if book { doc::load_epub(&path) } else { doc::load_note(&path) }) else { return false };
        if doc.chapters.iter().all(|c| c.paras.is_empty()) && book { return false; }
        let total_words = doc.chapters.iter().flat_map(|c| c.paras.iter()).map(|p| p.text.split(' ').count()).sum();
        let place = self.places.get(&path);
        let mut start = place.map_or(0, |p| p.chapter).min(doc.chapters.len() - 1);
        if place.is_none() {
            // start at the first part with text
            start = doc.chapters.iter().position(|c| !c.paras.is_empty()).unwrap_or(0);
        }
        self.reader = Some(Reader {
            path, doc, chapter: start, top: 0, lines: Vec::new(), wrap_w: 0, para_line: Vec::new(), total_words,
            wpm: place.map_or(300, |p| p.wpm.clamp(50, 1500)), fpara: 0, fword: 0, playing: false,
            next_tick: Instant::now(), csel: 0,
        });
        self.set_chapter(start);
        self.goto_para(place.map_or(0, |p| p.para));
        self.view = View::Reader;
        true
    }

    fn words_before(&self, ch: usize, para: usize, word: usize) -> usize {
        let Some(r) = &self.reader else { return 0 };
        let mut n = 0;
        for (ci, c) in r.doc.chapters.iter().enumerate().take(ch + 1) {
            for (pi, p) in c.paras.iter().enumerate() {
                if ci == ch && pi >= para { break; }
                n += p.text.split(' ').count();
            }
        }
        n + word
    }

    fn percent(&self, ch: usize, para: usize, word: usize) -> usize {
        let total = self.reader.as_ref().map_or(1, |r| r.total_words.max(1));
        self.words_before(ch, para, word) * 100 / total
    }

    fn reader_status(&self) -> String {
        let Some(r) = &self.reader else { return String::new() };
        let pct = self.percent(r.chapter, self.top_para(), 0);
        if r.doc.chapters.len() > 1 { format!("part {}/{}  {}%", r.chapter + 1, r.doc.chapters.len(), pct) } else { format!("{}%", pct) }
    }

    fn draw_reader(&mut self) {
        self.layout_chapter();
        let (tx, _, a, b) = self.text_geom();
        for y in 3..=(self.h - 3) { self.clear_row(y); }
        let Some(r) = self.reader.take() else { return };
        for (k, y) in (a..=b).enumerate() {
            let Some(l) = r.lines.get(r.top + k) else { break };
            self.t.at(y, tx);
            if l.heading { self.t.bold(&l.text); } else { self.t.s(&l.text); }
        }
        self.reader = Some(r);
    }

    /// Move to the next (+1) or previous (-1) part that has text.
    fn step_chapter(&mut self, dir: i64) -> bool {
        let Some(r) = &self.reader else { return false };
        let mut c = r.chapter as i64;
        loop {
            c += dir;
            if c < 0 || c >= r.doc.chapters.len() as i64 { return false; }
            if !r.doc.chapters[c as usize].paras.is_empty() { break; }
        }
        self.set_chapter(c as usize);
        true
    }

    fn scroll(&mut self, delta: i64) {
        let rows = self.text_rows() as i64;
        let Some(r) = self.reader.as_mut() else { return };
        let max_top = (r.lines.len() as i64 - rows).max(0);
        let top = r.top as i64;
        if delta > 0 && top >= max_top {
            if self.step_chapter(1) { return; }
        } else if delta < 0 && top == 0 {
            if self.step_chapter(-1) {
                let rows = self.text_rows() as i64;
                if let Some(r) = self.reader.as_mut() { r.top = (r.lines.len() as i64 - rows).max(0) as usize; }
            }
            return;
        }
        let Some(r) = self.reader.as_mut() else { return };
        r.top = (top + delta).clamp(0, max_top) as usize;
    }

    fn reader_key(&mut self, k: Key) {
        let rows = self.text_rows() as i64;
        match k {
            Key::Down => self.scroll(1),
            Key::Up => self.scroll(-1),
            Key::Right | Key::PgDn => self.scroll(rows),
            Key::Left | Key::PgUp => self.scroll(-rows),
            Key::Char('y') | Key::Char('c') => self.open_contents(),
            Key::Enter | Key::Char('x') | Key::Char('f') => self.open_focus(),
            Key::Back => { self.save_place(); self.reader = None; self.view = View::Day; self.full = true; return; }
            _ => {}
        }
        self.save_place();
    }

    // ---------- contents ----------
    fn open_contents(&mut self) {
        let Some(r) = self.reader.as_mut() else { return };
        if r.doc.toc.is_empty() { self.msg = "No contents in this file".into(); return; }
        r.csel = r.doc.toc.iter().rposition(|e| e.chapter <= r.chapter).unwrap_or(0);
        self.view = View::Contents;
    }

    fn draw_contents(&mut self) {
        for y in 3..=(self.h - 3) { self.clear_row(y); }
        let (tx, tw, a, b) = self.text_geom();
        let rows = (b - a + 1) as usize;
        let Some(r) = self.reader.take() else { return };
        let n = r.doc.toc.len();
        let first = if r.csel >= rows / 2 { (r.csel - rows / 2).min(n.saturating_sub(rows)) } else { 0 };
        for k in 0..rows {
            let i = first + k;
            let Some(e) = r.doc.toc.get(i) else { break };
            let ind = (e.depth * 2).min(tw / 2);
            let label = if e.label.is_empty() { format!("Part {}", e.chapter + 1) } else { e.label.clone() };
            let label = clip(&label, tw.saturating_sub(ind + 2));
            self.t.at(a + k as i64, tx + ind as i64);
            if i == r.csel { self.t.s("\x1b[7;1m ").s(&label).s(" \x1b[27;22m"); } else if e.chapter == r.chapter { self.t.s(" ").bold(&label); } else { self.t.s(" ").s(&label); }
        }
        if first > 0 { self.t.at(a, tx - 3).dim("▲"); }
        if first + rows < n { self.t.at(b, tx - 3).dim("▼"); }
        self.reader = Some(r);
    }

    fn contents_key(&mut self, k: Key) {
        let rows = self.text_rows();
        let Some(r) = self.reader.as_mut() else { return };
        let n = r.doc.toc.len();
        match k {
            Key::Down => if r.csel + 1 < n { r.csel += 1 },
            Key::Up => r.csel = r.csel.saturating_sub(1),
            Key::Right | Key::PgDn => r.csel = (r.csel + rows).min(n.saturating_sub(1)),
            Key::Left | Key::PgUp => r.csel = r.csel.saturating_sub(rows),
            Key::Enter => {
                let ch = r.doc.toc[r.csel].chapter;
                self.set_chapter(ch);
                self.view = View::Reader;
                self.save_place();
            }
            Key::Back | Key::Char('c') | Key::Char('y') => self.view = View::Reader,
            _ => {}
        }
    }

    // ---------- focus mode: one word at a time ----------
    fn open_focus(&mut self) {
        let para = self.top_para();
        let Some(r) = self.reader.as_mut() else { return };
        r.fpara = para;
        r.fword = 0;
        r.playing = false;
        self.view = View::Focus;
    }

    fn focus_word(&self) -> Option<&str> {
        let r = self.reader.as_ref()?;
        let p = r.doc.chapters[r.chapter].paras.get(r.fpara)?;
        p.text.split(' ').nth(r.fword)
    }

    /// Advance one word (dir 1) or go back one (dir -1), across paragraphs and parts.
    fn focus_step(&mut self, dir: i64) -> bool {
        let Some(r) = self.reader.as_mut() else { return false };
        let nwords = |r: &Reader, p: usize| r.doc.chapters[r.chapter].paras.get(p).map_or(0, |p| p.text.split(' ').count());
        if dir > 0 {
            if r.fword + 1 < nwords(r, r.fpara) { r.fword += 1; return true; }
            if r.fpara + 1 < r.doc.chapters[r.chapter].paras.len() { r.fpara += 1; r.fword = 0; return true; }
            if self.step_chapter(1) {
                if let Some(r) = self.reader.as_mut() { r.fpara = 0; r.fword = 0; }
                return true;
            }
            false
        } else {
            if r.fword > 0 { r.fword -= 1; return true; }
            if r.fpara > 0 { r.fpara -= 1; r.fword = nwords(r, r.fpara).saturating_sub(1); return true; }
            if self.step_chapter(-1) {
                if let Some(r) = self.reader.as_mut() {
                    r.fpara = r.doc.chapters[r.chapter].paras.len().saturating_sub(1);
                    r.fword = nwords(r, r.fpara).saturating_sub(1);
                }
                return true;
            }
            false
        }
    }

    /// How long the current word stays: longer after punctuation, long words and paragraph ends.
    fn word_delay(&self) -> Duration {
        let Some(r) = &self.reader else { return Duration::from_secs(1) };
        let base = 60_000.0 / r.wpm.max(1) as f32;
        let w = self.focus_word().unwrap_or("");
        let mut k = 1.0;
        let last_word = r.doc.chapters[r.chapter].paras.get(r.fpara).map_or(true, |p| p.text.split(' ').count() == r.fword + 1);
        if w.ends_with(['.', '!', '?', '…']) || last_word { k = 2.0 }
        else if w.ends_with([',', ';', ':', '—', ')']) { k = 1.5 }
        if nchars(w) > 8 { k *= 1.3; }
        Duration::from_millis((base * k) as u64)
    }

    fn focus_status(&self) -> String {
        let Some(r) = &self.reader else { return String::new() };
        format!("{} wpm  {}%{}", r.wpm, self.percent(r.chapter, r.fpara, r.fword), if r.playing { "" } else { "  paused" })
    }

    fn draw_focus(&mut self) {
        for y in 3..=(self.h - 3) { self.clear_row(y); }
        let cy = self.h / 2;
        let cx = self.w / 2;
        let half = 15.min(self.w / 2 - 3);
        self.t.at(cy - 2, cx - half).dim(&format!("{}┬{}", "─".repeat(half as usize), "─".repeat(half as usize)));
        self.t.at(cy + 2, cx - half).dim(&format!("{}┴{}", "─".repeat(half as usize), "─".repeat(half as usize)));
        let word = self.focus_word().unwrap_or("").to_string();
        let chars: Vec<char> = word.chars().collect();
        // The focus letter: about a third of the way into the word, skipping leading punctuation.
        let lead = chars.iter().take_while(|c| !c.is_alphanumeric()).count();
        let core = chars.len() - lead - chars.iter().rev().take_while(|c| !c.is_alphanumeric()).count().min(chars.len() - lead);
        let orp = lead + match core { 0 | 1 => 0, 2..=5 => 1, 6..=9 => 2, 10..=13 => 3, _ => 4 };
        let orp = orp.min(chars.len().saturating_sub(1));
        let start = (cx - orp as i64).max(1);
        let maxw = (self.w - 1 - start).max(0) as usize;
        self.t.at(cy, start);
        let mut s = String::new();
        for (i, c) in chars.iter().take(maxw).enumerate() {
            if i == orp {
                self.t.s(&s);
                s.clear();
                self.t.s("\x1b[1;4m").s(&c.to_string()).s("\x1b[22;24m");
            } else {
                s.push(*c);
            }
        }
        self.t.s(&s);
    }

    fn focus_key(&mut self, k: Key) {
        let Some(r) = self.reader.as_mut() else { return };
        match k {
            Key::Up => r.wpm = (r.wpm + 25).min(1500),
            Key::Down => r.wpm = r.wpm.saturating_sub(25).max(50),
            Key::PgDn => { r.playing = false; self.focus_step(1); }
            Key::PgUp => { r.playing = false; self.focus_step(-1); }
            Key::Right => {
                r.playing = false;
                if r.fpara + 1 < r.doc.chapters[r.chapter].paras.len() { r.fpara += 1; r.fword = 0; }
                else if self.step_chapter(1) { if let Some(r) = self.reader.as_mut() { r.fpara = 0; r.fword = 0; } }
            }
            Key::Left => { r.playing = false; if r.fword > 0 { r.fword = 0 } else if r.fpara > 0 { r.fpara -= 1; } }
            Key::Enter => {
                r.playing = !r.playing;
                let d = self.word_delay();
                if let Some(r) = self.reader.as_mut() { r.next_tick = Instant::now() + d; }
                if self.reader.as_ref().map_or(false, |r| !r.playing) { self.save_place(); }
            }
            Key::Back | Key::Char('f') | Key::Char('x') => {
                let para = r.fpara;
                self.save_place();
                self.view = View::Reader;
                self.goto_para(para);
            }
            _ => {}
        }
    }

    fn focus_tick(&mut self) {
        let Some(r) = &self.reader else { return };
        if !r.playing || Instant::now() < r.next_tick { return; }
        if !self.focus_step(1) {
            if let Some(r) = self.reader.as_mut() { r.playing = false; }
            self.save_place();
        }
        let d = self.word_delay();
        if let Some(r) = self.reader.as_mut() { r.next_tick += d; if r.next_tick < Instant::now() { r.next_tick = Instant::now() + d; } }
        self.draw_focus();
        self.draw_msg();
        self.t.flush();
    }

    // ---------- pictures ----------
    fn picture_list(&self) -> Vec<usize> {
        (0..self.things.len()).filter(|&i| self.things[i].kind == ThingKind::Picture).collect()
    }

    fn show_picture(&mut self, i: usize) -> bool {
        let path = self.things[i].path.clone();
        let name = files::base_name(&path);
        let sixel = image::use_sixel();
        if !sixel && self.fb.is_none() { self.fb = image::Fb::open(); }
        if !sixel && self.fb.is_none() { self.msg = "No framebuffer here, so pictures can't be shown".into(); return false; }
        let Some(img) = image::decode(&path) else { self.msg = format!("Can't read the picture {}", name); return false; };
        if sixel {
            // Fit to the cell grid above the bottom row, centred on whole cells.
            let (cw, chh) = Term::cell_px();
            let (rows, cols) = Term::size();
            let fitted = image::fit(&img, cols * cw, (rows - 1) * chh);
            drop(img);
            let (wc, hc) = ((fitted.w + cw - 1) / cw, (fitted.h + chh - 1) / chh);
            self.t.s("\x1b[0m\x1b[2J").at(((rows - 1 - hc.min(rows - 1)) / 2) as i64, ((cols - wc.min(cols)) / 2) as i64);
            image::sixel(&fitted, &mut self.t.out);
            self.t.at(rows as i64 - 1, 3).dim(&format!("{}   [←→] Next   [B] Back", name));
            self.t.flush();
        } else {
            let fb = self.fb.as_mut().unwrap();
            let fitted = image::fit(&img, fb.w, fb.h);
            drop(img);
            if self.view != View::Picture { self.t.flush(); image::Fb::graphics(true); }
            fb.show(&fitted);
        }
        self.picture = i;
        self.view = View::Picture;
        true
    }

    fn picture_key(&mut self, k: Key) {
        let list = self.picture_list();
        let pos = list.iter().position(|&i| i == self.picture).unwrap_or(0);
        match k {
            Key::Right | Key::Down | Key::PgDn if pos + 1 < list.len() => { self.show_picture(list[pos + 1]); }
            Key::Left | Key::Up | Key::PgUp if pos > 0 => { self.show_picture(list[pos - 1]); }
            Key::Back | Key::Enter | Key::Char('q') => {
                if !image::use_sixel() { image::Fb::graphics(false); }
                self.view = View::Day;
                self.lsel[THINGS] = self.picture;
                self.full = true;
            }
            _ => {}
        }
    }

    // ---------- day and month keys (as the Bash version) ----------
    fn day_key(&mut self, k: Key) {
        let n = ITEMS.len();
        match (self.view, k) {
            (View::Day, Key::Left) => if self.item > 0 { self.item -= 1 },
            (View::Day, Key::Right) => if self.item < n - 1 { self.item += 1 },
            (View::Day, Key::Down) => if self.lsel[self.item] + 1 < self.list_count() { self.lsel[self.item] += 1 },
            (View::Day, Key::Up) => if self.lsel[self.item] > 0 { self.lsel[self.item] -= 1 },
            (View::Day, Key::Enter) => {
                let c = self.list_count();
                if c > 0 && self.item == THINGS {
                    let i = self.lsel[THINGS].min(c - 1);
                    let path = self.things[i].path.clone();
                    match self.things[i].kind {
                        ThingKind::Picture => { self.show_picture(i); }
                        kind => if self.open_doc(path, kind == ThingKind::Book) { self.full = true; } else {
                            self.msg = format!("Can't read {}", files::base_name(&self.things[i].path));
                        },
                    }
                } else if c > 0 {
                    let sel = self.lsel[self.item];
                    self.msg = format!("{}: full view not built yet", self.people[sel].name);
                } else {
                    self.msg = format!("{}: not built yet", ITEMS[self.item]);
                }
            }
            (View::Day, Key::Back) => { self.view = View::Month; self.full = true; }
            (View::Month, Key::Left) => self.selday -= 1,
            (View::Month, Key::Right) => self.selday += 1,
            (View::Month, Key::Up) => self.selday -= 7,
            (View::Month, Key::Down) => self.selday += 7,
            (View::Month, Key::Enter) => { self.view = View::Day; self.full = true; }
            (View::Month, Key::Back) => self.msg = "Year view: not built yet".into(),
            (_, Key::PgUp) => self.selday -= 1,
            (_, Key::PgDn) => self.selday += 1,
            (_, Key::Char('x')) => self.msg = "Options: not built yet".into(),
            (_, Key::Char('y')) => self.msg = "New and edit: not built yet".into(),
            _ => {}
        }
    }

    pub fn run(&mut self) {
        self.t.start();
        self.update_today();
        self.selday = self.today;
        self.draw_all();
        self.t.flush();
        loop {
            if QUIT.load(Ordering::Relaxed) { break; }
            if RESIZED.swap(false, Ordering::Relaxed) { self.redraw = true; }
            let wait = match (self.view, &self.reader) {
                (View::Focus, Some(r)) if r.playing => r.next_tick.saturating_duration_since(Instant::now()).as_millis().min(1000) as i32,
                _ => 1000,
            };
            match self.t.key(wait) {
                Some(k) => {
                    let before = self.view;
                    self.msg.clear();
                    if k == Some(Key::Char('q')) || k == Some(Key::Char('Q')) {
                        if self.view == View::Picture && !image::use_sixel() { image::Fb::graphics(false); }
                        self.save_place();
                        break;
                    }
                    if k == Some(Key::Char('\t')) {
                        self.help = !self.help; // Select
                    } else if k == Some(Key::Home) {
                        // Start: home to today's day view, closing any book or picture.
                        if self.view == View::Picture && !image::use_sixel() { image::Fb::graphics(false); }
                        self.save_place();
                        self.reader = None;
                        self.update_today();
                        self.selday = self.today;
                        self.view = View::Day;
                        self.full = true;
                    } else if let Some(k) = k {
                        match self.view {
                            View::Day | View::Month => self.day_key(k),
                            View::Reader => self.reader_key(k),
                            View::Contents => self.contents_key(k),
                            View::Focus => self.focus_key(k),
                            View::Picture => self.picture_key(k),
                        }
                    }
                    if self.view == View::Picture { continue; }
                    if before != self.view && !matches!((before, self.view), (View::Day, View::Month) | (View::Month, View::Day)) {
                        self.full = true;
                    }
                    if self.redraw || self.full {
                        self.draw_all();
                    } else if self.view == View::Day {
                        self.draw_header(); self.draw_items(); self.draw_list(); self.draw_msg();
                    } else if self.view == View::Month {
                        self.draw_header(); self.clear_body(); self.draw_month(); self.draw_msg();
                    } else {
                        self.draw_book_header(); self.draw_body(); self.draw_msg();
                    }
                    self.t.flush();
                }
                None => {
                    if self.view == View::Picture { continue; }
                    if self.view == View::Focus { self.focus_tick(); }
                    if self.redraw { self.draw_all(); }
                    if matches!(self.view, View::Day | View::Month) { self.draw_header(); } // keep the clock current
                    self.t.flush();
                }
            }
        }
        self.t.stop();
    }
}
