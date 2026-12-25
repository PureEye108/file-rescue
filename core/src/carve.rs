//! Find files by their content ("signature search"), with real structure checks to get the true length.
use crate::source::Source;
use crate::util::*;
use memchr::memmem;
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Jpeg, Png, Gif, Bmp, Tiff, Bmff, Riff, Pdf, Zip, Ole, SevenZ, Rar, Mkv, Mp3, Ogg, Flac, Asf, Ts, M2ts,
    Psd, Sqlite, Raf, Djvu, Aiff, Pst, Ape, Dsf, Dff, Rw2,
}

#[derive(Clone, Debug)]
pub struct Carved {
    pub len: u64,
    pub ext: &'static str,
    /// true: the whole structure was followed to its end
    pub complete: bool,
    pub date: Option<i64>,
    pub tag: Option<String>,
}

fn done(len: u64, ext: &'static str) -> Option<Carved> { Some(Carved { len, ext, complete: true, date: None, tag: None }) }
fn part(len: u64, ext: &'static str) -> Option<Carved> { Some(Carved { len, ext, complete: false, date: None, tag: None }) }

/// Cheap test on the first bytes of a sector. `b` should be at least 512 bytes when possible.
pub fn detect(b: &[u8]) -> Option<Kind> {
    if b.len() < 16 { return None; }
    match b[0] {
        0xFF => {
            if b[1] == 0xD8 && b[2] == 0xFF && (b[3] >= 0xC0 && b[3] != 0xD8 && b[3] != 0xD9) { return Some(Kind::Jpeg); }
            if b[1] & 0xE0 == 0xE0 && mp3_frame_len(b).is_some() { return Some(Kind::Mp3); }
            None
        }
        0x89 if &b[1..8] == b"PNG\r\n\x1a\n" => Some(Kind::Png),
        b'G' if &b[0..6] == b"GIF89a" || &b[0..6] == b"GIF87a" => Some(Kind::Gif),
        b'G' if b.len() >= 512 && b[188] == 0x47 && b[376] == 0x47 => Some(Kind::Ts),
        b'B' if b[1] == b'M' && le32(b, 6) == 0 && matches!(le32(b, 14), 12 | 40 | 52 | 56 | 108 | 124) && le32(b, 10) < 2048 => Some(Kind::Bmp),
        b'I' if &b[0..4] == b"II*\0" || &b[0..4] == b"IIRO" || &b[0..4] == b"IIRS" => Some(Kind::Tiff),
        b'I' if &b[0..4] == b"IIU\0" => Some(Kind::Rw2),
        b'I' if &b[0..3] == b"ID3" && b[3] <= 4 && b[6] < 0x80 && b[7] < 0x80 && b[8] < 0x80 && b[9] < 0x80 => Some(Kind::Mp3),
        b'M' if &b[0..4] == b"MM\0*" => Some(Kind::Tiff),
        b'M' if &b[0..4] == b"MAC " && le16(b, 4) >= 3980 && le16(b, 4) < 5000 => Some(Kind::Ape),
        b'R' if &b[0..4] == b"RIFF" && matches!(&b[8..12], b"AVI " | b"WAVE" | b"WEBP" | b"RMID" | b"CDR ") => Some(Kind::Riff),
        b'R' if &b[0..7] == b"Rar!\x1a\x07\x00" || &b[0..8] == b"Rar!\x1a\x07\x01\x00" => Some(Kind::Rar),
        b'%' if &b[0..5] == b"%PDF-" && b[5].is_ascii_digit() => Some(Kind::Pdf),
        b'P' if &b[0..4] == b"PK\x03\x04" && le16(b, 26) > 0 && le16(b, 26) < 1024 && b[5] == 0 => Some(Kind::Zip),
        0xD0 if &b[0..8] == b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1" => Some(Kind::Ole),
        b'7' if &b[0..6] == b"7z\xBC\xAF\x27\x1C" => Some(Kind::SevenZ),
        0x1A if &b[0..4] == b"\x1A\x45\xDF\xA3" => Some(Kind::Mkv),
        b'O' if &b[0..4] == b"OggS" && b[4] == 0 && b[5] & 2 != 0 => Some(Kind::Ogg),
        b'f' if &b[0..4] == b"fLaC" && b[4] & 0x7F == 0 => Some(Kind::Flac),
        0x30 if &b[0..16] == b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C" => Some(Kind::Asf),
        b'8' if &b[0..4] == b"8BPS" && (be16(b, 4) == 1 || be16(b, 4) == 2) && b[6..12].iter().all(|&x| x == 0) => Some(Kind::Psd),
        b'S' if &b[0..16] == b"SQLite format 3\0" => Some(Kind::Sqlite),
        b'F' if &b[0..15] == b"FUJIFILMCCD-RAW" => Some(Kind::Raf),
        b'F' if &b[0..4] == b"FORM" && matches!(&b[8..12], b"AIFF" | b"AIFC") => Some(Kind::Aiff),
        b'F' if &b[0..4] == b"FRM8" && &b[12..16] == b"DSD " => Some(Kind::Dff),
        b'A' if &b[0..8] == b"AT&TFORM" => Some(Kind::Djvu),
        b'!' if &b[0..4] == b"!BDN" => Some(Kind::Pst),
        b'D' if &b[0..4] == b"DSD " && le64(b, 4) == 28 => Some(Kind::Dsf),
        _ => {
            if &b[4..8] == b"ftyp" && be32(b, 0) >= 12 && be32(b, 0) <= 4096 && b[8..12].iter().all(|c| c.is_ascii_graphic() || *c == b' ') { return Some(Kind::Bmff); }
            if &b[4..8] == b"moov" && be32(b, 0) >= 16 && matches!(&b[12..16], b"mvhd" | b"cmov" | b"prfl" | b"udta" | b"trak" | b"meta" | b"iods") { return Some(Kind::Bmff); }
            if b.len() >= 512 && b[4] == 0x47 && b[196] == 0x47 && b[388] == 0x47 { return Some(Kind::M2ts); }
            None
        }
    }
}

/// Which signature family should a file with this extension have? None: no opinion.
pub fn expected_kinds(ext: &str) -> Option<&'static [Kind]> {
    Some(match ext {
        "jpg" | "jpeg" | "jpe" | "mpo" => &[Kind::Jpeg],
        "png" => &[Kind::Png], "gif" => &[Kind::Gif], "bmp" => &[Kind::Bmp],
        "tif" | "tiff" | "nef" | "nrw" | "cr2" | "arw" | "sr2" | "dng" | "pef" | "orf" | "srw" | "3fr" | "iiq" | "erf" | "kdc" | "dcr" => &[Kind::Tiff],
        "rw2" => &[Kind::Rw2],
        "mp4" | "mov" | "m4v" | "m4a" | "3gp" | "heic" | "heif" | "avif" | "cr3" | "insv" | "lrv" | "m4b" => &[Kind::Bmff],
        "avi" | "wav" | "webp" => &[Kind::Riff],
        "pdf" | "ai" => &[Kind::Pdf],
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" | "jar" | "apk" | "kmz" | "vsdx" | "xlsm" | "docm" | "pptm" => &[Kind::Zip],
        "doc" | "xls" | "ppt" | "msg" | "msi" => &[Kind::Ole],
        "7z" => &[Kind::SevenZ], "rar" => &[Kind::Rar], "mkv" | "webm" | "mka" => &[Kind::Mkv],
        "mp3" => &[Kind::Mp3], "ogg" | "opus" | "oga" => &[Kind::Ogg], "flac" => &[Kind::Flac],
        "wmv" | "wma" | "asf" => &[Kind::Asf], "mts" | "m2ts" => &[Kind::M2ts, Kind::Ts], "ts" => &[Kind::Ts, Kind::M2ts],
        "psd" | "psb" => &[Kind::Psd], "raf" => &[Kind::Raf], "djvu" => &[Kind::Djvu], "aif" | "aiff" => &[Kind::Aiff],
        "pst" | "ost" => &[Kind::Pst], "ape" => &[Kind::Ape], "dsf" => &[Kind::Dsf], "dff" => &[Kind::Dff],
        _ => return None,
    })
}

/// Some(true): the first bytes fit the extension. Some(false): they do not. None: cannot tell.
pub fn matches_ext(head: &[u8], ext: &str) -> Option<bool> {
    if head.len() < 16 { return None; }
    if let Some(kinds) = expected_kinds(ext) {
        let d = detect(head);
        if let Some(k) = d { if kinds.contains(&k) { return Some(true); } }
        // forgiving cases
        if kinds.contains(&Kind::Bmff) {
            if matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot") { return Some(true); }
        }
        if kinds.contains(&Kind::Mp3) && (head[0] == 0xFF && head[1] & 0xE0 == 0xE0) { return Some(true); }
        if kinds.contains(&Kind::Jpeg) && head[0] == 0xFF && head[1] == 0xD8 { return Some(true); }
        if kinds.contains(&Kind::Zip) && &head[0..2] == b"PK" { return Some(true); }
        if kinds.contains(&Kind::Ts) && (head[0] == 0x47 || head[4] == 0x47) { return Some(true); }
        if kinds.contains(&Kind::Riff) && &head[0..4] == b"RIFF" { return Some(true); }
        if kinds.contains(&Kind::Tiff) && (&head[0..2] == b"II" || &head[0..2] == b"MM") { return Some(true); }
        return Some(false);
    }
    match ext {
        "txt" | "csv" | "json" | "xml" | "html" | "htm" | "srt" | "vtt" | "md" | "ini" | "log" | "py" | "js" | "css" | "rs" | "bat" | "ps1" | "xmp" | "svg" | "toml" | "yaml" | "yml" => {
            let n = head.len().min(512);
            let h = &head[..n];
            if (h[0] == 0xFF && h[1] == 0xFE) || (h[0] == 0xFE && h[1] == 0xFF) { return Some(true); }
            let bad = h.iter().filter(|&&c| c < 9 || (c > 13 && c < 32)).count();
            Some(bad * 20 < n)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- reader

struct Rd<'a> { src: &'a dyn Source, base: u64, len: u64 }
impl<'a> Rd<'a> {
    fn get(&self, off: u64, n: usize) -> Option<Vec<u8>> {
        if off.checked_add(n as u64)? > self.len { return None; }
        let mut v = vec![0u8; n];
        self.src.read_at(self.base + off, &mut v).ok()?;
        Some(v)
    }
    /// Read up to n bytes (less at the end of the drive).
    fn get_upto(&self, off: u64, n: usize) -> Option<Vec<u8>> {
        if off >= self.len { return None; }
        self.get(off, (n as u64).min(self.len - off) as usize)
    }
    fn be32(&self, off: u64) -> Option<u32> { self.get(off, 4).map(|b| be32(&b, 0)) }
    /// Go through every `needle` in [from, limit), reading each stretch once. Ends when `hit` says so (true),
    /// or at a sector that clearly starts another file of one of the `stop` kinds.
    fn each(&self, from: u64, limit: &Cell<u64>, needle: &[u8], stop: &[Kind], hit: &mut dyn FnMut(u64) -> bool) {
        const CH: u64 = 1 << 20;
        let f = memmem::Finder::new(needle);
        let over = needle.len() - 1;
        let mut pos = from / 512 * 512;
        while pos < limit.get().min(self.len) {
            let Some(b) = self.get_upto(pos, CH as usize + over.max(512)) else { return };
            let main = (CH as usize).min(b.len());
            let end = b[..main].chunks(512).enumerate().position(|(i, s)| {
                let at = pos + i as u64 * 512;
                at > 0 && at >= from && s.len() >= 16 && detect(s).map_or(false, |k| stop.contains(&k))
            }).map(|i| i * 512);
            for i in f.find_iter(&b[..(main + over).min(b.len())]) {
                let at = pos + i as u64;
                if at < from { continue; }
                if i >= end.unwrap_or(main) || at >= limit.get() { break; }
                if hit(at) { return; }
            }
            if let Some(e) = end {
                // a zip member's header can sit at a sector start by chance: offer it before calling it another file
                if b[e..].starts_with(needle) { hit(pos + e as u64); }
                return;
            }
            pos += CH;
        }
    }
}

/// Files that cannot be part of a PDF: their start means the PDF was cut off before.
const NOT_IN_PDF: &[Kind] = &[Kind::Pdf, Kind::Zip, Kind::Ole, Kind::Riff, Kind::Bmff, Kind::Mkv, Kind::SevenZ, Kind::Rar, Kind::Psd, Kind::Sqlite, Kind::Asf, Kind::Flac, Kind::Raf];
/// Data of a zip member is compressed, so any clear file start is another file.
const NOT_IN_ZIP: &[Kind] = &[Kind::Zip, Kind::Pdf, Kind::Ole, Kind::Riff, Kind::Bmff, Kind::Mkv, Kind::SevenZ, Kind::Rar, Kind::Psd, Kind::Sqlite, Kind::Asf, Kind::Flac, Kind::Raf, Kind::Jpeg, Kind::Png, Kind::Ogg];

// ---------------------------------------------------------------- TIFF / EXIF

#[derive(Default, Debug)]
pub struct TiffInfo { pub max_end: u64, pub make: String, pub model: String, pub date: Option<String>, pub dng: bool, pub sub_ifds: bool, pub ifds: u32, pub raw_comp: bool }

/// Follow all image directories of a TIFF structure. `get(offset, len)` reads from its start.
pub fn tiff_walk(get: &dyn Fn(u64, usize) -> Option<Vec<u8>>) -> Option<TiffInfo> {
    let h = get(0, 8)?;
    let le = match &h[0..2] { b"II" => true, b"MM" => false, _ => return None };
    let r16 = |b: &[u8], o: usize| if le { le16(b, o) } else { be16(b, o) };
    let r32 = |b: &[u8], o: usize| if le { le32(b, o) } else { be32(b, o) };
    let mut info = TiffInfo { max_end: 8, ..Default::default() };
    let mut queue: Vec<(u64, bool)> = vec![(r32(&h, 4) as u64, true)];
    let mut seen: Vec<u64> = Vec::new();
    const TS: [u64; 14] = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 4];
    while let Some((off, main)) = queue.pop() {
        if off < 8 || seen.contains(&off) || seen.len() >= 64 { continue; }
        seen.push(off);
        let Some(nb) = get(off, 2) else { if info.ifds == 0 { return None; } continue };
        let n = r16(&nb, 0) as usize;
        if n == 0 || n > 1024 { if info.ifds == 0 { return None; } continue; }
        let Some(tbl) = get(off + 2, n * 12 + 4) else { if info.ifds == 0 { return None; } continue };
        info.ifds += 1;
        info.max_end = info.max_end.max(off + 2 + (n * 12 + 4) as u64);
        let mut offs: Vec<u64> = Vec::new(); let mut cnts: Vec<u64> = Vec::new();
        let mut bad = 0;
        for i in 0..n {
            let e = &tbl[i * 12..i * 12 + 12];
            let tag = r16(e, 0); let typ = r16(e, 2) as usize; let cnt = r32(e, 4) as u64; let val = r32(e, 8) as u64;
            if typ == 0 || typ > 13 { bad += 1; continue; }
            let bytes = cnt * TS[typ];
            if bytes > 4 { if bytes < (1 << 31) { info.max_end = info.max_end.max(val + bytes); } }
            let values = |max: u64| -> Vec<u64> {
                let c = cnt.min(max) as usize;
                let sz = TS[typ] as usize;
                if sz != 2 && sz != 4 { return Vec::new(); }
                let raw: Vec<u8> = if bytes <= 4 { e[8..12].to_vec() } else { match get(val, c * sz) { Some(v) => v, None => return Vec::new() } };
                (0..c.min(raw.len() / sz)).map(|k| if sz == 2 { r16(&raw, k * 2) as u64 } else { r32(&raw, k * 4) as u64 }).collect()
            };
            let text = || -> String {
                let raw = if bytes <= 4 { e[8..8 + bytes as usize].to_vec() } else { get(val, bytes.min(64) as usize).unwrap_or_default() };
                String::from_utf8_lossy(&raw).trim_end_matches('\0').trim().to_string()
            };
            match tag {
                0x010F if typ == 2 => info.make = text(),
                0x0110 if typ == 2 => info.model = text(),
                0x0132 if typ == 2 && info.date.is_none() => info.date = Some(text()),
                0x9003 if typ == 2 => info.date = Some(text()),
                0xC612 => info.dng = true,
                0x0103 => { if let Some(&c) = values(1).first() { if matches!(c, 34713 | 32767 | 32769 | 65535 | 34892 | 7) && !main { info.raw_comp = true; } } }
                0x0111 | 0x0144 | 0x0201 => offs.extend(values(1 << 20)),
                0x0117 | 0x0145 | 0x0202 => cnts.extend(values(1 << 20)),
                0x014A => { info.sub_ifds = true; for v in values(16) { queue.push((v, false)); } }
                0x8769 | 0x8825 | 0xA005 => queue.push((val, false)),
                _ => {}
            }
        }
        if bad * 2 > n && info.ifds == 1 { return None; }
        for (o, c) in offs.iter().zip(cnts.iter()) { if *c < (1 << 32) { info.max_end = info.max_end.max(o + c); } }
        if main { let next = r32(&tbl, n * 12) as u64; if next != 0 { queue.push((next, true)); } }
    }
    Some(info)
}

fn clean_tag(s: &str) -> Option<String> {
    let t: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-' || *c == '_').collect();
    let t = t.trim().to_string();
    if t.is_empty() { None } else { Some(t.chars().take(24).collect()) }
}

fn tiff(r: &Rd, rw2: bool) -> Option<Carved> {
    let info = tiff_walk(&|o, n| r.get(o, n))?;
    if info.ifds == 0 || info.max_end < 1024 || info.max_end > r.len || info.max_end > (4u64 << 30) { return None; }
    let mk = info.make.to_ascii_uppercase();
    let head = r.get(0, 16)?;
    let is_raw = info.sub_ifds || info.raw_comp;
    let ext: &'static str = if rw2 { "rw2" }
        else if &head[0..4] == b"IIRO" || &head[0..4] == b"IIRS" { "orf" }
        else if &head[8..10] == b"CR" { "cr2" }
        else if info.dng { "dng" }
        else if is_raw && mk.starts_with("NIKON") { "nef" }
        else if is_raw && mk.starts_with("SONY") { "arw" }
        else if is_raw && mk.starts_with("CANON") { "cr2" }
        else if is_raw && (mk.starts_with("PENTAX") || mk.starts_with("RICOH")) { "pef" }
        else if is_raw && mk.starts_with("SAMSUNG") { "srw" }
        else if is_raw && mk.starts_with("HASSELBLAD") { "3fr" }
        else { "tif" };
    let date = info.date.as_deref().and_then(exif_to_unix);
    let tag = clean_tag(&info.model);
    if rw2 {
        // Panasonic RW2: the sensor data runs to the end of the file, whose length is not stored
        let end = greedy_end(r, info.max_end, 256 << 20);
        return Some(Carved { len: end, ext, complete: false, date, tag });
    }
    Some(Carved { len: info.max_end, ext, complete: true, date, tag })
}

// ---------------------------------------------------------------- JPEG

fn jpeg(r: &Rd) -> Option<Carved> {
    let max = r.len.min(512 << 20);
    let mut pos = 2u64;
    let (mut sof, mut sos, mut dqt) = (false, false, false);
    let mut date = None; let mut tag = None;
    let mut segs = 0;
    loop {
        if pos + 4 > max { return None; }
        let m = r.get(pos, 4)?;
        if m[0] != 0xFF { return if sos { part(pos, "jpg") } else { None }; }
        let mk = m[1];
        match mk {
            0xFF => { pos += 1; continue; }
            0xD9 => { return if sos && sof { Some(Carved { len: pos + 2, ext: "jpg", complete: true, date, tag }) } else { None }; }
            0x01 | 0xD0..=0xD7 => { pos += 2; continue; }
            0x00 | 0xD8 => { return if sos { Some(Carved { len: pos, ext: "jpg", complete: false, date, tag }) } else { None }; }
            _ => {}
        }
        let known = matches!(mk, 0xC0..=0xCF | 0xDA..=0xDF | 0xE0..=0xEF | 0xF0..=0xFE);
        if !known { return if sos { Some(Carved { len: pos, ext: "jpg", complete: false, date, tag }) } else { None }; }
        let l = be16(&m, 2) as u64;
        if l < 2 { return if sos { Some(Carved { len: pos, ext: "jpg", complete: false, date, tag }) } else { None }; }
        segs += 1; if segs > 100_000 { return None; }
        if mk == 0xE1 && date.is_none() && l > 16 {
            if let Some(seg) = r.get(pos + 4, (l - 2) as usize) {
                if seg.starts_with(b"Exif\0\0") {
                    let t = &seg[6..];
                    if let Some(info) = tiff_walk(&|o, n| { let o = o as usize; if o.checked_add(n)? <= t.len() { Some(t[o..o + n].to_vec()) } else { None } }) {
                        date = info.date.as_deref().and_then(exif_to_unix);
                        tag = clean_tag(&info.model);
                    }
                }
            }
        }
        if matches!(mk, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) { sof = true; }
        if mk == 0xDB { dqt = true; }
        pos += 2 + l;
        if mk == 0xDA {
            if !sof || !dqt { return None; }
            sos = true;
            // entropy-coded data: runs until a real marker
            pos = match jpeg_scan(r, pos, max) { Some(p) => p, None => return None };
        }
    }
}

fn jpeg_scan(r: &Rd, mut pos: u64, max: u64) -> Option<u64> {
    const CH: usize = 256 * 1024;
    loop {
        if pos >= max { return None; }
        let b = r.get_upto(pos, CH)?;
        if b.len() < 2 { return None; }
        let mut i = 0usize;
        while let Some(k) = memchr::memchr(0xFF, &b[i..b.len() - 1]) {
            let j = i + k;
            let n = b[j + 1];
            if n == 0 || (0xD0..=0xD7).contains(&n) { i = j + 2; }
            else if n == 0xFF { i = j + 1; }
            else { return Some(pos + j as u64); }
            if i >= b.len() - 1 { break; }
        }
        // keep the last byte: it may be the first half of a marker
        pos += (b.len() - 1) as u64;
    }
}

// ---------------------------------------------------------------- simple chunked formats

fn png(r: &Rd) -> Option<Carved> {
    let mut pos = 8u64; let mut n = 0;
    loop {
        let h = r.get(pos, 8)?;
        let len = be32(&h, 0) as u64;
        if len > (1 << 31) || !h[4..8].iter().all(|c| c.is_ascii_alphabetic()) { return None; }
        if n == 0 && (&h[4..8] != b"IHDR" || len != 13) { return None; }
        pos += 12 + len; n += 1;
        if &h[4..8] == b"IEND" { return done(pos, "png"); }
        if pos > (1 << 30) || n > 1_000_000 { return None; }
    }
}

fn gif(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 13)?;
    let mut pos = 13u64;
    if h[10] & 0x80 != 0 { pos += 3 * (1u64 << ((h[10] & 7) + 1)); }
    let sub_blocks = |mut p: u64| -> Option<u64> { loop { let n = r.get(p, 1)?[0] as u64; p += 1 + n; if n == 0 { return Some(p); } } };
    let mut frames = 0;
    for _ in 0..1_000_000 {
        let t = r.get(pos, 1)?[0];
        match t {
            0x3B => return if frames > 0 { done(pos + 1, "gif") } else { None },
            0x21 => { pos = sub_blocks(pos + 2)?; }
            0x2C => {
                let d = r.get(pos, 10)?;
                pos += 10;
                if d[9] & 0x80 != 0 { pos += 3 * (1u64 << ((d[9] & 7) + 1)); }
                pos = sub_blocks(pos + 1)?;
                frames += 1;
            }
            _ => return None,
        }
        if pos > (512 << 20) { return None; }
    }
    None
}

fn bmp(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 30)?;
    let size = le32(&h, 2) as u64;
    let (w, hh) = if le32(&h, 14) == 12 { (le16(&h, 18) as i64, le16(&h, 20) as i64) } else { (le32(&h, 18) as i32 as i64, (le32(&h, 22) as i32 as i64).abs()) };
    if size < 64 || size > (1 << 30) || size > r.len || w <= 0 || hh <= 0 || w > 65535 || hh > 65535 { return None; }
    if (le32(&h, 10) as u64) >= size { return None; }
    done(size, "bmp")
}

