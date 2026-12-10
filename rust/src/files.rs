//! The root of the OS is a folder of files; the UI filters them by type.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind { Vcf, Ics, Csv, Md, Txt, Mkv, Flac, Ffv1, Epub, Picture, Port }

#[derive(Default)]
pub struct Files {
    pub vcf: Vec<PathBuf>, pub ics: Vec<PathBuf>, pub csv: Vec<PathBuf>, pub md: Vec<PathBuf>,
    pub txt: Vec<PathBuf>, pub mkv: Vec<PathBuf>, pub flac: Vec<PathBuf>, pub ffv1: Vec<PathBuf>,
    pub epub: Vec<PathBuf>, pub pictures: Vec<PathBuf>, pub ports: Vec<PathBuf>,
}

pub fn kind_of(p: &Path) -> Option<Kind> {
    let e = p.extension()?.to_str()?.to_ascii_lowercase();
    Some(match e.as_str() {
        "vcf" => Kind::Vcf, "ics" => Kind::Ics, "csv" => Kind::Csv, "md" => Kind::Md,
        "txt" => Kind::Txt, "mkv" => Kind::Mkv, "flac" => Kind::Flac, "ffv1" => Kind::Ffv1,
        "epub" => Kind::Epub, "sh" => Kind::Port,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" => Kind::Picture,
        _ => return None,
    })
}

/// Sorted by file name, ignoring ASCII case, then by path (like strcasecmp in the C version).
pub fn sort_by_name(v: &mut [PathBuf]) {
    v.sort_by(|a, b| base_name(a).to_ascii_lowercase().cmp(&base_name(b).to_ascii_lowercase()).then(a.cmp(b)));
}

impl Files {
    /// Every file under the folder, skipping names that start with a dot (._junk, .DS_Store, .sant_os).
    /// A port's .sh counts only at the top; a port's own folder and PortMaster hold game data, not files.
    pub fn scan(root: &Path) -> Files {
        let mut f = Files::default();
        let mut stack = vec![(root.to_path_buf(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > 12 { continue; }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let entries: Vec<_> = rd.flatten().collect();
            let names: Vec<String> = entries.iter().map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect();
            for e in &entries {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') { continue; }
                let p = e.path();
                if p.is_dir() {
                    let low = name.to_ascii_lowercase();
                    if low != "portmaster" && !names.contains(&format!("{}.sh", low)) && !named_by_port(&entries, &name) {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                if !p.is_file() { continue; }
                let v = match kind_of(&p) {
                    Some(Kind::Vcf) => &mut f.vcf, Some(Kind::Ics) => &mut f.ics, Some(Kind::Csv) => &mut f.csv,
                    Some(Kind::Md) => &mut f.md, Some(Kind::Txt) => &mut f.txt, Some(Kind::Mkv) => &mut f.mkv,
                    Some(Kind::Flac) => &mut f.flac, Some(Kind::Ffv1) => &mut f.ffv1,
                    Some(Kind::Epub) => &mut f.epub, Some(Kind::Picture) => &mut f.pictures,
                    Some(Kind::Port) if depth == 0 => &mut f.ports,
                    _ => continue,
                };
                v.push(p);
            }
        }
        for v in [&mut f.vcf, &mut f.ics, &mut f.csv, &mut f.md, &mut f.txt, &mut f.mkv, &mut f.flac, &mut f.ffv1, &mut f.epub, &mut f.pictures, &mut f.ports] {
            sort_by_name(v);
        }
        f
    }
}

/// Does a .sh beside this folder name it as its game folder? Every port sets
/// GAMEDIR="/$directory/ports/<folder>", and the .sh can have another name than the folder.
fn named_by_port(entries: &[std::fs::DirEntry], name: &str) -> bool {
    entries.iter().filter(|e| {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        n.len() >= 4 && n.ends_with(".sh")
    }).any(|e| {
        let text = std::fs::read(e.path()).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        text.match_indices("ports/").any(|(i, _)| {
            let rest = &text[i + 6..];
            rest.starts_with(name) && !rest[name.len()..].chars().next().map_or(false, |c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
    })
}

fn env(k: &str) -> Option<String> { std::env::var(k).ok().filter(|s| !s.is_empty()) }

fn mounted(dir: &str) -> bool {
    std::fs::read_to_string("/proc/self/mounts").map_or(false, |m| m.lines().any(|l| l.split(' ').nth(1) == Some(dir)))
}

/// Which folder to read: the one asked for, else the files card (SANT_CARD) when it is mounted,
/// else the system card's folder (SANT_HOME); None means SANT_ROOT and then the usual places.
pub fn pick_root(arg: Option<&str>) -> Option<String> {
    if let Some(a) = arg { return Some(a.into()); }
    if let Some(c) = env("SANT_CARD").filter(|c| mounted(c)) { return Some(c); }
    env("SANT_HOME")
}

/// The folder (made absolute, links resolved) or why there is none.
pub fn resolve_root(want: Option<&str>) -> (Option<PathBuf>, String) {
    let want = want.map(String::from).or_else(|| env("SANT_ROOT"));
    if let Some(w) = want {
        // asked for a folder: use exactly that one
        return match std::fs::canonicalize(&w).ok().filter(|p| p.is_dir()) {
            Some(p) => (Some(p), String::new()),
            None => (None, format!("Folder not found: {}", w)),
        };
    }
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    let home = PathBuf::from(env("HOME").unwrap_or_default());
    let root = [here.join("sample"), here.join("sample-files"), home.join("sant-files")].into_iter()
        .find(|p| p.is_dir()).and_then(|p| std::fs::canonicalize(p).ok());
    (root, String::new())
}

pub fn base_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

