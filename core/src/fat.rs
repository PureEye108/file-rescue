//! FAT12 / FAT16 / FAT32: list files, find deleted ones, rebuild from old folder data.
use crate::model::*;
use crate::parts::{detect_fs, FsKind};
use crate::scan::Progress;
use crate::source::{get, read_lossy, Source};
use crate::util::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

pub struct Fat {
    pub kind: FsKind,
    pub bps: u64,
    pub cs: u64,
    pub data_off: u64,
    pub cluster_count: u32,
    pub root_cluster: u32,
    pub root_off: u64,
    pub root_len: u64,
    pub fat: Vec<u32>,
    pub label: String,
    pub dir_paths: HashMap<u32, String>,
}

#[derive(Clone, Debug)]
pub struct DirEnt { pub name: String, pub deleted: bool, pub is_dir: bool, pub cluster: u32, pub size: u64, pub modified: Option<i64> }

/// Parse raw folder data. Returns (entries, cluster of "..", reached end marker).
pub fn parse_dir(d: &[u8], fat32: bool) -> (Vec<DirEnt>, Option<u32>, bool) {
    let mut out = Vec::new();
    let mut dotdot = None;
    let mut lfn: Vec<Vec<u16>> = Vec::new();
    let mut lfn_sum: Option<u8> = None;
    let mut i = 0usize;
    while i + 32 <= d.len() {
        let e = &d[i..i + 32];
        i += 32;
        if e[0] == 0 { return (out, dotdot, true); }
        let attr = e[11];
        if attr & 0x3F == 0x0F {
            if lfn_sum != Some(e[13]) { lfn.clear(); lfn_sum = Some(e[13]); }
            let mut part = Vec::with_capacity(13);
            for &o in &[1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30] {
                let u = le16(e, o);
                if u == 0 || u == 0xFFFF { break; }
                part.push(u);
            }
            lfn.push(part);
            continue;
        }
        let deleted = e[0] == 0xE5;
        let have_lfn = !lfn.is_empty();
        let long: Option<String> = if have_lfn {
            let mut u: Vec<u16> = Vec::new();
            for p in lfn.iter().rev() { u.extend_from_slice(p); }
            String::from_utf16(&u).ok().filter(|s| !s.is_empty())
        } else { None };
        let sum_ok = if have_lfn && !deleted {
            let mut s = 0u8; for k in 0..11 { s = (s >> 1).wrapping_add((s & 1) << 7).wrapping_add(e[k]); }
            Some(s) == lfn_sum
        } else { true };
        lfn.clear(); lfn_sum = None;
        if attr & 0x08 != 0 { continue; } // volume label
        // sanity of a short entry
        if e[1..11].iter().any(|&c| c < 0x20 && c != 0x05) || attr & 0xC0 != 0 { continue; }
        let base_raw = &e[0..8]; let ext_raw = &e[8..11];
        if &e[0..11] == b".          " { continue; }
        if &e[0..11] == b"..         " { dotdot = Some(((le16(e, 20) as u32) << 16 | le16(e, 26) as u32) & if fat32 { 0x0FFF_FFFF } else { 0xFFFF }); continue; }
        let conv = |raw: &[u8], lower: bool| -> String {
            let s: String = raw.iter().map(|&c| if c >= 0x80 { '_' } else { c as char }).collect::<String>().trim_end().to_string();
            if lower { s.to_ascii_lowercase() } else { s }
        };
        let mut base = conv(base_raw, e[12] & 0x08 != 0);
        if deleted { let mut c: Vec<char> = base.chars().collect(); if !c.is_empty() { c[0] = '_'; } base = c.into_iter().collect(); }
        else if e[0] == 0x05 { base.replace_range(0..1, "\u{E5}"); }
        let ext = conv(ext_raw, e[12] & 0x10 != 0);
        let short = if ext.is_empty() { base } else { format!("{}.{}", base, ext) };
        let name = match long { Some(l) if sum_ok => l, _ => short };
        if name.is_empty() { continue; }
        let hi = if fat32 { (le16(e, 20) as u32) << 16 } else { 0 };
        out.push(DirEnt { name, deleted, is_dir: attr & 0x10 != 0, cluster: hi | le16(e, 26) as u32, size: le32(e, 28) as u64, modified: dos_to_unix(le16(e, 24), le16(e, 22), None) });
    }
    (out, dotdot, false)
}

