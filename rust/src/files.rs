//! The root of the OS is a folder of files; the UI filters them by type.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind { Vcf, Ics, Csv, Md, Txt, Mkv, Flac, Ffv1, Epub, Picture }

#[derive(Default)]
pub struct Files {
    pub vcf: Vec<PathBuf>, pub ics: Vec<PathBuf>, pub csv: Vec<PathBuf>, pub md: Vec<PathBuf>,
    pub txt: Vec<PathBuf>, pub mkv: Vec<PathBuf>, pub flac: Vec<PathBuf>, pub ffv1: Vec<PathBuf>,
    pub epub: Vec<PathBuf>, pub pictures: Vec<PathBuf>,
}

pub fn kind_of(p: &Path) -> Option<Kind> {
    let e = p.extension()?.to_str()?.to_ascii_lowercase();
    Some(match e.as_str() {
        "vcf" => Kind::Vcf, "ics" => Kind::Ics, "csv" => Kind::Csv, "md" => Kind::Md,
        "txt" => Kind::Txt, "mkv" => Kind::Mkv, "flac" => Kind::Flac, "ffv1" => Kind::Ffv1,
        "epub" => Kind::Epub,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" => Kind::Picture,
        _ => return None,
    })
}

impl Files {
    /// Every file under the folder, skipping files whose name starts with a dot (._junk, .DS_Store).
    pub fn scan(root: &Path) -> Files {
        let mut f = Files::default();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !(ft.is_file() || (ft.is_symlink() && p.is_file())) { continue; }
                if e.file_name().to_string_lossy().starts_with('.') { continue; }
                let v = match kind_of(&p) {
                    Some(Kind::Vcf) => &mut f.vcf, Some(Kind::Ics) => &mut f.ics, Some(Kind::Csv) => &mut f.csv,
                    Some(Kind::Md) => &mut f.md, Some(Kind::Txt) => &mut f.txt, Some(Kind::Mkv) => &mut f.mkv,
                    Some(Kind::Flac) => &mut f.flac, Some(Kind::Ffv1) => &mut f.ffv1,
                    Some(Kind::Epub) => &mut f.epub, Some(Kind::Picture) => &mut f.pictures,
                    None => continue,
                };
                v.push(p);
            }
        }
        f
    }
}

pub fn base_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The name without its extension, for list rows.
pub fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn size_text(n: u64) -> String {
    if n < 1024 { format!("{} B", n) }
    else if n < 1024 * 1024 { format!("{} KB", (n + 512) / 1024) }
    else { format!("{}.{} MB", n / 1048576, (n % 1048576) * 10 / 1048576) }
}
