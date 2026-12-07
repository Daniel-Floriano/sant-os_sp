//! vCard reader: a line-for-line port of the Bash version's awk parser (vCard 2.1/3.0/4.0,
//! several cards per file, folded lines, CRLF, a BOM, Apple "item1." prefixes, TYPE= variants).
//! Works on bytes, like awk in the C locale; only ASCII punctuation is interpreted.

pub const RS: char = '\u{1e}'; // a newline inside a NOTE value

pub struct Field {
    pub kind: String,
    pub label: String,
    pub value: String,
}

pub struct Person {
    pub name: String,
    pub sub: String,
    pub src: String,
    pub fields: Vec<Field>,
}

#[derive(Default)]
struct Card {
    fn_: String, nfull: String, org: String, title: String, nick: String,
    bday: String, rev: String, note: String,
    f: Vec<(String, String, String)>,
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

fn unesc(s: &str) -> String {
    s.replace("\\,", ",").replace(r"\;", ";").replace("\\n", "\u{1e}").replace("\\N", "\u{1e}")
}

fn label_of(params: &str) -> &'static str {
    for tk in params.split(|c| c == ';' || c == ',' || c == '=') {
        let tk = tk.replace('"', "");
        match tk.as_str() {
            "cell" | "mobile" | "iphone" => return "mobile",
            "work" => return "work",
            "home" => return "home",
            "fax" => return "fax",
            "pager" => return "pager",
            "main" => return "main",
            "other" => return "other",
            _ => {}
        }
    }
    ""
}

fn dateish(v: &str) -> String {
    let b = v.as_bytes();
    if b.len() >= 8 && b[..8].iter().all(u8::is_ascii_digit) {
        format!("{}-{}-{}", &v[..4], &v[4..6], &v[6..8])
    } else {
        crate::text::take(v, 10).to_string()
    }
}

struct Parser {
    cards: Vec<Person>,
    cur: Option<Card>,
    src: String,
}

impl Parser {
    fn addf(c: &mut Card, kind: &str, lab: &str, v: &str) {
        let v = trim(v);
        if !v.is_empty() {
            c.f.push((kind.into(), lab.into(), v.into()));
        }
    }

    fn finish(&mut self, c: Card) {
        let first = |kinds: &[&str]| c.f.iter().find(|f| kinds.contains(&f.0.as_str())).map(|f| f.2.clone());
        let mut nm = [&c.fn_, &c.nfull, &c.org].iter().find(|s| !s.is_empty()).map(|s| s.to_string());
        if nm.is_none() {
            nm = first(&["email"]);
        }
        let nm = nm.unwrap_or_else(|| "(unnamed)".into());
        let mut sb = [&c.org, &c.title].iter().find(|s| !s.is_empty()).map(|s| s.to_string());
        if sb.is_none() {
            sb = first(&["email", "tel"]);
        }
        let mut fields = Vec::new();
        let mut push = |k: &str, l: &str, v: &str| fields.push(Field { kind: k.into(), label: l.into(), value: v.into() });
        for (k, v) in [("org", &c.org), ("title", &c.title), ("nick", &c.nick)] {
            if !v.is_empty() { push(k, "", v); }
        }
        for k in ["tel", "email", "addr", "url"] {
            for f in c.f.iter().filter(|f| f.0 == k) { push(&f.0, &f.1, &f.2); }
        }
        for (k, v) in [("bday", &c.bday), ("rev", &c.rev), ("note", &c.note)] {
            if !v.is_empty() { push(k, "", v); }
        }
        self.cards.push(Person { name: nm, sub: sb.unwrap_or_default(), src: self.src.clone(), fields });
    }

