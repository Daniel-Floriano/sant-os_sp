//! Books and notes as chapters of paragraphs. A paragraph index is the reading position that is
//! saved, so the C and Rust versions split paragraphs by exactly the same rules.

use crate::markup::{attr, entities, walk, Ev};
use crate::files;
use crate::zip::Zip;
use std::path::Path;

pub struct Para {
    pub text: String,
    pub heading: bool,
}

pub struct Chapter {
    pub paras: Vec<Para>,
    pub title: Option<String>,
}

pub struct TocEntry {
    pub depth: usize,
    pub label: String,
    pub chapter: usize,
    pub blk: usize,
    frag: String,
}

pub struct Doc {
    pub title: String,
    pub chapters: Vec<Chapter>,
    pub toc: Vec<TocEntry>,
}

/// Collapse runs of whitespace into one space.
fn squash(s: &str, out: &mut String) {
    for c in s.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() { out.push(' '); }
        } else {
            out.push(c);
        }
    }
}

const BOUNDARY: &[&str] = &[
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "dl", "dt", "dd", "blockquote",
    "section", "article", "header", "footer", "aside", "nav", "figure", "figcaption", "table", "tr",
    "td", "th", "pre", "hr", "br", "body",
];

/// XHTML to paragraphs: block tags (opening or closing) end a paragraph; head, script and style are skipped.
pub fn xhtml_paras(src: &str) -> (Vec<Para>, Vec<(String, usize)>) {
    let mut paras = Vec::new();
    let mut ids = Vec::new();
    let mut inbody = !src.contains("<body");
    let mut cur = String::new();
    let mut cur_heading = false;
    let mut skip: Option<String> = None;
    let mut hdepth = 0usize;
    let flush = |cur: &mut String, h: &mut bool, paras: &mut Vec<Para>| {
        let t = cur.trim();
        if !t.is_empty() { paras.push(Para { text: t.to_string(), heading: *h }); }
        cur.clear();
        *h = false;
    };
    walk(src, |ev| match ev {
        Ev::Start { name, empty, attrs } => {
            if skip.is_some() { return; }
            if !empty && matches!(name.as_str(), "head" | "script" | "style") { skip = Some(name); return; }
            if name == "body" { flush(&mut cur, &mut cur_heading, &mut paras); inbody = true; return; }
            if !inbody { return; }
            if let Some(id) = attr(attrs, "id").filter(|i| !i.is_empty()) { ids.push((id, paras.len())); }
            if BOUNDARY.contains(&name.as_str()) { flush(&mut cur, &mut cur_heading, &mut paras); }
            if !empty && name.len() == 2 && name.starts_with('h') && name.as_bytes()[1].is_ascii_digit() { hdepth += 1; }
        }
        Ev::End(name) => {
            if let Some(s) = &skip { if *s == name { skip = None; } return; }
            if name == "body" { flush(&mut cur, &mut cur_heading, &mut paras); inbody = false; return; }
            if BOUNDARY.contains(&name.as_str()) { flush(&mut cur, &mut cur_heading, &mut paras); }
            if name.len() == 2 && name.starts_with('h') && name.as_bytes()[1].is_ascii_digit() { hdepth = hdepth.saturating_sub(1); }
        }
        Ev::Text(t) => {
            if skip.is_some() || !inbody { return; }
            let before = cur.trim().len();
            squash(&entities(t), &mut cur);
            if hdepth > 0 && cur.trim().len() > before { cur_heading = true; }
        }
    });
    flush(&mut cur, &mut cur_heading, &mut paras);
    (paras, ids)
}

/// Plain text notes. .txt: paragraphs are separated by blank lines. .md: headings ("# ") and list
/// items ("- ", "* ", "+ ", "1. ", "1) ") also start a paragraph; bullets are shown as "• ".
pub fn note_paras(text: &str, markdown: bool) -> (Vec<Para>, Vec<TocEntry>) {
    let mut paras: Vec<Para> = Vec::new();
    let mut toc = Vec::new();
    let mut cur = String::new();
    let mut heading = false;
    let push = |cur: &mut String, heading: &mut bool, paras: &mut Vec<Para>| {
        let mut t = String::new();
        squash(cur, &mut t);
        let t = t.trim();
        if !t.is_empty() { paras.push(Para { text: t.to_string(), heading: *heading }); }
        cur.clear();
        *heading = false;
    };
    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        if l.trim().is_empty() { push(&mut cur, &mut heading, &mut paras); continue; }
        if markdown {
            let t = l.trim_start();
            let hashes = t.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && (t[hashes..].starts_with(' ') || t.len() == hashes) {
                push(&mut cur, &mut heading, &mut paras);
                let label = t[hashes..].split_whitespace().collect::<Vec<_>>().join(" ");
                if !label.is_empty() {
                    toc.push(TocEntry { depth: hashes - 1, label: label.clone(), chapter: 0, blk: paras.len(), frag: String::new() });
                }
                cur.push_str(&label);
                heading = true;
                push(&mut cur, &mut heading, &mut paras);
                continue;
            }
            let bullet = ["- ", "* ", "+ "].iter().any(|p| t.starts_with(p));
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            let numbered = digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "));
            if bullet || numbered {
                push(&mut cur, &mut heading, &mut paras);
                if bullet { cur.push_str("• "); cur.push_str(&t[2..]); } else { cur.push_str(t); }
                continue;
            }
        }
        if !cur.is_empty() { cur.push(' '); }
        cur.push_str(l);
    }
    push(&mut cur, &mut heading, &mut paras);
    (paras, toc)
}

