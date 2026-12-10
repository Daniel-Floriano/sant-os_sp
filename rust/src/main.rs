//! Sant OS, Rust version. Usage: sant_os [folder] | --contacts [folder] | --selftest | --soundtest out.wav [piece] [seconds] | --version
mod app; mod cal; mod doc; mod files; mod image; mod markup; mod places; mod sound; mod sound_data; mod term; mod text; mod vcf; mod zip;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a1 = args.first().map(String::as_str).unwrap_or("");
    if a1 == "--version" || a1 == "-v" {
        println!("Sant OS {} (Rust: day and month views, People, Things, EPUB reader, focus mode, pictures)", app::VERSION);
        return;
    }
    if a1 == "--soundtest" { // --soundtest out.wav [piece] [seconds]
        let n = |i: usize, d: usize| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
        let path = args.get(1).cloned().unwrap_or_else(|| "sant_os_soundtest.wav".into());
        if let Err(e) = sound::test(&path, n(2, 0), n(3, 30)) { eprintln!("sant_os: {}: {}", path, e); std::process::exit(1); }
        return;
    }
    let root_arg = match a1 { "--contacts" => args.get(1).cloned(), "--selftest" => None, _ => args.first().cloned() }
        .filter(|s| !s.is_empty());
    let (root, err) = files::resolve_root(files::pick_root(root_arg.as_deref()).as_deref());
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
        _ => app::App::new(root_arg, root, err, f, people).run(),
    }
}
