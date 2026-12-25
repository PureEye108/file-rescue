//! Command line version of File Rescue (also used by the automatic tests).
use rescue_core::model::*;
use rescue_core::scan::{scan, Progress, ScanOptions};
use rescue_core::source::{FileSource, Src, SubSource};
use rescue_core::util::*;
use rescue_core::{imaging, parts, platform, recover};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn usage() -> ! {
    eprintln!("File Rescue {} - command line\n\n\
  file-rescue-cli drives\n\
  file-rescue-cli parts   <source>\n\
  file-rescue-cli scan    <source> [--part N | --offset BYTES] [--deep] [--all-space] [--list out.tsv]\n\
  file-rescue-cli recover <source> <folder> [--part N | --offset BYTES] [--deep] [--all-space] [--existing] [--flat] [--only good|content|index]\n\
  file-rescue-cli image   <source> <file.img>\n\n\
<source>: a drive such as \\\\.\\E:  or \\\\.\\PhysicalDrive1, or an image file.\n\
The source is only ever read. Recovered files must go to a different drive.", rescue_core::VERSION);
    std::process::exit(2)
}

fn open(args: &[String]) -> (Src, String) {
    let path = args.first().cloned().unwrap_or_else(|| usage());
    let fs = match FileSource::open(&path) { Ok(f) => f, Err(e) => { eprintln!("Cannot open {}: {}", path, e); std::process::exit(1) } };
    let mut src: Src = Arc::new(fs);
    let val = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if let Some(n) = val("--part").and_then(|v| v.parse::<usize>().ok()) {
        let ps = parts::probe(&*src);
        match ps.get(n) { Some(p) => src = Arc::new(SubSource::new(src.clone(), p.start, p.len)), None => { eprintln!("No partition {}", n); std::process::exit(1) } }
    } else if let Some(o) = val("--offset").and_then(|v| v.parse::<u64>().ok()) {
        let len = src.size().saturating_sub(o);
        src = Arc::new(SubSource::new(src.clone(), o, len));
    }
    (src, path)
}

fn chance(c: Chance) -> &'static str { match c { Chance::Good => "good", Chance::Partial => "partial", Chance::Poor => "poor", Chance::Unknown => "unknown" } }
fn origin(o: Origin) -> &'static str { match o { Origin::FileSystem => "index", Origin::LostIndex => "old-index", Origin::Content => "content" } }

fn do_scan(args: &[String]) -> (Src, String, rescue_core::scan::ScanResult) {
    let (src, path) = open(args);
    let opts = ScanOptions { deep: args.iter().any(|a| a == "--deep"), skip_used: !args.iter().any(|a| a == "--all-space"), check_content: true };
    let prog = Progress::new();
    let p2 = prog.clone();
    let quiet = args.iter().any(|a| a == "--quiet");
    let t = std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            let st = p2.stage.load(Ordering::Relaxed);
            if st == rescue_core::scan::STAGE_DONE { break; }
            if quiet { continue; }
            let (d, t) = (p2.done.load(Ordering::Relaxed), p2.total.load(Ordering::Relaxed));
            if st == rescue_core::scan::STAGE_SURFACE && t > 0 { eprint!("\r  surface {:5.1}%  found {}   ", d as f64 * 100.0 / t as f64, p2.found.load(Ordering::Relaxed)); }
        }
    });
    let res = scan(src.clone(), &opts, &prog);
    let _ = t.join();
    eprintln!();
    (src, path, res)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { usage() };
    let rest = &args[1..];
    match cmd.as_str() {
        "drives" => {
            if !platform::is_admin() { eprintln!("Note: not running as administrator; drives may not open."); }
            for d in platform::list_drives() {
                println!("{:<22} {:>9}  {:<6} {:<18} {} {}{}{}", d.open_path, fmt_size(d.total), d.fs, d.label, d.mount, d.model,
                    match d.ssd { Some(true) => "  [SSD]", Some(false) => "  [HDD]", None => "" }, if d.removable || d.usb { "  [removable]" } else { "" });
            }
        }
        "parts" => {
            let (src, _) = open(rest);
            println!("size {}", fmt_size(src.size()));
            for p in parts::probe(&*src) { println!("{}  start {}  size {}  {}  {}", p.index, p.start, fmt_size(p.len), p.fs.name(), p.label); }
        }
        "scan" => {
            let (_, _, res) = do_scan(rest);
            let del = res.entries.iter().filter(|e| e.deleted).count();
            println!("file system: {}  label: {:?}  cluster: {}  backup boot used: {}", res.fs.name(), res.label, res.cluster_size, res.used_backup_boot);
            println!("entries: {}  deleted/lost: {}  unreadable bytes: {}", res.entries.len(), del, res.bad_bytes);
            for (o, k, n) in &res.lost_volumes { println!("old volume at byte {} ({}): {} files", o, k.name(), n); }
            if let Some(out) = rest.iter().position(|a| a == "--list").and_then(|i| rest.get(i + 1)) {
                let mut s = String::from("deleted\torigin\tchance\tnotes\tsize\tmodified\tpath\n");
                for e in &res.entries {
                    s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", e.deleted as u8, origin(e.origin), chance(e.chance), e.notes, e.size, fmt_time(e.modified), e.full_path()));
                }
                std::fs::write(out, s).expect("write list");
            }
        }
        "recover" => {
            let dest = rest.get(1).cloned().unwrap_or_else(|| usage());
            if let Some(p) = rest.first() {
                if let Err(u) = platform::check_destination(p, Path::new(&dest)) {
                    println!("Refused: the folder is on the drive that is being rescued ({:?}). Choose a folder on another drive.", u);
                    std::process::exit(3);
                }
            }
            let (src, _path, res) = do_scan(rest);
            let existing = rest.iter().any(|a| a == "--existing");
            let only = rest.iter().position(|a| a == "--only").and_then(|i| rest.get(i + 1)).cloned();
            let pick: Vec<&Entry> = res.entries.iter().filter(|e| (existing || e.deleted) && e.size > 0).filter(|e| match only.as_deref() {
                Some("good") => e.chance == Chance::Good,
                Some("content") => e.origin == Origin::Content,
                Some("index") => e.origin != Origin::Content,
                _ => true,
            }).collect();
            println!("recovering {} files", pick.len());
            let prog = Progress::new();
            let rep = recover::recover(&*src, &pick, Path::new(&dest), !rest.iter().any(|a| a == "--flat"), &prog);
            println!("saved: {}  with unreadable parts: {}  failed: {}  bytes: {}", rep.ok, rep.with_errors, rep.failed, rep.bytes);
        }
        "image" => {
            let dest = rest.get(1).cloned().unwrap_or_else(|| usage());
            let (src, path) = open(rest);
            if let Err(u) = platform::check_destination(&path, Path::new(&dest)) {
                eprintln!("Refused: the image file would be on the drive that is being copied ({:?}).", u);
                std::process::exit(3);
            }
            let prog = Progress::new();
            match imaging::make_image(&*src, Path::new(&dest), &prog) {
                Ok(r) => println!("copied {} bytes, unreadable {} bytes in {} places", r.bytes, r.bad_bytes, r.bad_ranges.len()),
                Err(e) => { eprintln!("Copy failed: {}", e); std::process::exit(1) }
            }
        }
        _ => usage(),
    }
}