fn dir_of(p: &str) -> &str {
    match p.rfind('/') { Some(i) => &p[..i + 1], None => "" }
}

/// Resolve an href against a base folder inside the zip: percent-decoding, "./" and "../".
fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let mut bytes = Vec::new();
    let hb = href.as_bytes();
    let mut i = 0;
    while i < hb.len() {
        if hb[i] == b'%' && i + 2 < hb.len() {
            if let Ok(v) = u8::from_str_radix(&href[i + 1..i + 3], 16) { bytes.push(v); i += 3; continue; }
        }
        bytes.push(hb[i]);
        i += 1;
    }
    let href = String::from_utf8_lossy(&bytes);
    let full = if href.starts_with('/') { href[1..].to_string() } else { format!("{}{}", base, href) };
    let mut parts: Vec<&str> = Vec::new();
    for seg in full.split('/') {
        match seg { "" | "." => {}, ".." => { parts.pop(); }, s => parts.push(s) }
    }
    parts.join("/")
}

pub struct EpubMeta {
    pub title: String,
    pub author: String,
    pub spine: Vec<String>,
    toc_ncx: Option<String>,
    toc_nav: Option<String>,
    zip: Zip,
}

/// Open the zip and read the package file: title, author, spine order and where the contents are.
pub fn epub_meta(path: &Path) -> Option<EpubMeta> {
    let zip = Zip::open(std::fs::read(path).ok()?)?;
    let container = zip.read_str("META-INF/container.xml")?;
    let mut opf_path = None;
    walk(&container, |ev| if let Ev::Start { name, attrs, .. } = ev {
        if name == "rootfile" && opf_path.is_none() { opf_path = attr(attrs, "full-path"); }
    });
    let opf_path = opf_path?;
    let opf = zip.read_str(&opf_path)?;
    let base = dir_of(&opf_path).to_string();
    let (mut title, mut author) = (String::new(), String::new());
    let mut manifest: Vec<(String, String, String, String)> = Vec::new(); // id, href, media-type, properties
    let mut spine_ids = Vec::new();
    let mut toc_id = None;
    let mut grab: Option<&'static str> = None;
    let mut buf = String::new();
    walk(&opf, |ev| match ev {
        Ev::Start { name, attrs, empty } => match name.as_str() {
            "title" if title.is_empty() && !empty => { grab = Some("title"); buf.clear(); }
            "creator" if author.is_empty() && !empty => { grab = Some("creator"); buf.clear(); }
            "item" => manifest.push((
                attr(attrs, "id").unwrap_or_default(), attr(attrs, "href").unwrap_or_default(),
                attr(attrs, "media-type").unwrap_or_default(), attr(attrs, "properties").unwrap_or_default(),
            )),
            "itemref" => if let Some(id) = attr(attrs, "idref") { spine_ids.push(id) },
            "spine" => toc_id = attr(attrs, "toc"),
            _ => {}
        },
        Ev::Text(t) => if grab.is_some() { squash(&entities(t), &mut buf) },
        Ev::End(name) => {
            if grab == Some("title") && name == "title" { title = buf.trim().to_string(); grab = None; }
            if grab == Some("creator") && name == "creator" { author = buf.trim().to_string(); grab = None; }
        }
    });
    let href_of = |id: &str| manifest.iter().find(|m| m.0 == id).map(|m| resolve(&base, &m.1));
    let spine = spine_ids.iter().filter_map(|id| href_of(id)).collect();
    let toc_ncx = toc_id.as_deref().and_then(href_of)
        .or_else(|| manifest.iter().find(|m| m.2 == "application/x-dtbncx+xml").map(|m| resolve(&base, &m.1)));
    let toc_nav = manifest.iter().find(|m| m.3.split_whitespace().any(|p| p == "nav")).map(|m| resolve(&base, &m.1));
    Some(EpubMeta { title, author, spine, toc_ncx, toc_nav, zip })
}

