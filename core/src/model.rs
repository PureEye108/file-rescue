use crate::lznt1;
use crate::source::Source;
use std::io;

pub const SPARSE: u64 = u64::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Origin {
    /// Listed by the drive's own index (file table).
    FileSystem,
    /// Found in an old index left on the drive (for example after a format).
    LostIndex,
    /// Found by looking at the content itself; the name and folder are not known.
    Content,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord, Hash)]
pub enum Chance { Good = 0, Partial = 1, Poor = 2, Unknown = 3 }

pub const NOTE_REUSED: u16 = 1;       // some of its space is now used by another file
pub const NOTE_FRAG_GUESS: u16 = 2;   // pieces had to be guessed
pub const NOTE_ENCRYPTED: u16 = 4;    // NTFS-encrypted (EFS)
pub const NOTE_WIPED: u16 = 8;        // starts with empty data (zeros): likely wiped / TRIM
pub const NOTE_BAD_CONTENT: u16 = 16; // content does not look like this file type
pub const NOTE_INCOMPLETE: u16 = 32;  // may be cut short
pub const NOTE_COMPRESSED: u16 = 64;  // NTFS-compressed (handled)
pub const NOTE_IN_BIN: u16 = 256;     // still in the Recycle Bin: Windows can restore it
pub const NOTE_CONTENT_OK: u16 = 128; // start of content matches the file type

#[derive(Clone, Debug)]
pub struct Extent { pub offset: u64, pub len: u64 }

#[derive(Clone, Debug)]
pub enum DataLoc {
    None,
    Inline(Vec<u8>),
    /// Byte ranges on the source. `init_size`: bytes after this are zeros. `comp_unit`: NTFS compression unit in bytes (0 = none).
    Runs { runs: Vec<Extent>, init_size: u64, comp_unit: u32 },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    /// Folder path with '/' separators, no leading or trailing slash. Empty = top folder.
    pub path: String,
    pub size: u64,
    pub deleted: bool,
    pub modified: Option<i64>,
    pub origin: Origin,
    pub chance: Chance,
    pub notes: u16,
    pub data: DataLoc,
}

impl Entry {
    pub fn first_offset(&self) -> Option<u64> {
        match &self.data {
            DataLoc::Runs { runs, .. } => runs.iter().find(|r| r.offset != SPARSE).map(|r| r.offset),
            _ => None,
        }
    }
    pub fn full_path(&self) -> String {
        if self.path.is_empty() { self.name.clone() } else { format!("{}/{}", self.path, self.name) }
    }
}

/// Reads the content of an entry by logical position.
pub struct EntryReader<'a> {
    src: &'a dyn Source,
    size: u64,
    inline: Option<&'a [u8]>,
    runs: &'a [Extent],
    starts: Vec<u64>,
    init_size: u64,
    comp_unit: u64,
    unit_cache: Option<(u64, Vec<u8>)>,
    /// bytes that could not be read from the drive (returned as zeros)
    pub bad_bytes: u64,
}

impl<'a> EntryReader<'a> {
    pub fn new(src: &'a dyn Source, e: &'a Entry) -> Self {
        let (inline, runs, init_size, comp_unit): (Option<&[u8]>, &[Extent], u64, u64) = match &e.data {
            DataLoc::None => (Some(&[][..]), &[][..], 0, 0),
            DataLoc::Inline(v) => (Some(&v[..]), &[][..], v.len() as u64, 0),
            DataLoc::Runs { runs, init_size, comp_unit } => (None, &runs[..], *init_size, *comp_unit as u64),
        };
        let mut starts = Vec::with_capacity(runs.len());
        let mut p = 0u64;
        for r in runs { starts.push(p); p = p.saturating_add(r.len); }
        EntryReader { src, size: e.size, inline, runs, starts, init_size, comp_unit, unit_cache: None, bad_bytes: 0 }
    }
    pub fn size(&self) -> u64 { self.size }

    /// Raw (as stored) bytes at logical position; areas with no run are zeros.
    fn read_raw(&mut self, pos: u64, buf: &mut [u8]) {
        let mut done = 0usize;
        while done < buf.len() {
            let p = pos + done as u64;
            let i = match self.starts.binary_search(&p) { Ok(i) => i, Err(0) => usize::MAX, Err(i) => i - 1 };
            if i == usize::MAX || i >= self.runs.len() || p >= self.starts[i] + self.runs[i].len {
                for b in &mut buf[done..] { *b = 0; }
                return;
            }
            let r = &self.runs[i];
            let within = p - self.starts[i];
            let n = ((r.len - within) as usize).min(buf.len() - done);
            if r.offset == SPARSE {
                for b in &mut buf[done..done + n] { *b = 0; }
            } else {
                self.bad_bytes += crate::source::read_lossy(self.src, r.offset + within, &mut buf[done..done + n]);
            }
            done += n;
        }
    }

