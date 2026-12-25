//! Partition tables (MBR, GPT) and file-system detection.
use crate::source::{get, Source};
use crate::util::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FsKind { ExFat, Ntfs, Fat12, Fat16, Fat32, Unknown }

impl FsKind {
    pub fn name(&self) -> &'static str {
        match self { FsKind::ExFat => "exFAT", FsKind::Ntfs => "NTFS", FsKind::Fat12 => "FAT12", FsKind::Fat16 => "FAT16", FsKind::Fat32 => "FAT32", FsKind::Unknown => "?" }
    }
}

#[derive(Clone, Debug)]
pub struct Partition { pub index: usize, pub start: u64, pub len: u64, pub fs: FsKind, pub label: String }

pub fn detect_fs(b: &[u8]) -> FsKind {
    if b.len() < 512 { return FsKind::Unknown; }
    if &b[3..11] == b"NTFS    " { return FsKind::Ntfs; }
    if &b[3..11] == b"EXFAT   " { return FsKind::ExFat; }
    if b[510] != 0x55 || b[511] != 0xAA { return FsKind::Unknown; }
    if b[0] != 0xEB && b[0] != 0xE9 { return FsKind::Unknown; }
    let bps = le16(b, 11) as u64;
    let spc = b[13] as u64;
    let reserved = le16(b, 14) as u64;
    let nfats = b[16] as u64;
    if ![512u64, 1024, 2048, 4096].contains(&bps) || spc == 0 || !spc.is_power_of_two() || reserved == 0 || nfats == 0 || nfats > 2 { return FsKind::Unknown; }
    let root_ents = le16(b, 17) as u64;
    let total = if le16(b, 19) != 0 { le16(b, 19) as u64 } else { le32(b, 32) as u64 };
    let fatsz = if le16(b, 22) != 0 { le16(b, 22) as u64 } else { le32(b, 36) as u64 };
    if total == 0 || fatsz == 0 { return FsKind::Unknown; }
    let root_secs = (root_ents * 32).div_ceil(bps);
    let meta = reserved + nfats * fatsz + root_secs;
    if meta >= total { return FsKind::Unknown; }
    let clusters = (total - meta) / spc;
    if clusters < 4085 { FsKind::Fat12 } else if clusters < 65525 { FsKind::Fat16 } else { FsKind::Fat32 }
}

fn fs_at(src: &dyn Source, off: u64) -> FsKind {
    get(src, off, 512).map(|b| detect_fs(&b)).unwrap_or(FsKind::Unknown)
}

/// Find the volumes inside a disk or image. A source that is itself one volume gives one entry starting at 0.
pub fn probe(src: &dyn Source) -> Vec<Partition> {
    let size = src.size();
    let mut out = Vec::new();
    let Some(s0) = get(src, 0, 512) else { return out };
    let fs0 = detect_fs(&s0);
    if fs0 != FsKind::Unknown {
        out.push(Partition { index: 0, start: 0, len: size, fs: fs0, label: String::new() });
        return out;
    }
    if s0[510] == 0x55 && s0[511] == 0xAA {
        let mut gpt = false;
        for i in 0..4 { if s0[446 + i * 16 + 4] == 0xEE { gpt = true; } }
        if gpt {
            for ss in [512u64, 4096] {
                let Some(h) = get(src, ss, 512) else { continue };
                if &h[0..8] != b"EFI PART" { continue; }
                let ent_lba = le64(&h, 72); let n = le32(&h, 80).min(256) as u64; let esz = le32(&h, 84) as u64;
                if !(128..=512).contains(&esz) { continue; }
                let Some(tbl) = get(src, ent_lba * ss, (n * esz) as usize) else { continue };
                for i in 0..n as usize {
                    let e = &tbl[i * esz as usize..(i + 1) * esz as usize];
                    if e[0..16].iter().all(|&x| x == 0) { continue; }
                    let first = le64(e, 32) * ss; let last = le64(e, 40) * ss;
                    if first >= size || last < first { continue; }
                    let name = utf16le(&e[56..128]).trim_end_matches('\0').to_string();
                    out.push(Partition { index: out.len(), start: first, len: (last - first + ss).min(size - first), fs: fs_at(src, first), label: name });
                }
                if !out.is_empty() { return out; }
            }
        }
        // classic MBR, with extended partitions
        let mut todo: Vec<(u64, u64)> = vec![(0, 0)]; // (table offset, extended base)
        let mut guard = 0;
        while let Some((tbl_off, ext_base)) = todo.pop() {
            guard += 1; if guard > 64 { break; }
            let Some(s) = get(src, tbl_off, 512) else { continue };
            if s[510] != 0x55 || s[511] != 0xAA { continue; }
            for i in 0..4 {
                let e = &s[446 + i * 16..462 + i * 16];
                let ty = e[4]; let lba = le32(e, 8) as u64 * 512; let cnt = le32(e, 12) as u64 * 512;
                if ty == 0 || cnt == 0 { continue; }
                if ty == 0x05 || ty == 0x0F || ty == 0x85 {
                    let base = if ext_base == 0 { lba } else { ext_base };
                    let off = if ext_base == 0 { lba } else { ext_base + lba };
                    if off < size { todo.push((off, base)); }
                } else {
                    let start = tbl_off + lba;
                    if start >= size { continue; }
                    out.push(Partition { index: out.len(), start, len: cnt.min(size - start), fs: fs_at(src, start), label: format!("type {:02X}", ty) });
                }
            }
        }
        out.retain(|p| p.len >= 4096);
        out.sort_by_key(|p| p.start);
        for (i, p) in out.iter_mut().enumerate() { p.index = i; }
    }
    out
}
