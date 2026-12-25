//! Write recovered files to another drive.
use crate::model::*;
use crate::scan::Progress;
use crate::source::Source;
use crate::util::*;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

#[derive(Clone, Debug)]
pub struct RecRow { pub saved_as: String, pub size: u64, pub bad_bytes: u64, pub error: Option<String> }

#[derive(Default)]
pub struct RecoverReport { pub ok: u64, pub with_errors: u64, pub failed: u64, pub bytes: u64, pub rows: Vec<RecRow>, pub cancelled: bool }

/// Windows: allow paths longer than 260 characters.
pub fn long_path(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let a = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let s = a.to_string_lossy().to_string();
        if s.starts_with(r"\\?\") { return a; }
        if s.starts_with(r"\\") { return PathBuf::from(format!(r"\\?\UNC\{}", &s[2..])); }
        PathBuf::from(format!(r"\\?\{}", s))
    }
    #[cfg(not(windows))]
    { p.to_path_buf() }
}

fn unique(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() { return p; }
    let (stem, ext) = match name.rsplit_once('.') { Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{}", e)), _ => (name.to_string(), String::new()) };
    for i in 2..100_000 {
        let p = dir.join(format!("{} ({}){}", stem, i, ext));
        if !p.exists() { return p; }
    }
    dir.join(name)
}

pub fn recover(src: &dyn Source, entries: &[&Entry], dest: &Path, keep_folders: bool, prog: &Progress) -> RecoverReport {
    let mut rep = RecoverReport::default();
    let dest = long_path(dest);
    prog.total.store(entries.iter().map(|e| e.size).sum(), Ordering::Relaxed);
    prog.done.store(0, Ordering::Relaxed);
    prog.found.store(0, Ordering::Relaxed);
    let mut buf = vec![0u8; 1 << 20];
    for e in entries {
        if prog.cancelled() { rep.cancelled = true; break; }
        let mut dir = dest.clone();
        if keep_folders { for part in e.path.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..") { dir.push(safe_name(part)); } }
        let rel_dir = if keep_folders { e.path.clone() } else { String::new() };
        let result: io::Result<(PathBuf, u64)> = (|| {
            // new folders, outermost first
            let mut made = Vec::new();
            let mut d = dir.as_path();
            while !d.exists() { made.push(d.to_path_buf()); match d.parent() { Some(p) => d = p, None => break } }
            fs::create_dir_all(&dir)?;
            for m in made.iter().rev() { crate::platform::give_to_user(m); }
            let path = unique(&dir, &safe_name(&e.name));
            let mut f = fs::File::create(&path)?;
            let mut rd = EntryReader::new(src, e);
            let mut pos = 0u64;
            let r = (|| -> io::Result<()> {
                while pos < e.size {
                    if prog.cancelled() { return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped")); }
                    let n = rd.read_at(pos, &mut buf)?;
                    if n == 0 { break; }
                    f.write_all(&buf[..n])?;
                    pos += n as u64;
                    prog.done.fetch_add(n as u64, Ordering::Relaxed);
                }
                f.flush()
            })();
            if let Err(err) = r { drop(f); let _ = fs::remove_file(&path); return Err(err); }
            if let Some(t) = e.modified { if t > 0 { let _ = f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(t as u64)); } }
            crate::platform::give_to_user(&path);
            Ok((path, rd.bad_bytes))
        })();
        match result {
            Ok((path, bad)) => {
                let shown = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let saved_as = if rel_dir.is_empty() { shown } else { format!("{}/{}", rel_dir, shown) };
                if bad > 0 { rep.with_errors += 1; prog.bad_bytes.fetch_add(bad, Ordering::Relaxed); } else { rep.ok += 1; }
                rep.bytes += e.size;
                rep.rows.push(RecRow { saved_as, size: e.size, bad_bytes: bad, error: None });
            }
            Err(err) => {
                if err.kind() == io::ErrorKind::Interrupted { rep.cancelled = true; break; }
                rep.failed += 1;
                rep.rows.push(RecRow { saved_as: e.full_path(), size: e.size, bad_bytes: 0, error: Some(err.to_string()) });
            }
        }
        prog.found.fetch_add(1, Ordering::Relaxed);
    }
    // a list of what was saved, readable in Excel
    if !rep.rows.is_empty() {
        let mut s = String::from("\u{FEFF}File,Size (bytes),Unreadable bytes,Problem\r\n");
        for r in &rep.rows {
            s.push_str(&format!("\"{}\",{},{},\"{}\"\r\n", r.saved_as.replace('"', "\"\""), r.size, r.bad_bytes, r.error.clone().unwrap_or_default().replace('"', "'")));
        }
        let p = unique(&dest, "File Rescue report.csv");
        let _ = fs::write(&p, s);
        crate::platform::give_to_user(&p);
    }
    rep
}