fn riff(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 16)?;
    let mut len = le32(&h, 4) as u64 + 8;
    let ext = match &h[8..12] { b"AVI " => "avi", b"WAVE" => "wav", b"WEBP" => "webp", b"RMID" => "mid", _ => "cdr" };
    if !h[12..16].iter().all(|c| c.is_ascii_graphic() || *c == b' ') { return None; }
    if len < 64 || len > r.len { return None; }
    len += len & 1;
    if ext == "avi" {
        // large AVI files continue in more RIFF chunks
        for _ in 0..4096 {
            match r.get(len, 12) { Some(n) if &n[0..4] == b"RIFF" && &n[8..12] == b"AVIX" => { let l = le32(&n, 4) as u64 + 8; if len + l > r.len { break; } len += l + (l & 1); } _ => break }
        }
    }
    done(len.min(r.len), ext)
}

fn bmff(r: &Rd) -> Option<Carved> {
    const TOP: [&[u8; 4]; 26] = [b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"pnot", b"uuid", b"meta", b"moof", b"mfra", b"sidx", b"styp",
        b"pdin", b"prfl", b"udta", b"junk", b"PICT", b"thmb", b"CNCV", b"_htc", b"cmov", b"mfro", b"emsg", b"ssix", b"IDAT"];
    let h = r.get(0, 12)?;
    let brand: [u8; 4] = if &h[4..8] == b"ftyp" { [h[8], h[9], h[10], h[11]] } else { *b"qt  " };
    let mut pos = 0u64;
    let (mut moov, mut mdat, mut meta) = (false, false, false);
    let mut date = None;
    let mut last_good = 0u64;
    let mut n = 0;
    loop {
        n += 1; if n > 100_000 { break; }
        let Some(b) = r.get(pos, 16) else { break };
        let ty: [u8; 4] = [b[4], b[5], b[6], b[7]];
        if !TOP.iter().any(|t| **t == ty) { break; }
        let mut size = be32(&b, 0) as u64;
        if size == 1 { size = be64(&b, 8); if size < 16 { break; } }
        else if size == 0 { break; } // "to the end of the file": unknown
        else if size < 8 { break; }
        if pos.checked_add(size).map_or(true, |e| e > r.len) {
            // the box runs past the end of the drive: cut-off file
            break;
        }
        match &ty {
            b"moov" => {
                moov = true;
                if let Some(mv) = r.get_upto(pos + 8, 4096) {
                    if let Some(i) = memmem::find(&mv, b"mvhd") {
                        if i + 16 <= mv.len() {
                            let t = if mv[i + 4] == 1 && i + 20 <= mv.len() { be64(&mv, i + 8) } else { be32(&mv, i + 8) as u64 };
                            let u = t as i64 - 2_082_844_800;
                            if u > 946_684_800 && u < 4_102_444_800 { date = Some(u); }
                        }
                    }
                }
            }
            b"mdat" => mdat = true,
            b"meta" => meta = true,
            _ => {}
        }
        pos += size;
        last_good = pos;
    }
    let ext: &'static str = match &brand {
        b"qt  " => "mov",
        b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc" | b"heim" | b"heis" => "heic",
        b"avif" | b"avis" => "avif",
        b"crx " => "cr3",
        b"M4A " | b"M4B " => "m4a",
        b"M4V " => "m4v",
        _ if brand.starts_with(b"3g") => "3gp",
        _ => "mp4",
    };
    let is_image = matches!(ext, "heic" | "avif");
    if (moov || (is_image && meta)) && (mdat || is_image || ext == "cr3") && last_good >= 64 {
        return Some(Carved { len: last_good, ext, complete: true, date, tag: None });
    }
    if mdat && last_good > (1 << 20) {
        // data without its index: may be repairable, flag as incomplete
        return Some(Carved { len: last_good, ext, complete: false, date, tag: None });
    }
    None
}

