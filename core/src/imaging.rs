//! Drive copy: save a whole drive into one image file, skipping over bad spots and coming back to them.
use crate::scan::Progress;
use crate::source::Source;
use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

pub struct ImageReport { pub bytes: u64, pub bad_bytes: u64, pub bad_ranges: Vec<(u64, u64)>, pub cancelled: bool, pub resumed_from: u64 }

const BLOCK: usize = 1 << 20;

pub fn make_image(src: &dyn Source, dest: &Path, prog: &Progress) -> io::Result<ImageReport> {
    let size = src.size();
    let side = dest.with_extension("rescue-progress");
    let mut start = 0u64;
    let mut bad_blocks: Vec<u64> = Vec::new();
    if let (Ok(meta), Ok(txt)) = (fs::metadata(dest), fs::read_to_string(&side)) {
        // continue an earlier copy
        let mut lines = txt.lines();
        if let (Some(total), Some(pos)) = (lines.next().and_then(|l| l.parse::<u64>().ok()), lines.next().and_then(|l| l.parse::<u64>().ok())) {
            if total == size && pos <= meta.len() && pos % BLOCK as u64 == 0 {
                start = pos;
                bad_blocks = lines.filter_map(|l| l.parse().ok()).collect();
            }
        }
    }
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(start == 0).open(dest)?;
    f.seek(SeekFrom::Start(start))?;
    prog.total.store(size, Ordering::Relaxed);
    prog.done.store(start, Ordering::Relaxed);
    let save = |pos: u64, bad: &[u64]| {
        let mut s = format!("{}\n{}\n", size, pos);
        for b in bad { s.push_str(&format!("{}\n", b)); }
        let _ = fs::write(&side, s);
    };
    let mut buf = vec![0u8; BLOCK];
    let mut pos = start;
    let mut cancelled = false;
    let mut since_save = 0u64;
    // pass 1: big steps; a block that fails is left as zeros for now
    while pos < size {
        if prog.cancelled() { cancelled = true; break; }
        let n = ((size - pos) as usize).min(BLOCK);
        if src.read_at(pos, &mut buf[..n]).is_err() {
            for b in &mut buf[..n] { *b = 0; }
            bad_blocks.push(pos);
        }
        f.write_all(&buf[..n])?;
        pos += n as u64;
        since_save += n as u64;
        prog.done.store(pos, Ordering::Relaxed);
        if since_save >= (256 << 20) { since_save = 0; f.flush()?; save(pos, &bad_blocks); }
    }
    f.flush()?;
    if cancelled { save(pos / BLOCK as u64 * BLOCK as u64, &bad_blocks); return Ok(ImageReport { bytes: pos, bad_bytes: 0, bad_ranges: Vec::new(), cancelled: true, resumed_from: start }); }
    // pass 2: go back to the failed blocks, sector by sector
    let mut bad_ranges: Vec<(u64, u64)> = Vec::new();
    let mut bad_bytes = 0u64;
    for &b in &bad_blocks {
        if prog.cancelled() { cancelled = true; break; }
        let n = ((size - b) as usize).min(BLOCK);
        let mut o = 0usize;
        while o < n {
            let k = 4096.min(n - o);
            let at = b + o as u64;
            if src.read_at(at, &mut buf[..k]).is_ok() {
                f.seek(SeekFrom::Start(at))?; f.write_all(&buf[..k])?;
            } else {
                let mut s = 0usize;
                while s < k {
                    let m = 512.min(k - s);
                    if src.read_at(at + s as u64, &mut buf[..m]).is_ok() { f.seek(SeekFrom::Start(at + s as u64))?; f.write_all(&buf[..m])?; }
                    else {
                        bad_bytes += m as u64;
                        prog.bad_bytes.fetch_add(m as u64, Ordering::Relaxed);
                        match bad_ranges.last_mut() { Some(r) if r.1 == at + s as u64 => r.1 += m as u64, _ => bad_ranges.push((at + s as u64, at + (s + m) as u64)) }
                    }
                    s += m;
                }
            }
            o += k;
        }
    }
    f.flush()?;
    let _ = f.sync_all();
    crate::platform::give_to_user(dest);
    if cancelled { save(size, &bad_blocks); } else { let _ = fs::remove_file(&side); }
    if !bad_ranges.is_empty() {
        let mut s = String::from("Unreadable parts of the drive (byte from - byte to). They are zeros in the copy.\r\n");
        for r in &bad_ranges { s.push_str(&format!("{} - {}\r\n", r.0, r.1)); }
        let _ = fs::write(dest.with_extension("bad-sectors.txt"), s);
    }
    Ok(ImageReport { bytes: size, bad_bytes, bad_ranges, cancelled, resumed_from: start })
}