impl Fat {
    pub fn open(src: &dyn Source) -> Option<Fat> {
        let mut b = get(src, 0, 512)?;
        let mut kind = detect_fs(&b);
        if !matches!(kind, FsKind::Fat12 | FsKind::Fat16 | FsKind::Fat32) {
            // FAT32 keeps a copy of the boot sector at sector 6
            b = get(src, 6 * 512, 512)?;
            kind = detect_fs(&b);
            if kind != FsKind::Fat32 { return None; }
        }
        let bps = le16(&b, 11) as u64; let spc = b[13] as u64;
        let reserved = le16(&b, 14) as u64; let nfats = b[16] as u64;
        let root_ents = le16(&b, 17) as u64;
        let total = if le16(&b, 19) != 0 { le16(&b, 19) as u64 } else { le32(&b, 32) as u64 };
        let fatsz = if le16(&b, 22) != 0 { le16(&b, 22) as u64 } else { le32(&b, 36) as u64 };
        let root_len = root_ents * 32;
        let root_off = (reserved + nfats * fatsz) * bps;
        let data_off = root_off + root_len.div_ceil(bps) * bps;
        let cs = bps * spc;
        if data_off >= src.size() { return None; }
        // a damaged number must not promise more clusters than the drive and the table can hold
        let entry_bits = match kind { FsKind::Fat12 => 12, FsKind::Fat16 => 16, _ => 32 };
        let cluster_count = ((total * bps).saturating_sub(data_off) / cs).min((src.size() - data_off).div_ceil(cs)).min((fatsz * bps * 8 / entry_bits).saturating_sub(2)) as u32;
        if cluster_count == 0 { return None; }
        let fat_bytes = (fatsz * bps).min((cluster_count as u64 + 2) * 4 + bps).min(1 << 30) as usize;
        let mut raw = vec![0u8; fat_bytes];
        read_lossy(src, reserved * bps, &mut raw);
        let n = cluster_count as usize + 2;
        let mut fat = vec![0u32; n];
        for c in 0..n {
            fat[c] = match kind {
                FsKind::Fat12 => { let o = c + c / 2; if o + 1 >= raw.len() { 0 } else { let v = le16(&raw, o); (if c & 1 == 1 { v >> 4 } else { v & 0xFFF }) as u32 } }
                FsKind::Fat16 => if c * 2 + 2 > raw.len() { 0 } else { le16(&raw, c * 2) as u32 },
                _ => if c * 4 + 4 > raw.len() { 0 } else { le32(&raw, c * 4) & 0x0FFF_FFFF },
            };
        }
        let root_cluster = if kind == FsKind::Fat32 { le32(&b, 44) } else { 0 };
        Some(Fat { kind, bps, cs, data_off, cluster_count, root_cluster, root_off, root_len, fat, label: String::new(), dir_paths: HashMap::new() })
    }

    /// An old volume of which only folder data is left.
    pub fn from_layout(cs: u64, data_off: u64, src_size: u64) -> Fat {
        let n = (src_size.saturating_sub(data_off) / cs).min(0x0FFF_FFF0) as u32;
        Fat { kind: FsKind::Fat32, bps: 512, cs, data_off, cluster_count: n, root_cluster: 0, root_off: 0, root_len: 0, fat: vec![0; n as usize + 2], label: String::new(), dir_paths: HashMap::new() }
    }