// ---------------------------------------------------------------- documents

fn pdf(r: &Rd) -> Option<Carved> {
    let head = r.get_upto(0, 2048)?;
    let max = r.len.min(2 << 30);
    if let Some(i) = memmem::find(&head, b"/Linearized") {
        if let Some(j) = memmem::find(&head[i..], b"/L ") {
            let digits: String = head[i + j + 3..].iter().take_while(|c| c.is_ascii_digit()).map(|&c| c as char).collect();
            if let Ok(l) = digits.parse::<u64>() {
                if l > 64 && l <= max { if let Some(t) = r.get(l.saturating_sub(32), 32.min(l as usize)) { if memmem::find(&t, b"%%EOF").is_some() { return done(l, "pdf"); } } }
            }
        }
    }
    let mut best: Option<u64> = None;
    let limit = Cell::new(max);
    r.each(8, &limit, b"%%EOF", NOT_IN_PDF, &mut |p| {
        let mut end = p + 5;
        // optional line end
        if let Some(t) = r.get_upto(end, 2) { if t.first() == Some(&b'\r') { end += 1; if t.get(1) == Some(&b'\n') { end += 1; } } else if t.first() == Some(&b'\n') { end += 1; } }
        // a real end has "startxref <n>" before it, with n inside the file
        let back = p.min(64);
        let ok = r.get(p - back, back as usize).map_or(false, |t| {
            memmem::rfind(&t, b"startxref").map_or(false, |i| {
                let d: String = t[i + 9..].iter().skip_while(|c| c.is_ascii_whitespace()).take_while(|c| c.is_ascii_digit()).map(|&c| c as char).collect();
                d.parse::<u64>().map_or(false, |n| n < p)
            })
        });
        if !ok { return false; }
        best = Some(end);
        // more text right after it in the same sector means the file was saved again and continues
        let sec_end = end.div_ceil(512) * 512;
        let rest = r.get_upto(end, (sec_end - end) as usize).unwrap_or_default();
        let cont = if rest.is_empty() {
            r.get_upto(end, 16).map_or(false, |n| n.first().map_or(false, |c| c.is_ascii_digit() || *c == b'%' || c.is_ascii_whitespace()) && detect16(&n).is_none())
        } else { rest.iter().any(|&c| c != 0) && rest.iter().take(32).all(|&c| c == 0 || c.is_ascii_graphic() || c.is_ascii_whitespace()) };
        limit.set(max.min(end + (256 << 20)));
        !cont
    });
    best.and_then(|e| done(e, "pdf"))
}
fn detect16(b: &[u8]) -> Option<Kind> { if b.len() >= 16 { detect(b) } else { None } }

