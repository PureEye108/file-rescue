//! Read-only access to drives and image files.
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::sync::{Arc, Mutex};

pub trait Source: Send + Sync {
    fn size(&self) -> u64;
    /// Fill the whole buffer from `offset`, or fail.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
}
pub type Src = Arc<dyn Source>;

/// A drive, a volume or an image file. Opened read-only; there is no write path at all.
pub struct FileSource { file: File, size: u64, align: u64 }

impl FileSource {
    pub fn open(path: &str) -> io::Result<FileSource> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let is_dev = path.starts_with(r"\\.\");
            let file = std::fs::OpenOptions::new().read(true).share_mode(7).open(path)?;
            if is_dev {
                crate::platform::win::allow_extended_io(&file);
                return match crate::platform::win::device_size(&file) {
                    Ok((size, sector)) if size > 0 => Ok(FileSource { file, size, align: sector.max(512) as u64 }),
                    // some card readers and USB adapters do not tell their size: measure it by reading
                    other => {
                        let mut f = FileSource { file, size: 0, align: 512 };
                        for align in [512u64, 4096] {
                            f.align = align;
                            f.size = probe_size(&|off| { let mut b = AlignedBuf::new(align as usize); f.pread(off, b.get()).is_ok() }, align);
                            if f.size > 0 { return Ok(f); }
                        }
                        Err(other.err().unwrap_or_else(|| io::Error::new(io::ErrorKind::Other, "the drive has no readable data (empty card reader?)")))
                    }
                };
            }
            let size = file.metadata()?.len();
            Ok(FileSource { file, size, align: 1 })
        }
        #[cfg(not(windows))]
        {
            use std::io::{Seek, SeekFrom};
            let mut file = std::fs::OpenOptions::new().read(true).open(path)?;
            #[cfg(target_os = "macos")]
            if path.starts_with("/dev/") {
                let (size, sector) = crate::platform::nix::device_size(&file)?;
                return Ok(FileSource { file, size, align: sector as u64 });
            }
            let size = file.seek(SeekFrom::End(0))?;
            Ok(FileSource { file, size, align: 1 })
        }
    }

    fn pread(&self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            #[cfg(windows)]
            let n = { use std::os::windows::fs::FileExt; self.file.seek_read(buf, offset)? };
            #[cfg(not(windows))]
            let n = { use std::os::unix::fs::FileExt; self.file.read_at(buf, offset)? };
            if n == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "end of drive")); }
            offset += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }
}

impl Source for FileSource {
    fn size(&self) -> u64 { self.size }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if buf.is_empty() { return Ok(()); }
        if offset.checked_add(buf.len() as u64).map_or(true, |e| e > self.size) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past end"));
        }
        if self.align <= 1 { return self.pread(offset, buf); }
        let a = self.align;
        let start = offset / a * a;
        let end = (offset + buf.len() as u64).div_ceil(a) * a;
        if start == offset && end == offset + buf.len() as u64 && (buf.as_ptr() as usize) % 4096 == 0 {
            return self.pread(offset, buf);
        }
        // device reads must be whole sectors: read into an aligned scratch buffer
        let len = (end - start) as usize;
        let mut raw = vec![0u8; len + 4096];
        let shift = (4096 - (raw.as_ptr() as usize % 4096)) % 4096;
        self.pread(start, &mut raw[shift..shift + len])?;
        let o = shift + (offset - start) as usize;
        buf.copy_from_slice(&raw[o..o + buf.len()]);
        Ok(())
    }
}

/// A buffer that starts at a 4096-byte boundary (needed for direct drive reads).
#[allow(dead_code)]
struct AlignedBuf { raw: Vec<u8>, shift: usize, len: usize }
#[allow(dead_code)]
impl AlignedBuf {
    fn new(len: usize) -> AlignedBuf {
        let raw = vec![0u8; len + 4096];
        let shift = (4096 - (raw.as_ptr() as usize % 4096)) % 4096;
        AlignedBuf { raw, shift, len }
    }
    fn get(&mut self) -> &mut [u8] { &mut self.raw[self.shift..self.shift + self.len] }
}

/// Find the end of a drive that does not report its size. `readable(offset)` tries one sector.
pub fn probe_size(readable: &dyn Fn(u64) -> bool, sector: u64) -> u64 {
    // a few tries per point: one bad spot must not look like the end of the drive
    let ok = |s: u64| (0..8u64).any(|k| readable((s + k * 257) * sector)) || (1..8u64).any(|k| s >= k * 64 && readable((s - k * 64) * sector) && readable((s + k) * sector));
    if !ok(0) { return 0; }
    let mut hi = 2048u64;
    while ok(hi) { hi *= 2; if hi > (1u64 << 60) / sector { return 0; } }
    let mut lo = hi / 2;
    if hi == 2048 { lo = 0; }
    while hi - lo > 4096 { let mid = lo + (hi - lo) / 2; if ok(mid) { lo = mid; } else { hi = mid; } }
    // exact end: last sector that can be read in the final stretch
    let mut s = hi + 8 * 257;
    loop {
        if readable(s * sector) { return (s + 1) * sector; }
        if s == 0 { return 0; }
        s -= 1;
    }
}

