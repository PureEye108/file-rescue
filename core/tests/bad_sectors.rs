use rescue_core::imaging::make_image;
use rescue_core::scan::Progress;
use rescue_core::source::{read_lossy, Source};
use std::io;

/// A drive with unreadable spots.
struct Flaky { data: Vec<u8>, bad: Vec<(u64, u64)> }
impl Source for Flaky {
    fn size(&self) -> u64 { self.data.len() as u64 }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = off + buf.len() as u64;
        if end > self.size() { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")); }
        if self.bad.iter().any(|&(a, b)| off < b && end > a) { return Err(io::Error::new(io::ErrorKind::Other, "bad sector")); }
        buf.copy_from_slice(&self.data[off as usize..end as usize]);
        Ok(())
    }
}

fn drive() -> Flaky {
    let mut data = vec![0u8; 5 * 1024 * 1024 + 512 * 3];
    let mut x = 12345u32;
    for b in data.iter_mut() { x = x.wrapping_mul(1664525).wrapping_add(1013904223); *b = (x >> 24) as u8 | 1; }
    Flaky { data, bad: vec![(512 * 100, 512 * 101), (2 * 1024 * 1024 + 4096, 2 * 1024 * 1024 + 4096 + 1024)] }
}

#[test]
fn lossy_read_loses_only_the_bad_sectors() {
    let d = drive();
    let mut buf = vec![0u8; d.data.len()];
    let bad = read_lossy(&d, 0, &mut buf);
    assert_eq!(bad, 512 + 1024);
    for (i, (&a, &b)) in buf.iter().zip(d.data.iter()).enumerate() {
        let in_bad = d.bad.iter().any(|&(s, e)| (i as u64) >= s && (i as u64) < e);
        if in_bad { assert_eq!(a, 0); } else { assert_eq!(a, b, "byte {}", i); }
    }
}

#[test]
fn drive_copy_keeps_everything_readable_and_can_continue() {
    let d = drive();
    let dir = std::env::temp_dir().join(format!("fr-img-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("copy.img");
    // first run is stopped at once, second run finishes
    let p = Progress::new();
    p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let r = make_image(&d, &dest, &p).unwrap();
    assert!(r.cancelled);
    let p = Progress::new();
    let r = make_image(&d, &dest, &p).unwrap();
    assert!(!r.cancelled);
    assert_eq!(r.bad_bytes, 512 + 1024);
    let img = std::fs::read(&dest).unwrap();
    assert_eq!(img.len(), d.data.len());
    for (i, (&a, &b)) in img.iter().zip(d.data.iter()).enumerate() {
        let in_bad = d.bad.iter().any(|&(s, e)| (i as u64) >= s && (i as u64) < e);
        if in_bad { assert_eq!(a, 0); } else { assert_eq!(a, b, "byte {}", i); }
    }
    assert!(dir.join("copy.bad-sectors.txt").exists());
    let _ = std::fs::remove_file(&dest);
    let _ = std::fs::remove_file(dir.join("copy.bad-sectors.txt"));
}