    #[inline] pub fn valid(&self, c: u32) -> bool { c >= 2 && (c as usize) < self.fat.len() }
    #[inline] pub fn cluster_off(&self, c: u32) -> u64 { self.data_off + (c as u64 - 2) * self.cs }
    fn eoc(&self, v: u32) -> bool { match self.kind { FsKind::Fat12 => v >= 0xFF8, FsKind::Fat16 => v >= 0xFFF8, _ => v >= 0x0FFF_FFF8 } }
    pub fn offset_alloc(&self, off: u64) -> bool {
        if off < self.data_off { return true; }
        let c = (off - self.data_off) / self.cs + 2;
        self.fat.get(c as usize).map_or(false, |&v| v != 0)
    }
    pub fn cluster_at(&self, off: u64) -> Option<u32> {
        if off < self.data_off || (off - self.data_off) % self.cs != 0 { return None; }
        let c = (off - self.data_off) / self.cs + 2;
        if (c as usize) < self.fat.len() { Some(c as u32) } else { None }
    }

    fn chain(&self, first: u32, max: usize) -> Vec<u32> {
        let mut v = Vec::new(); let mut c = first;
        while self.valid(c) && v.len() < max {
            v.push(c);
            let n = self.fat[c as usize];
            if self.eoc(n) || n == c { break; }
            c = n;
        }
        v
    }

    /// Clusters of a deleted file: the start cluster and the free clusters after it.
    fn guess(&self, first: u32, need: usize, notes: &mut u16) -> Vec<u32> {
        let mut v = Vec::new();
        if !self.valid(first) { return v; }
        v.push(first);
        let mut c = first as usize + 1;
        while v.len() < need && c < self.fat.len() {
            if self.fat[c] == 0 { v.push(c as u32); } else { *notes |= NOTE_FRAG_GUESS; }
            c += 1;
        }
        if v.len() < need { *notes |= NOTE_INCOMPLETE; }
        v
    }

    fn to_runs(&self, clusters: &[u32], size: u64) -> Vec<Extent> {
        let mut runs: Vec<Extent> = Vec::new();
        let mut i = 0;
        while i < clusters.len() {
            let mut j = i;
            while j + 1 < clusters.len() && clusters[j + 1] == clusters[j] + 1 { j += 1; }
            runs.push(Extent { offset: self.cluster_off(clusters[i]), len: (j - i + 1) as u64 * self.cs });
            i = j + 1;
        }
        let mut left = size;
        for r in runs.iter_mut() { if r.len > left { r.len = left; } left -= r.len; }
        runs.retain(|r| r.len > 0);
        runs
    }

    fn make_entry(&self, e: &DirEnt, path: &str, deleted: bool, origin: Origin) -> Entry {
        let mut notes = 0u16; let mut chance = Chance::Good;
        let need = e.size.div_ceil(self.cs) as usize;
        let clusters = if e.size == 0 { Vec::new() }
            else if deleted {
                let v = self.guess(e.cluster, need, &mut notes);
                if v.is_empty() || self.fat[e.cluster as usize] != 0 { notes |= NOTE_REUSED; chance = Chance::Poor; }
                else if notes & (NOTE_FRAG_GUESS | NOTE_INCOMPLETE) != 0 { chance = Chance::Partial; }
                v
            } else {
                let v = self.chain(e.cluster, need);
                if v.len() < need { notes |= NOTE_INCOMPLETE; }
                v
            };
        Entry { name: e.name.clone(), path: path.to_string(), size: e.size, deleted, modified: e.modified, origin, chance, notes,
            data: if e.size == 0 { DataLoc::None } else { DataLoc::Runs { runs: self.to_runs(&clusters, e.size), init_size: e.size, comp_unit: 0 } } }
    }

    fn read_clusters(&self, src: &dyn Source, cl: &[u32]) -> Vec<u8> {
        let mut d = vec![0u8; cl.len() * self.cs as usize];
        for (i, &c) in cl.iter().enumerate() { let o = i * self.cs as usize; read_lossy(src, self.cluster_off(c), &mut d[o..o + self.cs as usize]); }
        d
    }