fn zip(r: &Rd) -> Option<Carved> {
    let mut pos = 0u64;
    let mut names: Vec<String> = Vec::new();
    let mut mimetype = String::new();
    let mut entries = 0u32;
    let max = r.len.min(64 << 30);
    for _ in 0..2_000_000 {
        if pos + 4 > max { return None; }
        let sig = le32(&r.get(pos, 4)?, 0);
        match sig {
            0x0403_4b50 => {
                let h = r.get(pos, 30)?;
                let flags = le16(&h, 6); let method = le16(&h, 8);
                let mut csize = le32(&h, 18) as u64;
                let nlen = le16(&h, 26) as u64; let elen = le16(&h, 28) as u64;
                if nlen == 0 || nlen > 1024 || !matches!(method, 0 | 8 | 9 | 12 | 14 | 20 | 93 | 95 | 98 | 99) { return None; }
                let name = r.get(pos + 30, nlen as usize)?;
                if name.iter().any(|&c| c < 0x20) { return None; }
                let name = String::from_utf8_lossy(&name).to_string();
                let data = pos + 30 + nlen + elen;
                if csize == 0xFFFF_FFFF {
                    let ex = r.get(pos + 30 + nlen, elen as usize)?;
                    let mut i = 0usize; let mut got = false;
                    while i + 4 <= ex.len() {
                        let id = le16(&ex, i); let sz = le16(&ex, i + 2) as usize;
                        if id == 1 && sz >= 16 && i + 4 + 16 <= ex.len() { csize = le64(&ex, i + 12); got = true; break; }
                        i += 4 + sz;
                    }
                    if !got { return None; }
                }
                if entries == 0 && name == "mimetype" && method == 0 && csize < 128 { mimetype = String::from_utf8_lossy(&r.get(data, csize as usize)?).to_string(); }
                if names.len() < 64 { names.push(name); }
                entries += 1;
                if flags & 8 != 0 && csize == 0 {
                    pos = zip_descriptor(r, data, max)?;
                } else {
                    pos = data.checked_add(csize)?;
                    if flags & 8 != 0 {
                        let n = r.get(pos, 16)?;
                        if le32(&n, 0) == 0x0807_4b50 { pos += 16; }
                        else if !matches!(le32(&n, 0), 0x0403_4b50 | 0x0201_4b50) && matches!(le32(&n, 12), 0x0403_4b50 | 0x0201_4b50) { pos += 12; }
                    }
                }
            }
            0x0201_4b50 => {
                if entries == 0 { return None; }
                let h = r.get(pos, 46)?;
                let nlen = le16(&h, 28) as u64;
                if names.len() < 256 { if let Some(n) = r.get(pos + 46, nlen as usize) { names.push(String::from_utf8_lossy(&n).to_string()); } }
                pos += 46 + nlen + le16(&h, 30) as u64 + le16(&h, 32) as u64;
            }
            0x0606_4b50 => { pos += 12 + le64(&r.get(pos, 12)?, 4); }
            0x0706_4b50 => { pos += 20; }
            0x0505_4b50 => { pos += 6 + le16(&r.get(pos, 6)?, 4) as u64; }
            0x0807_4b50 => { pos += 16; }
            0x0605_4b50 => {
                if entries == 0 { return None; }
                let h = r.get(pos, 22)?;
                let end = pos + 22 + le16(&h, 20) as u64;
                let has = |p: &str| names.iter().any(|n| n.starts_with(p));
                let ext: &'static str = if mimetype.starts_with("application/epub") { "epub" }
                    else if mimetype.contains("opendocument.text") { "odt" }
                    else if mimetype.contains("opendocument.spreadsheet") { "ods" }
                    else if mimetype.contains("opendocument.presentation") { "odp" }
                    else if has("word/") { "docx" } else if has("xl/") { "xlsx" } else if has("ppt/") { "pptx" } else if has("visio/") { "vsdx" }
                    else if has("AndroidManifest.xml") { "apk" } else if has("META-INF/MANIFEST.MF") { "jar" }
                    else { "zip" };
                return done(end.min(r.len), ext);
            }
            _ => return None,
        }
    }
    None
}