/// A window (partition) inside another source.
pub struct SubSource { inner: Src, start: u64, len: u64 }
impl SubSource {
    pub fn new(inner: Src, start: u64, len: u64) -> SubSource {
        let len = len.min(inner.size().saturating_sub(start));
        SubSource { inner, start, len }
    }
}
impl Source for SubSource {
    fn size(&self) -> u64 { self.len }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if offset.checked_add(buf.len() as u64).map_or(true, |e| e > self.len) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past end"));
        }
        self.inner.read_at(self.start + offset, buf)
    }
}

const BLK: u64 = 64 * 1024;
const MAX_BLOCKS: usize = 1024; // 64 MB

/// Small block cache for the many little reads of the file-system parsers.
pub struct CachedSource { inner: Src, cache: Mutex<HashMap<u64, Arc<Vec<u8>>>> }
impl CachedSource {
    pub fn new(inner: Src) -> CachedSource { CachedSource { inner, cache: Mutex::new(HashMap::new()) } }
    fn block(&self, idx: u64) -> io::Result<Arc<Vec<u8>>> {
        if let Some(b) = self.cache.lock().unwrap().get(&idx) { return Ok(b.clone()); }
        let off = idx * BLK;
        let len = BLK.min(self.inner.size() - off) as usize;
        let mut v = vec![0u8; len];
        self.inner.read_at(off, &mut v)?;
        let a = Arc::new(v);
        let mut c = self.cache.lock().unwrap();
        if c.len() >= MAX_BLOCKS { c.clear(); }
        c.insert(idx, a.clone());
        Ok(a)
    }
}
impl Source for CachedSource {
    fn size(&self) -> u64 { self.inner.size() }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if buf.len() as u64 >= 4 * BLK { return self.inner.read_at(offset, buf); }
        if offset.checked_add(buf.len() as u64).map_or(true, |e| e > self.inner.size()) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past end"));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let p = offset + done as u64;
            let b = self.block(p / BLK)?;
            let o = (p % BLK) as usize;
            let n = (b.len() - o).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&b[o..o + n]);
            done += n;
        }
        Ok(())
    }
}

/// Read as much as possible; unreadable parts become zeros. Returns the number of bad bytes.
pub fn read_lossy(src: &dyn Source, offset: u64, buf: &mut [u8]) -> u64 {
    if buf.is_empty() { return 0; }
    let size = src.size();
    if offset >= size { for b in buf.iter_mut() { *b = 0; } return buf.len() as u64; }
    let avail = ((size - offset) as usize).min(buf.len());
    let mut bad = (buf.len() - avail) as u64;
    for b in &mut buf[avail..] { *b = 0; }
    let buf = &mut buf[..avail];
    if src.read_at(offset, buf).is_ok() { return bad; }
    // split into smaller pieces down to one sector
    fn rec(src: &dyn Source, offset: u64, buf: &mut [u8], bad: &mut u64) {
        if src.read_at(offset, buf).is_ok() { return; }
        if buf.len() <= 512 { for b in buf.iter_mut() { *b = 0; } *bad += buf.len() as u64; return; }
        let piece = if buf.len() > 65536 { 65536 } else if buf.len() > 4096 { 4096 } else { 512 };
        let mut o = 0usize;
        while o < buf.len() {
            let n = piece.min(buf.len() - o);
            rec(src, offset + o as u64, &mut buf[o..o + n], bad);
            o += n;
        }
    }
    rec(src, offset, buf, &mut bad);
    bad
}

/// Convenience: read `len` bytes, None on any error or if out of range.
pub fn get(src: &dyn Source, offset: u64, len: usize) -> Option<Vec<u8>> {
    if offset.checked_add(len as u64)? > src.size() { return None; }
    let mut v = vec![0u8; len];
    src.read_at(offset, &mut v).ok()?;
    Some(v)
}

/// Bytes in memory, as a source (used for previews).
pub struct MemSource(pub Vec<u8>);
impl Source for MemSource {
    fn size(&self) -> u64 { self.0.len() as u64 }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let o = offset as usize;
        if o.checked_add(buf.len()).map_or(true, |e| e > self.0.len()) { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "read past end")); }
        buf.copy_from_slice(&self.0[o..o + buf.len()]);
        Ok(())
    }
}