    /// Could this entry really be one? Random data must practically never pass.
    fn sound_entry(&self, e: &[u8]) -> bool {
        if e[11] == 0x0F { return e[12] == 0 && e[26] == 0 && e[27] == 0 && (e[0] == 0xE5 || (1..=20).contains(&(e[0] & 0x3F))); }
        let date = |v: u16| (1..=12).contains(&((v >> 5) & 15)) && v & 31 != 0;
        let time = |v: u16| v >> 11 < 24 && (v >> 5) & 63 < 60 && v & 31 < 30;
        let cluster = if self.kind == FsKind::Fat32 { (le16(e, 20) as u32) << 16 } else { 0 } | le16(e, 26) as u32;
        let size = le32(e, 28);
        e[0] != b'.' && e[..11].iter().skip(if e[0] == 5 || e[0] == 0xE5 { 1 } else { 0 }).all(|&c| c >= 0x20 && !c.is_ascii_lowercase() && !b"\"*+,./:;<=>?[\\]|".contains(&c))
            && e[11] & 0xC8 == 0 && e[12] & !0x18 == 0 && e[13] < 200
            && date(le16(e, 24)) && time(le16(e, 22)) && (le16(e, 16) == 0 || date(le16(e, 16))) && time(le16(e, 14))
            && (cluster == 0 || self.valid(cluster)) && (cluster != 0 || size == 0) && (e[11] & 0x10 == 0 || size == 0)
    }

    /// Could this be the middle of a folder? Every entry must make sense, and after the last one there are only zeros.
    fn looks_like_more(&self, d: &[u8]) -> bool {
        let mut n = 0; let mut end = false;
        for e in d.chunks_exact(32) {
            if e[0] == 0 { end = true; if e.iter().any(|&b| b != 0) { return false; } continue; }
            if end || !self.sound_entry(e) { return false; }
            n += 1;
        }
        n > 0
    }

    /// Read the data of a folder whose chain is gone: its further pieces are in later free clusters.
    fn read_deleted_dir(&self, src: &dyn Source, first: u32) -> Vec<u8> {
        let mut d = self.read_clusters(src, &[first]);
        let mut c = first as usize + 1;
        let mut looked = 0;
        while c < self.fat.len() && looked < 120_000 && d.len() < (4 << 20) {
            if d.chunks_exact(32).rev().take((self.cs / 32) as usize).any(|e| e[0] == 0) { break; }
            if self.fat[c] != 0 { c += 1; continue; }
            looked += 1;
            if get(src, self.cluster_off(c as u32), (self.cs as usize).min(2048)).map_or(false, |h| self.looks_like_more(&h)) { d.extend(self.read_clusters(src, &[c as u32])); }
            c += 1;
        }
        d
    }