/// The size of this zip member is written after its data: find where the next header starts.
fn zip_descriptor(r: &Rd, data: u64, max: u64) -> Option<u64> {
    let limit = Cell::new(data.saturating_add(4u64 << 30).min(max));
    let mut found = None;
    let look = |p: u64| -> Option<bool> {
        let s = r.get(p, 4)?;
        if !((s[2] == 3 && s[3] == 4) || (s[2] == 1 && s[3] == 2)) { return Some(false); }
        if p >= data + 16 {
            let d = r.get(p - 16, 16)?;
            if le32(&d, 0) == 0x0807_4b50 && le32(&d, 8) as u64 == p - 16 - data { return Some(true); }
        }
        if p >= data + 12 { if le32(&r.get(p - 12, 12)?, 4) as u64 == p - 12 - data { return Some(true); } }
        if p >= data + 24 {
            let d = r.get(p - 24, 24)?;
            if le32(&d, 0) == 0x0807_4b50 && le64(&d, 8) == p - 24 - data { return Some(true); }
        }
        Some(false)
    };
    r.each(data, &limit, b"PK", NOT_IN_ZIP, &mut |p| { if look(p) == Some(true) { found = Some(p); true } else { false } });
    found
}

fn ole(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 512)?;
    let shift = le16(&h, 30);
    if shift != 9 && shift != 12 { return None; }
    let ss = 1u64 << shift;
    let nfat = le32(&h, 44) as u64;
    if nfat == 0 || nfat > 65536 { return None; }
    let sec_off = |s: u64| (s + 1) * ss;
    // list of FAT sectors: 109 in the header, more in DIFAT sectors
    let mut fat_secs: Vec<u64> = Vec::new();
    for i in 0..109 { let v = le32(&h, 76 + i * 4); if v < 0xFFFF_FFFA { fat_secs.push(v as u64); } }
    let mut difat = le32(&h, 68) as u64;
    let mut guard = 0;
    while difat < 0xFFFF_FFFA && guard < 4096 && (fat_secs.len() as u64) < nfat {
        guard += 1;
        let b = r.get(sec_off(difat), ss as usize)?;
        let per = (ss / 4 - 1) as usize;
        for i in 0..per { let v = le32(&b, i * 4); if v < 0xFFFF_FFFA { fat_secs.push(v as u64); } }
        difat = le32(&b, per * 4) as u64;
    }
    fat_secs.truncate(nfat as usize);
    if fat_secs.is_empty() { return None; }
    let per = ss / 4;
    let mut max_used: i64 = -1;
    let mut fat: Vec<u32> = Vec::new();
    for (k, &fs) in fat_secs.iter().enumerate() {
        let b = r.get(sec_off(fs), ss as usize)?;
        for i in 0..per as usize {
            let v = le32(&b, i * 4);
            if k < 64 { fat.push(v); }
            if v != 0xFFFF_FFFF { max_used = max_used.max((k as u64 * per + i as u64) as i64); }
        }
    }
    if max_used < 0 { return None; }
    let len = sec_off(max_used as u64 + 1);
    if len > r.len || len > (2u64 << 30) { return None; }
    // what kind of document: look at the stream names in the directory
    let mut ext: &'static str = "ole";
    let mut s = le32(&h, 48) as u64;
    for _ in 0..32 {
        if s >= 0xFFFF_FFFA { break; }
        let Some(d) = r.get(sec_off(s), ss as usize) else { break };
        for e in d.chunks(128) {
            if e.len() < 128 { break; }
            let nl = (le16(e, 64) as usize).min(64);
            let name = utf16le(&e[..nl.saturating_sub(2)]);
            match name.as_str() {
                "WordDocument" => ext = "doc",
                "Workbook" | "Book" => ext = "xls",
                "PowerPoint Document" => ext = "ppt",
                "__properties_version1.0" => ext = "msg",
                _ => {}
            }
        }
        s = match fat.get(s as usize) { Some(&n) => n as u64, None => break };
    }
    done(len, ext)
}

