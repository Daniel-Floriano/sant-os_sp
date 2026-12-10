//! Where you are in each book: $SANT_ROOT/.sant_os/places, one line per book,
//! "<path relative to SANT_ROOT>\t<chapter>\t<paragraph>\t<wpm>". Shared with the C version.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub chapter: usize,
    pub para: usize,
    pub wpm: u32,
}

pub struct Places {
    file: Option<PathBuf>,
    root: PathBuf,
    rows: Vec<(String, Place)>,
}

impl Places {
    pub fn load(root: Option<&Path>) -> Places {
        let root = root.map(Path::to_path_buf).unwrap_or_default();
        let file = if root.as_os_str().is_empty() { None } else { Some(root.join(".sant_os").join("places")) };
        let mut rows = Vec::new();
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            for line in text.lines() {
                let f: Vec<&str> = line.split('\t').collect();
                if f.len() < 3 { continue; }
                let (Ok(c), Ok(p)) = (f[1].parse(), f[2].parse()) else { continue };
                let wpm = f.get(3).and_then(|w| w.parse().ok()).filter(|w| (50..=1500).contains(w)).unwrap_or(250);
                rows.push((f[0].to_string(), Place { chapter: c, para: p, wpm }));
            }
        }
        Places { file, root, rows }
    }

    fn key(&self, book: &Path) -> String {
        book.strip_prefix(&self.root).unwrap_or(book).to_string_lossy().into_owned()
    }

    pub fn get(&self, book: &Path) -> Option<Place> {
        let k = self.key(book);
        self.rows.iter().find(|r| r.0 == k).map(|r| r.1)
    }

    /// Remember a place and write the file (to a temporary name first, then renamed over the old one).
    pub fn set(&mut self, book: &Path, p: Place) {
        let k = self.key(book);
        match self.rows.iter_mut().find(|r| r.0 == k) {
            Some(r) if r.1 == p => return,
            Some(r) => r.1 = p,
            None => self.rows.push((k, p)),
        }
        let Some(file) = &self.file else { return };
        let mut text = String::new();
        for (k, p) in &self.rows {
            text.push_str(&format!("{}\t{}\t{}\t{}\n", k, p.chapter, p.para, p.wpm));
        }
        if let Some(dir) = file.parent() { let _ = std::fs::create_dir_all(dir); }
        let tmp = file.with_extension("new");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, file);
        }
    }
}
