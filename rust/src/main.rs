//! Sant OS, Rust version. Usage: sant_os [folder] | --contacts [folder] | --selftest | --version
mod app; mod cal; mod doc; mod files; mod image; mod markup; mod places; mod term; mod text; mod vcf; mod zip;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a1 = args.first().map(String::as_str).unwrap_or("");
    if a1 == "--version" || a1 == "-v" {
        println!("Sant OS {} (Rust: day and month views, People, Things, EPUB reader, focus mode, pictures)", app::VERSION);
        return;
    }
    let root_arg = match a1 { "--contacts" => args.get(1).cloned(), "--selftest" => None, _ => args.first().cloned() }
        .filter(|s| !s.is_empty()).or_else(|| std::env::var("SANT_ROOT").ok().filter(|s| !s.is_empty()));
    // The folder: the one asked for, else "sample" or "sample-files" next to the program, else ~/sant-files.
    let (mut root, mut err) = (None, String::new());
    if let Some(want) = root_arg {
        if std::path::Path::new(&want).is_dir() { root = std::path::absolute(&want).ok(); } else { err = format!("Folder not found: {}", want); }
    } else {
        let here = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        root = [here.join("sample"), here.join("sample-files"), home.join("sant-files")].into_iter().find(|p| p.is_dir());
    }
    let f = root.as_deref().map(files::Files::scan).unwrap_or_default();
    let people = vcf::load(&f.vcf);
    match a1 {
        "--selftest" => {
            let (d, _, _) = cal::now_local();
            let (y, m, dd) = cal::civil_from_days(d);
            println!("script computes:  {:04}-{:02}-{:02}\nweekday (Mon=1):  {}", y, m, dd, cal::weekday_mon0(d) + 1);
        }
        "--contacts" => {
            let dir = root.as_ref().map(|p| p.display().to_string()).unwrap_or("none".into());
            println!("folder: {}{}", dir, if err.is_empty() { String::new() } else { format!(" ({})", err) });
            println!("files:  vcf {}, ics {}, csv {}, md {}, txt {}, mkv {}, flac {}, ffv1 {}", f.vcf.len(), f.ics.len(),
                f.csv.len(), f.md.len(), f.txt.len(), f.mkv.len(), f.flac.len(), f.ffv1.len());
            println!("contacts: {}", people.len());
            for p in &people {
                println!("== {} | {} | {}", p.name, p.sub, p.src);
                for x in &p.fields { println!("   {} | {} | {}", x.kind, x.label, x.value.replace(vcf::RS, " / ")); }
            }
        }
        _ => app::App::new(root, err, f, people).run(),
    }
}