// ---------------------------------------------------------------- archives

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data { c ^= b as u32; for _ in 0..8 { c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }; } }
    !c
}

fn sevenz(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 32)?;
    if crc32(&h[12..32]) != le32(&h, 8) { return None; }
    let len = 32u64.checked_add(le64(&h, 12))?.checked_add(le64(&h, 20))?;
    if len > r.len { return None; }
    done(len, "7z")
}

fn rar(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 8)?;
    if h[6] == 0 {
        let mut pos = 7u64;
        for _ in 0..1_000_000 {
            let Some(b) = r.get(pos, 7) else { return None };
            let ty = b[2]; let flags = le16(&b, 3); let hs = le16(&b, 5) as u64;
            if !(0x72..=0x7B).contains(&ty) || hs < 7 { return None; }
            let mut add = 0u64;
            if flags & 0x8000 != 0 || ty == 0x74 || ty == 0x7A {
                let a = r.get(pos + 7, 4)?; add = le32(&a, 0) as u64;
                if (ty == 0x74 || ty == 0x7A) && flags & 0x100 != 0 { let hi = r.get(pos + 7 + 25, 4)?; add |= (le32(&hi, 0) as u64) << 32; }
            }
            pos = pos.checked_add(hs + add)?;
            if pos > r.len { return None; }
            if ty == 0x7B { return done(pos, "rar"); }
        }
        None
    } else {
        let vint = |p: u64| -> Option<(u64, u64)> {
            let b = r.get_upto(p, 10)?; let mut v = 0u64;
            for (i, &x) in b.iter().enumerate() { v |= ((x & 0x7F) as u64) << (7 * i); if x & 0x80 == 0 { return Some((v, i as u64 + 1)); } }
            None
        };
        let mut pos = 8u64;
        for _ in 0..1_000_000 {
            let (hsize, n1) = vint(pos + 4)?;
            let hstart = pos + 4 + n1;
            let (ty, n2) = vint(hstart)?;
            let (flags, n3) = vint(hstart + n2)?;
            let mut p = hstart + n2 + n3;
            if flags & 1 != 0 { let (_, n) = vint(p)?; p += n; }
            let mut data = 0u64;
            if flags & 2 != 0 { let (d, _) = vint(p)?; data = d; }
            if ty == 0 || ty > 5 || hsize == 0 || hsize > (2 << 20) { return None; }
            pos = hstart.checked_add(hsize)?.checked_add(data)?;
            if pos > r.len { return None; }
            if ty == 5 { return done(pos, "rar"); }
        }
        None
    }
}

// ---------------------------------------------------------------- audio / video

fn mkv(r: &Rd) -> Option<Carved> {
    let vint = |p: u64| -> Option<(u64, u64, bool)> {
        let b = r.get_upto(p, 8)?; let f = *b.first()?;
        if f == 0 { return None; }
        let n = f.leading_zeros() as usize + 1;
        if b.len() < n { return None; }
        let mut v = (f as u64) & ((1u64 << (8 - n)) - 1);
        let mut all = v == (1u64 << (8 - n)) - 1;
        for &x in &b[1..n] { v = (v << 8) | x as u64; if x != 0xFF { all = false; } }
        Some((v, n as u64, all))
    };
    let (hl, n, _) = vint(4)?;
    if hl > 256 { return None; }
    let hdr = r.get(4 + n, hl as usize)?;
    let ext = if memmem::find(&hdr, b"webm").is_some() { "webm" } else { "mkv" };
    let seg = 4 + n + hl;
    if r.get(seg, 4)? != [0x18, 0x53, 0x80, 0x67] { return None; }
    let (sl, sn, unknown) = vint(seg + 4)?;
    if unknown {
        let end = greedy_end(r, seg + 4 + sn, 64 << 30);
        return part(end, ext);
    }
    let len = seg + 4 + sn + sl;
    if len > r.len { return None; }
    done(len, ext)
}