    /// Kind of the runs covering [pos, pos+len): (data bytes before first sparse, has_sparse)
    fn unit_layout(&self, pos: u64, len: u64) -> (u64, bool) {
        let mut data = 0u64; let mut sparse = false; let mut p = pos;
        while p < pos + len {
            let i = match self.starts.binary_search(&p) { Ok(i) => i, Err(0) => return (data, true), Err(i) => i - 1 };
            if i >= self.runs.len() || p >= self.starts[i] + self.runs[i].len { return (data, true); }
            let r = &self.runs[i];
            let n = (self.starts[i] + r.len - p).min(pos + len - p);
            if r.offset == SPARSE { sparse = true; } else if !sparse { data += n; }
            p += n;
        }
        (data, sparse)
    }

    /// Read up to buf.len() bytes at logical position `pos`. Returns bytes read (0 at end).
    pub fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> io::Result<usize> {
        if pos >= self.size { return Ok(0); }
        let n = ((self.size - pos) as usize).min(buf.len());
        let buf = &mut buf[..n];
        if let Some(inl) = self.inline {
            for (i, b) in buf.iter_mut().enumerate() { *b = *inl.get(pos as usize + i).unwrap_or(&0); }
            return Ok(n);
        }
        if self.comp_unit == 0 {
            self.read_raw(pos, buf);
        } else {
            let cu = self.comp_unit;
            let mut done = 0usize;
            while done < n {
                let p = pos + done as u64;
                let unit = p / cu;
                if self.unit_cache.as_ref().map(|c| c.0) != Some(unit) {
                    let (data, sparse) = self.unit_layout(unit * cu, cu);
                    let mut out = vec![0u8; cu as usize];
                    if data == 0 {
                        // all sparse: zeros
                    } else if !sparse {
                        self.read_raw(unit * cu, &mut out);
                    } else {
                        let mut raw = vec![0u8; data as usize];
                        self.read_raw(unit * cu, &mut raw);
                        let dec = lznt1::decompress(&raw, cu as usize);
                        out[..dec.len()].copy_from_slice(&dec);
                    }
                    self.unit_cache = Some((unit, out));
                }
                let c = &self.unit_cache.as_ref().unwrap().1;
                let off = (p - unit * cu) as usize;
                let k = (cu as usize - off).min(n - done);
                buf[done..done + k].copy_from_slice(&c[off..off + k]);
                done += k;
            }
        }
        // valid-data-length: bytes past it are zeros
        if pos + n as u64 > self.init_size {
            let from = self.init_size.saturating_sub(pos) as usize;
            for b in &mut buf[from.min(n)..] { *b = 0; }
        }
        Ok(n)
    }

    pub fn read_head(&mut self, max: usize) -> Vec<u8> {
        let mut v = vec![0u8; (self.size.min(max as u64)) as usize];
        let _ = self.read_at(0, &mut v);
        v
    }
}

pub fn category_of_ext(ext: &str) -> Category {
    match ext {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "heif" | "avif" | "psd" | "psb"
        | "nef" | "nrw" | "cr2" | "cr3" | "crw" | "arw" | "sr2" | "dng" | "orf" | "rw2" | "raf" | "pef" | "raw" | "x3f" | "srw" | "ico" | "svg" => Category::Photo,
        "mp4" | "mov" | "m4v" | "avi" | "mkv" | "webm" | "wmv" | "mts" | "m2ts" | "ts" | "3gp" | "mpg" | "mpeg" | "flv" | "asf" | "insv" | "lrv" => Category::Video,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "ape" | "aif" | "aiff" | "dsf" | "dff" | "mid" => Category::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt" | "rtf" | "epub" | "djvu" | "csv" | "md"
        | "msg" | "pst" | "xml" | "html" | "htm" | "json" | "srt" | "vtt" => Category::Document,
        "zip" | "rar" | "7z" | "gz" | "tar" | "jar" | "apk" | "iso" | "xz" | "bz2" => Category::Archive,
        _ => Category::Other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Category { Photo, Video, Audio, Document, Archive, Other }