    pub fn scan(&mut self, src: &dyn Source, prog: &Progress) -> Vec<Entry> {
        let fat32 = self.kind == FsKind::Fat32;
        let mut out = Vec::new();
        let mut visited: HashSet<u32> = HashSet::new();
        // (cluster or 0 for a fixed root, path, deleted)
        let mut stack: Vec<(u32, String, bool)> = vec![(if fat32 { self.root_cluster } else { 0 }, String::new(), false)];
        while let Some((c, path, del)) = stack.pop() {
            if prog.cancelled() { break; }
            let data = if c == 0 { let mut d = vec![0u8; self.root_len as usize]; read_lossy(src, self.root_off, &mut d); d }
                else {
                    if !visited.insert(c) { continue; }
                    self.dir_paths.insert(c, path.clone());
                    if del { self.read_deleted_dir(src, c) } else { let cl = self.chain(c, ((4u64 << 20) / self.cs + 1) as usize); self.read_clusters(src, &cl) }
                };
            let (mut ents, _, _) = parse_dir(&data, fat32);
            guess_first_letters(&mut ents);
            for e in ents {
                let deleted = e.deleted || del;
                if e.is_dir {
                    if self.valid(e.cluster) && !(deleted && self.fat[e.cluster as usize] != 0) {
                        let p = if path.is_empty() { e.name.clone() } else { format!("{}/{}", path, e.name) };
                        stack.push((e.cluster, p, deleted));
                    }
                } else {
                    if e.size > 0 && !self.valid(e.cluster) { continue; }
                    out.push(self.make_entry(&e, &path, deleted, Origin::FileSystem));
                    prog.found.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        out
    }

    /// Folders found loose on the drive (start with "." and ".." entries): rebuild their files.
    pub fn build_lost(&self, src: &dyn Source, offsets: &[u64]) -> Vec<Entry> {
        let fat32 = self.kind == FsKind::Fat32;
        let mut dirs: HashMap<u32, (Vec<DirEnt>, Option<u32>)> = HashMap::new();
        for &off in offsets {
            let Some(c) = self.cluster_at(off) else { continue };
            if self.dir_paths.contains_key(&c) || dirs.contains_key(&c) { continue; }
            let data = self.read_deleted_dir(src, c);
            let (ents, dd, _) = parse_dir(&data, fat32);
            dirs.insert(c, (ents, dd));
        }
        let mut names: HashMap<u32, String> = HashMap::new();
        for (_, (ents, _)) in dirs.iter() { for e in ents { if e.is_dir && dirs.contains_key(&e.cluster) { names.insert(e.cluster, e.name.clone()); } } }
        let path_of = |c: u32| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut cur = c;
            for _ in 0..32 {
                parts.push(names.get(&cur).cloned().unwrap_or_else(|| format!("Folder at cluster {}", cur)));
                match dirs.get(&cur).and_then(|d| d.1) {
                    Some(p) if p != cur && dirs.contains_key(&p) => cur = p,
                    Some(p) if self.dir_paths.contains_key(&p) => { let s = &self.dir_paths[&p]; if !s.is_empty() { parts.push(s.clone()); } parts.reverse(); return parts.join("/"); }
                    _ => break,
                }
            }
            parts.push("Lost folders".to_string());
            parts.reverse();
            parts.join("/")
        };
        let mut out = Vec::new();
        for (&c, (ents, _)) in dirs.iter() {
            let path = path_of(c);
            for e in ents {
                if e.is_dir || (e.size > 0 && !self.valid(e.cluster)) || e.size > src.size() { continue; }
                out.push(self.make_entry(e, &path, true, Origin::LostIndex));
            }
        }
        out
    }
}

/// Does this cluster start look like a sub-folder ("." then "..")?
pub fn looks_like_dir(b: &[u8]) -> bool {
    b.len() >= 64 && &b[0..11] == b".          " && b[11] & 0x10 != 0 && &b[32..43] == b"..         " && b[43] & 0x10 != 0
}

/// A deleted short name has lost its first letter ("_SC_0012.JPG"). Camera files in one folder share
/// their prefix, so a neighbour with the same shape ("DSC_0015.JPG") tells what the letter was.
pub fn guess_first_letters(ents: &mut [DirEnt]) {
    let shape = |n: &str| -> String { n.chars().skip(1).map(|c| if c.is_ascii_digit() { '0' } else { c }).collect() };
    let models: Vec<(String, char)> = ents.iter().filter(|e| !e.name.starts_with('_'))
        .filter_map(|e| e.name.chars().next().map(|c| (format!("{}{}", e.is_dir as u8, shape(&e.name)), c))).collect();
    for e in ents.iter_mut() {
        if !e.deleted || !e.name.starts_with('_') { continue; }
        let sh = format!("{}{}", e.is_dir as u8, shape(&e.name));
        let mut found: Option<char> = None; let mut clash = false;
        for (m, c) in &models { if *m == sh { match found { None => found = Some(*c), Some(f) if f != *c => clash = true, _ => {} } } }
        if let (Some(c), false) = (found, clash) { e.name.replace_range(0..1, &c.to_string()); }
    }
}