/// Length of an MPEG audio frame from its 4 header bytes.
pub fn mp3_frame_len(h: &[u8]) -> Option<usize> {
    if h.len() < 4 || h[0] != 0xFF || h[1] & 0xE0 != 0xE0 { return None; }
    let ver = (h[1] >> 3) & 3; let layer = (h[1] >> 1) & 3;
    let bi = (h[2] >> 4) as usize; let si = ((h[2] >> 2) & 3) as usize; let pad = ((h[2] >> 1) & 1) as usize;
    if ver == 1 || layer == 0 || bi == 0 || bi == 15 || si == 3 { return None; }
    const V1L1: [usize; 15] = [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448];
    const V1L2: [usize; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const V1L3: [usize; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2L1: [usize; 15] = [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256];
    const V2L23: [usize; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let br = 1000 * match (ver, layer) { (3, 3) => V1L1[bi], (3, 2) => V1L2[bi], (3, 1) => V1L3[bi], (_, 3) => V2L1[bi], _ => V2L23[bi] };
    let sr = match ver { 3 => [44100, 48000, 32000][si], 2 => [22050, 24000, 16000][si], _ => [11025, 12000, 8000][si] };
    let len = match layer { 3 => (12 * br / sr + pad) * 4, 2 => 144 * br / sr + pad, _ => (if ver == 3 { 144 } else { 72 }) * br / sr + pad };
    if len < 24 { None } else { Some(len) }
}

fn mp3(r: &Rd) -> Option<Carved> {
    let mut pos = 0u64;
    let h = r.get(0, 10)?;
    if &h[0..3] == b"ID3" {
        pos = 10 + (((h[6] as u64) << 21) | ((h[7] as u64) << 14) | ((h[8] as u64) << 7) | h[9] as u64);
        if h[5] & 0x10 != 0 { pos += 10; }
        // some writers pad after the tag
        let pad = r.get_upto(pos, 4096)?;
        let skip = pad.iter().position(|&c| c != 0).unwrap_or(pad.len());
        pos += skip as u64;
    }
    let mut frames = 0u64;
    let first = { let b = r.get(pos, 4)?; [b[0], b[1], b[2], b[3]] };
    let mut buf: Vec<u8> = Vec::new(); let mut buf_at = 0u64;
    loop {
        if pos + 4 > r.len { break; }
        if pos < buf_at || pos + 4 > buf_at + buf.len() as u64 {
            match r.get_upto(pos, 1 << 20) { Some(b) => { buf = b; buf_at = pos; } None => break }
            if buf.len() < 4 { break; }
        }
        let o = (pos - buf_at) as usize;
        let hd = &buf[o..o + 4];
        // same version, layer and sample rate through the file
        if hd[1] & 0xFE != first[1] & 0xFE || (hd[2] & 0x0C) != (first[2] & 0x0C) { break; }
        match mp3_frame_len(hd) { Some(l) => { pos += l as u64; frames += 1; } None => break }
        if pos > (2 << 30) { break; }
    }
    if frames < 24 { return None; }
    let mut end = pos.min(r.len);
    if let Some(t) = r.get(end, 3) { if &t == b"TAG" && end + 128 <= r.len { end += 128; } }
    done(end, "mp3")
}

fn ogg(r: &Rd) -> Option<Carved> {
    let mut pos = 0u64; let mut pages = 0;
    let first = r.get(0, 64)?;
    let ext = if memmem::find(&first, b"OpusHead").is_some() { "opus" } else { "ogg" };
    loop {
        let Some(h) = r.get(pos, 27) else { break };
        if &h[0..4] != b"OggS" || h[4] != 0 { break; }
        let n = h[26] as usize;
        let Some(seg) = r.get(pos + 27, n) else { break };
        pos += 27 + n as u64 + seg.iter().map(|&x| x as u64).sum::<u64>();
        pages += 1;
        if pos > (4u64 << 30) { break; }
    }
    if pages < 3 || pos > r.len { return None; }
    done(pos, ext)
}

fn crc8(d: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in d { c ^= b; for _ in 0..8 { c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 }; } }
    c
}

/// Parse a FLAC frame header at b[0]. Returns (header length, block size, coded number, variable blocking).
fn flac_frame(b: &[u8]) -> Option<(usize, u64, u64, bool)> {
    if b.len() < 16 || b[0] != 0xFF || b[1] & 0xFE != 0xF8 { return None; }
    let variable = b[1] & 1 != 0;
    let bsc = b[2] >> 4; let src = b[2] & 15;
    if bsc == 0 || src == 15 || b[3] & 1 != 0 || (b[3] >> 4) > 10 || matches!((b[3] >> 1) & 7, 3 | 7) { return None; }
    // UTF-8 style number
    let f = b[4];
    let n = if f & 0x80 == 0 { 1 } else { (f.leading_ones() as usize).clamp(2, 7) };
    if f & 0x80 != 0 && (f.leading_ones() < 2 || f.leading_ones() > 7) { return None; }
    let mut num = if n == 1 { f as u64 } else { (f as u64) & ((1u64 << (7 - n)) - 1) };
    for k in 1..n { if b[4 + k] & 0xC0 != 0x80 { return None; } num = (num << 6) | (b[4 + k] & 0x3F) as u64; }
    let mut p = 4 + n;
    let bs = match bsc { 1 => 192, 2..=5 => 576u64 << (bsc - 2), 6 => { p += 1; b[p - 1] as u64 + 1 } 7 => { p += 2; be16(b, p - 2) as u64 + 1 } _ => 256u64 << (bsc - 8) };
    match src { 12 => p += 1, 13 | 14 => p += 2, _ => {} }
    if p + 1 > b.len() || crc8(&b[..p]) != b[p] { return None; }
    Some((p + 1, bs, num, variable))
}

fn flac(r: &Rd) -> Option<Carved> {
    let mut pos = 4u64;
    let (mut total, mut min_frame, mut max_frame) = (0u64, 0u64, 0u64);
    for i in 0..1024 {
        let h = r.get(pos, 4)?;
        let ty = h[0] & 0x7F; if ty > 6 && ty != 127 { return None; }
        let len = ((h[1] as u64) << 16) | ((h[2] as u64) << 8) | h[3] as u64;
        if i == 0 {
            if ty != 0 || len < 34 { return None; }
            let si = r.get(pos + 4, 34)?;
            min_frame = ((si[4] as u64) << 16) | ((si[5] as u64) << 8) | si[6] as u64;
            max_frame = ((si[7] as u64) << 16) | ((si[8] as u64) << 8) | si[9] as u64;
            total = (((si[13] & 0x0F) as u64) << 32) | be32(&si, 14) as u64;
        }
        pos += 4 + len;
        if h[0] & 0x80 != 0 { break; }
    }
    let reach = if max_frame > 0 { max_frame + 64 } else { 1 << 20 };
    let mut samples = 0u64;
    let mut prev: Option<(u64, u64)> = None; // (number, block size)
    let mut frames = 0u64;
    loop {
        let Some(b) = r.get_upto(pos, reach as usize + 32) else { break };
        let Some((hl, bs, num, variable)) = flac_frame(&b) else { break };
        if let Some((pn, pbs)) = prev { if (variable && num != pn + pbs) || (!variable && num != pn + 1) { break; } }
        frames += 1;
        samples += bs;
        let last = total > 0 && samples >= total;
        // where does the next frame start?
        let mut next = None;
        if !last {
            let from = (hl + 2).max(min_frame.saturating_sub(1) as usize).min(b.len());
            let mut i = from;
            while let Some(k) = memchr::memchr(0xFF, &b[i..]) {
                let j = i + k;
                if let Some((_, _, n2, v2)) = flac_frame(&b[j..]) {
                    if v2 == variable && ((variable && n2 == num + bs) || (!variable && n2 == num + 1)) { next = Some(j); break; }
                }
                i = j + 1;
                if i >= b.len() { break; }
            }
        }
        match next {
            Some(j) => { pos += j as u64; prev = Some((num, bs)); }
            None => {
                // last frame: it ends with a checksum of itself
                let mut crc = 0u16;
                let start = (hl + 1).max(min_frame.saturating_sub(2) as usize);
                let mut end = None;
                for i in 0..b.len().saturating_sub(2) {
                    if i >= start && be16(&b, i) == crc { end = Some(i + 2); break; }
                    crc ^= (b[i] as u16) << 8;
                    for _ in 0..8 { crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 }; }
                }
                return match end {
                    Some(e) if frames >= 2 && (total == 0 || last) => done(pos + e as u64, "flac"),
                    Some(e) if frames >= 2 => part(pos + e as u64, "flac"),
                    _ if frames >= 8 => part(pos, "flac"),
                    _ => None,
                };
            }
        }
        if pos > (8u64 << 30) { break; }
    }
    if frames >= 8 { part(pos, "flac") } else { None }
}

fn asf(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 30)?;
    let hsize = le64(&h, 16);
    if !(30..(16 << 20)).contains(&hsize) { return None; }
    let hd = r.get(0, hsize as usize)?;
    const FP: [u8; 16] = [0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65];
    let i = memmem::find(&hd, &FP)?;
    if i + 48 > hd.len() { return None; }
    let size = le64(&hd, i + 40);
    if size < hsize || size > r.len { return None; }
    let video = memmem::find(&hd, &[0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11]).is_some();
    done(size, if video { "wmv" } else { "wma" })
}

