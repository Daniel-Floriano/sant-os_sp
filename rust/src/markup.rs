//! A forgiving XML/HTML tokenizer, enough for EPUB container, OPF, NCX, nav and XHTML files.

pub enum Ev<'a> {
    Start { name: String, attrs: &'a str, empty: bool },
    End(String),
    Text(&'a str),
}

/// Calls `f` for every tag and text run. Comments, doctypes and processing instructions are skipped.
pub fn walk<'a>(s: &'a str, mut f: impl FnMut(Ev<'a>)) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            let j = s[i..].find('<').map(|k| i + k).unwrap_or(b.len());
            f(Ev::Text(&s[i..j]));
            i = j;
            continue;
        }
        if s[i..].starts_with("<!--") {
            i = s[i..].find("-->").map(|k| i + k + 3).unwrap_or(b.len());
            continue;
        }
        if s[i..].starts_with("<![CDATA[") {
            let j = s[i..].find("]]>").map(|k| i + k).unwrap_or(b.len());
            f(Ev::Text(&s[i + 9..j]));
            i = (j + 3).min(b.len());
            continue;
        }
        // find the end of the tag, respecting quotes
        let mut j = i + 1;
        let mut q = 0u8;
        while j < b.len() {
            let c = b[j];
            if q != 0 { if c == q { q = 0; } } else if c == b'"' || c == b'\'' { q = c; } else if c == b'>' { break; }
            j += 1;
        }
        let inner = &s[i + 1..j.min(b.len())];
        i = j + 1;
        if inner.starts_with('!') || inner.starts_with('?') { continue; }
        if let Some(rest) = inner.strip_prefix('/') {
            f(Ev::End(local(rest.trim())));
            continue;
        }
        let empty = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let n = inner.find(|c: char| c.is_ascii_whitespace()).unwrap_or(inner.len());
        f(Ev::Start { name: local(&inner[..n]), attrs: &inner[n..], empty });
    }
}

/// Tag name, lower case, without a namespace prefix ("dc:title" -> "title").
fn local(n: &str) -> String {
    let n = n.rsplit(':').next().unwrap_or(n);
    n.to_ascii_lowercase()
}

/// The value of one attribute (name compared without case and without a namespace prefix).
pub fn attr(attrs: &str, want: &str) -> Option<String> {
    let b = attrs.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') { i += 1; }
        let ns = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() && b[i] != b'/' { i += 1; }
        let name = &attrs[ns..i];
        while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
        let mut val = "";
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q { i += 1; }
                val = &attrs[vs..i.min(b.len())];
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() { i += 1; }
                val = &attrs[vs..i];
            }
        }
        if name.is_empty() { i += 1; continue; }
        let lname = name.rsplit(':').next().unwrap_or(name);
        if lname.eq_ignore_ascii_case(want) { return Some(entities(val)); }
    }
    None
}

/// Decode character references and the named entities books actually use.
pub fn entities(s: &str) -> String {
    if !s.contains('&') { return s.to_string(); }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find('&') {
        out.push_str(&rest[..k]);
        rest = &rest[k..];
        let end = rest[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace() || c == '<').map(|e| e + 1);
        let decoded = match end {
            Some(e) if rest.as_bytes().get(e) == Some(&b';') => {
                let name = &rest[1..e];
                let ch = if let Some(n) = name.strip_prefix('#') {
                    let v = if let Some(h) = n.strip_prefix('x').or_else(|| n.strip_prefix('X')) {
                        u32::from_str_radix(h, 16).ok()
                    } else { n.parse().ok() };
                    v.and_then(char::from_u32).map(|c| c.to_string())
                } else {
                    named(name).map(|c| c.to_string())
                };
                ch.map(|c| (c, e + 1))
            }
            _ => None,
        };
        match decoded {
            Some((c, used)) => { out.push_str(&c); rest = &rest[used..]; }
            None => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out.push_str(rest);
    out
}

fn named(n: &str) -> Option<&'static str> {
    Some(match n {
        "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", "nbsp" => " ",
        "mdash" => "—", "ndash" => "–", "hellip" => "…", "lsquo" => "‘", "rsquo" => "’",
        "ldquo" => "“", "rdquo" => "”", "bull" => "•", "middot" => "·", "deg" => "°", "euro" => "€",
        "copy" => "©", "reg" => "®", "trade" => "™", "shy" => "", "zwnj" => "", "zwj" => "",
        "thinsp" => " ", "ensp" => " ", "emsp" => " ", "laquo" => "«", "raquo" => "»",
        "times" => "×", "eacute" => "é", "egrave" => "è", "agrave" => "à", "aacute" => "á",
        "ouml" => "ö", "uuml" => "ü", "auml" => "ä", "szlig" => "ß", "ccedil" => "ç", "iacute" => "í",
        "oacute" => "ó", "uacute" => "ú", "ntilde" => "ñ", "pound" => "£", "sect" => "§", "para" => "¶",
        _ => return None,
    })
}