fn toc_from_nav(src: &str, base: &str, spine: &[String]) -> Vec<TocEntry> {
    let mut out = Vec::new();
    let mut in_toc = 0usize; // nav nesting depth inside the toc nav
    let mut ol = 0usize;
    let mut link: Option<(String, String)> = None;
    walk(src, |ev| match ev {
        Ev::Start { name, attrs, empty } => {
            if name == "nav" && !empty {
                if in_toc > 0 { in_toc += 1; }
                else if attr(attrs, "type").map_or(false, |t| t.split_whitespace().any(|x| x == "toc")) { in_toc = 1; }
            } else if in_toc > 0 && name == "ol" && !empty { ol += 1; }
            else if in_toc > 0 && name == "a" && !empty { link = Some((attr(attrs, "href").unwrap_or_default(), String::new())); }
        }
        Ev::End(name) => {
            if name == "nav" && in_toc > 0 { in_toc -= 1; }
            else if in_toc > 0 && name == "ol" { ol = ol.saturating_sub(1); }
            else if name == "a" {
                if let Some((href, label)) = link.take() {
                    let target = resolve(base, &href);
                    if let Some(ch) = spine.iter().position(|s| *s == target) {
                        let frag = href.split_once('#').map_or("", |f| f.1).to_string();
                        out.push(TocEntry { depth: ol.saturating_sub(1), label: label.trim().to_string(), chapter: ch, blk: 0, frag });
                    }
                }
            }
        }
        Ev::Text(t) => if let Some((_, l)) = link.as_mut() { squash(&entities(t), l) },
    });
    out
}

fn toc_from_ncx(src: &str, base: &str, spine: &[String]) -> Vec<TocEntry> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_text = false;
    let mut label = String::new();
    walk(src, |ev| match ev {
        Ev::Start { name, attrs, empty } => match name.as_str() {
            "navpoint" if !empty => { depth += 1; label.clear(); }
            "text" if !empty => in_text = true,
            "content" => {
                let src = attr(attrs, "src").unwrap_or_default();
                let target = resolve(base, &src);
                if let Some(ch) = spine.iter().position(|s| *s == target) {
                    let frag = src.split_once('#').map_or("", |f| f.1).to_string();
                    out.push(TocEntry { depth: depth.saturating_sub(1), label: label.trim().to_string(), chapter: ch, blk: 0, frag });
                }
                label.clear();
            }
            _ => {}
        },
        Ev::End(name) => match name.as_str() {
            "navpoint" => depth = depth.saturating_sub(1),
            "text" => in_text = false,
            _ => {}
        },
        Ev::Text(t) => if in_text { squash(&entities(t), &mut label) },
    });
    out
}

pub fn load_epub(path: &Path) -> Option<Doc> {
    let m = epub_meta(path)?;
    let mut ids = Vec::new();
    let mut chapters: Vec<Chapter> = m.spine.iter().map(|h| {
        let (mut paras, i) = m.zip.read_str(h).map(|s| xhtml_paras(&s)).unwrap_or_default();
        if paras.is_empty() { paras.push(Para { text: "(this part has no text)".into(), heading: false }); }
        ids.push(i);
        Chapter { paras, title: None }
    }).collect();
    if chapters.is_empty() { return None; }
    let mut toc = Vec::new();
    if let Some(nav) = &m.toc_nav {
        if let Some(s) = m.zip.read_str(nav) { toc = toc_from_nav(&s, dir_of(nav), &m.spine); }
    }
    if toc.is_empty() {
        if let Some(ncx) = &m.toc_ncx {
            if let Some(s) = m.zip.read_str(ncx) { toc = toc_from_ncx(&s, dir_of(ncx), &m.spine); }
        }
    }
    toc.retain(|e| !e.label.is_empty());
    for e in toc.iter_mut() {
        // a #fragment points at the paragraph its id is in
        if let Some(&(_, b)) = ids[e.chapter].iter().find(|(id, _)| *id == e.frag) {
            e.blk = b.min(chapters[e.chapter].paras.len() - 1);
        }
        if chapters[e.chapter].title.is_none() { chapters[e.chapter].title = Some(e.label.clone()); }
    }
    let title = if m.title.is_empty() { files::base_name(path) } else { m.title };
    Some(Doc { title, chapters, toc })
}

pub fn load_note(path: &Path) -> Option<Doc> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let md = path.extension().map_or(false, |e| e.eq_ignore_ascii_case("md"));
    let (mut paras, toc) = note_paras(&text, md);
    if paras.is_empty() { paras.push(Para { text: "(empty file)".into(), heading: false }); }
    Some(Doc { title: files::base_name(path), chapters: vec![Chapter { paras, title: None }], toc })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paragraphs() {
        let (p, _) = xhtml_paras("<html><head><title>x</title><style>p{}</style></head><body><h1>One <i>Two</i></h1>\
            <p>Hello&nbsp;&amp;\n  world<br/>again</p><div><p></p><img src='a'/></div><script>no</script>tail</body></html>");
        let t: Vec<_> = p.iter().map(|p| (p.text.as_str(), p.heading)).collect();
        assert_eq!(t, vec![("One Two", true), ("Hello & world", false), ("again", false), ("tail", false)]);
        let (n, _) = note_paras("# Title\nline one\nline two\n\n- a\n- b\n1. c\nmore", true);
        let t: Vec<_> = n.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(t, vec!["Title", "line one line two", "• a", "• b", "1. c more"]);
        assert_eq!(resolve("OEBPS/", "../Text/a%20b.xhtml#x"), "Text/a b.xhtml");
    }
}