fn ts(r: &Rd, psize: u64, lead: u64, ext: &'static str) -> Option<Carved> {
    let mut pos = 0u64;
    const N: usize = 4096;
    loop {
        let Some(b) = r.get_upto(pos, N * psize as usize) else { break };
        let mut k = 0usize; let mut stop = false;
        while (k + 1) * psize as usize <= b.len() {
            if b[k * psize as usize + lead as usize] != 0x47 { stop = true; break; }
            k += 1;
        }
        pos += k as u64 * psize;
        if stop || k == 0 { break; }
    }
    if pos < 64 * psize { return None; }
    done(pos, ext)
}

// ---------------------------------------------------------------- other exact formats

fn psd(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 26)?;
    let psb = be16(&h, 4) == 2;
    let ch = be16(&h, 12) as u64; let hh = be32(&h, 14) as u64; let w = be32(&h, 18) as u64; let depth = be16(&h, 22) as u64;
    if ch == 0 || ch > 56 || hh == 0 || w == 0 || hh > 300_000 || w > 300_000 || !matches!(depth, 1 | 8 | 16 | 32) { return None; }
    let mut pos = 26u64;
    pos += 4 + r.be32(pos)? as u64;
    pos += 4 + r.be32(pos)? as u64;
    if psb { pos += 8 + be64(&r.get(pos, 8)?, 0); } else { pos += 4 + r.be32(pos)? as u64; }
    let comp = be16(&r.get(pos, 2)?, 0);
    pos += 2;
    let row = (w * depth).div_ceil(8);
    match comp {
        0 => pos += ch * hh * row,
        1 => {
            let n = (ch * hh) as usize; let sz = if psb { 4 } else { 2 };
            if n > (64 << 20) { return None; }
            let t = r.get(pos, n * sz)?;
            pos += (n * sz) as u64;
            for i in 0..n { pos += if psb { be32(&t, i * 4) as u64 } else { be16(&t, i * 2) as u64 }; }
        }
        _ => return part(greedy_end(r, pos, 4 << 30), if psb { "psb" } else { "psd" }),
    }
    if pos > r.len { return None; }
    done(pos, if psb { "psb" } else { "psd" })
}

fn sqlite(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 100)?;
    let mut ps = be16(&h, 16) as u64; if ps == 1 { ps = 65536; }
    if ps < 512 || !ps.is_power_of_two() { return None; }
    let pages = be32(&h, 28) as u64;
    if pages == 0 || be32(&h, 24) != be32(&h, 92) { return None; }
    let len = ps * pages;
    if len > r.len { return None; }
    done(len, "sqlite")
}

fn raf(r: &Rd) -> Option<Carved> {
    let h = r.get(0, 108)?;
    let mut end = 0u64;
    for o in [84usize, 92, 100] { end = end.max(be32(&h, o) as u64 + be32(&h, o + 4) as u64); }
    if end < 4096 || end > r.len { return None; }
    let model = String::from_utf8_lossy(&h[28..60]).trim_end_matches('\0').to_string();
    Some(Carved { len: end, ext: "raf", complete: true, date: None, tag: clean_tag(&model) })
}

/// For formats that do not store their length: stop at the next file start or at a long empty stretch.
fn greedy_end(r: &Rd, from: u64, max: u64) -> u64 {
    let limit = r.len.min(from.saturating_add(max));
    // the file starts at a sector boundary of the drive, so `base` is sector aligned
    let mut pos = from.div_ceil(512) * 512;
    let mut zeros = 0u64;
    const CH: usize = 1 << 20;
    while pos < limit {
        let Some(b) = r.get_upto(pos, CH) else { break };
        for (i, s) in b.chunks(512).enumerate() {
            let at = pos + (i * 512) as u64;
            if at >= limit { return limit; }
            if s.iter().all(|&c| c == 0) { zeros += 1; if zeros >= 16 { return at - 15 * 512; } continue; }
            zeros = 0;
            if s.len() >= 16 { if let Some(k) = detect(s) { if !matches!(k, Kind::Mp3 | Kind::Ts | Kind::M2ts | Kind::Bmp) { return at; } } }
        }
        pos += b.len() as u64;
        if b.len() < CH { break; }
    }
    limit.min(r.len)
}

/// Measure the file that starts at `off`. None: not really a file of this kind.
pub fn carve(src: &dyn Source, off: u64, kind: Kind) -> Option<Carved> {
    let r = Rd { src, base: off, len: src.size().saturating_sub(off) };
    let c = match kind {
        Kind::Jpeg => jpeg(&r),
        Kind::Png => png(&r),
        Kind::Gif => gif(&r),
        Kind::Bmp => bmp(&r),
        Kind::Tiff => tiff(&r, false),
        Kind::Rw2 => tiff(&r, true),
        Kind::Bmff => bmff(&r),
        Kind::Riff => riff(&r),
        Kind::Pdf => pdf(&r),
        Kind::Zip => zip(&r),
        Kind::Ole => ole(&r),
        Kind::SevenZ => sevenz(&r),
        Kind::Rar => rar(&r),
        Kind::Mkv => mkv(&r),
        Kind::Mp3 => mp3(&r),
        Kind::Ogg => ogg(&r),
        Kind::Flac => flac(&r),
        Kind::Asf => asf(&r),
        Kind::Ts => ts(&r, 188, 0, "ts"),
        Kind::M2ts => ts(&r, 192, 4, "mts"),
        Kind::Psd => psd(&r),
        Kind::Sqlite => sqlite(&r),
        Kind::Raf => raf(&r),
        Kind::Djvu => { let h = r.get(0, 16)?; let l = be32(&h, 8) as u64 + 12; if l > r.len || l < 32 { None } else { done(l, "djvu") } }
        Kind::Aiff => { let h = r.get(0, 12)?; let l = be32(&h, 4) as u64 + 8; if l > r.len || l < 64 { None } else { done(l + (l & 1), "aif") } }
        Kind::Dff => { let h = r.get(0, 16)?; let l = be64(&h, 4).checked_add(12)?; if l > r.len || l < 64 { None } else { done(l, "dff") } }
        Kind::Dsf => { let h = r.get(0, 28)?; let l = le64(&h, 12); if l > r.len || l < 92 { None } else { done(l, "dsf") } }
        Kind::Ape => {
            let h = r.get(0, 52)?;
            let l = le32(&h, 8) as u64 + le32(&h, 12) as u64 + le32(&h, 16) as u64 + le32(&h, 20) as u64 + (le32(&h, 24) as u64 | ((le32(&h, 28) as u64) << 32)) + le32(&h, 32) as u64;
            if l > r.len || l < 128 { None } else { done(l, "ape") }
        }
        Kind::Pst => {
            let h = r.get(0, 192)?;
            let ver = le16(&h, 10);
            let l = if ver >= 21 { le64(&h, 184) } else { le32(&h, 168) as u64 };
            if l > r.len || l < 512 { None } else { done(l, "pst") }
        }
    }?;
    if c.len == 0 || c.len > r.len { return None; }
    Some(c)
}