    fn handle(&mut self, line: &str) {
        let mut inq = false;
        let mut colon = None;
        for (i, b) in line.bytes().enumerate() {
            if b == b'"' { inq = !inq } else if b == b':' && !inq { colon = Some(i); break; }
        }
        let Some(colon) = colon else { return };
        let left = &line[..colon];
        let val: String = line[colon + 1..].chars().map(|c| if (c as u32) < 32 || c as u32 == 127 { ' ' } else { c }).collect();
        let parts: Vec<&str> = left.split(';').collect();
        let mut name = parts[0].to_ascii_uppercase();
        if let Some(i) = name.find('.') { name = name[i + 1..].to_string(); }
        if name == "BEGIN" {
            if trim(&val).eq_ignore_ascii_case("VCARD") { self.cur = Some(Card::default()); }
            return;
        }
        if name == "END" {
            if let Some(c) = self.cur.take() { self.finish(c); }
            return;
        }
        let Some(c) = self.cur.as_mut() else { return };
        let mut params = String::new();
        for p in &parts[1..] { params.push(';'); params.push_str(&p.to_ascii_lowercase()); }
        let lab = label_of(&params);
        match name.as_str() {
            "FN" => c.fn_ = trim(&unesc(&val)).into(),
            "N" => {
                let a: Vec<&str> = val.split(';').collect();
                let g = |i: usize| a.get(i).copied().unwrap_or("");
                let mut nm = format!("{} {} {} {} {}", g(3), g(1), g(2), g(0), g(4));
                while nm.contains("  ") { nm = nm.replace("  ", " "); }
                c.nfull = trim(&unesc(&nm)).into();
            }
            "ORG" => {
                let mut v = String::new();
                let mut semi = false;
                for ch in val.chars() {
                    if ch == ';' { if !semi { v.push_str(", "); } semi = true; } else { v.push(ch); semi = false; }
                }
                if let Some(s) = v.strip_suffix(", ") { v = s.into(); }
                c.org = trim(&unesc(&v)).into();
            }
            "TITLE" => c.title = trim(&unesc(&val)).into(),
            "NICKNAME" => c.nick = trim(&unesc(&val)).into(),
            "TEL" => {
                let v = if val.len() >= 4 && val[..4].eq_ignore_ascii_case("tel:") { &val[4..] } else { &val[..] };
                Self::addf(c, "tel", lab, &unesc(v));
            }
            "EMAIL" => Self::addf(c, "email", lab, &unesc(&val)),
            "ADR" => {
                let s: Vec<&str> = val.split(';').take(7).filter(|x| !x.is_empty()).collect();
                Self::addf(c, "addr", lab, &unesc(&s.join(", ")));
            }
            "URL" => Self::addf(c, "url", "", &unesc(&val)),
            "BDAY" => c.bday = dateish(trim(&val)),
            "REV" => c.rev = dateish(trim(&val)),
            "NOTE" => c.note = trim(&unesc(&val)).into(),
            _ => {}
        }
    }

    fn file(&mut self, path: &std::path::Path) {
        let Ok(bytes) = std::fs::read(path) else { return };
        let text = String::from_utf8_lossy(&bytes);
        self.src = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.cur = None;
        let mut cur = String::new();
        let mut have = false;
        let mut skip = false;
        let mut first = true;
        for raw in text.split('\n') {
            let mut line = raw;
            if first { line = line.strip_prefix('\u{feff}').unwrap_or(line); first = false; }
            let line = line.strip_suffix('\r').unwrap_or(line);
            if have && (line.starts_with(' ') || line.starts_with('\t')) {
                if !skip { cur.push_str(&line[1..]); }
                continue;
            }
            if have && !skip && !cur.is_empty() { let c = core::mem::take(&mut cur); self.handle(&c); }
            cur = line.to_string();
            have = true;
            let head = crate::text::take(line, 16).to_ascii_uppercase();
            let h = head.strip_prefix("ITEM").map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit())).and_then(|r| {
                if head.len() - r.len() > 4 { r.strip_prefix('.') } else { None }
            }).unwrap_or(&head);
            skip = ["PHOTO", "LOGO", "KEY", "SOUND"].iter().any(|p| h.starts_with(p));
        }
        if have && !skip && !cur.is_empty() { let c = core::mem::take(&mut cur); self.handle(&c); }
    }
}

/// Every contact in these files, sorted by name (stable, ASCII case folded, like the awk version).
pub fn load(files: &[std::path::PathBuf]) -> Vec<Person> {
    let mut p = Parser { cards: Vec::new(), cur: None, src: String::new() };
    for f in files { p.file(f); }
    p.cards.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    p.cards
}
