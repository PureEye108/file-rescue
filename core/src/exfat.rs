//! exFAT: list files, find deleted ones, and rebuild names from old folder data.
use crate::model::*;
use crate::scan::Progress;
use crate::source::{get, Source};
use crate::util::*;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

pub struct ExFat {
    pub bps: u64,
    pub cs: u64,
    pub fat_off: u64,
    pub heap_off: u64,
    pub cluster_count: u32,
    pub root_cluster: u32,
    pub label: String,
    pub bitmap: Vec<u8>,
    pub used_backup_boot: bool,
    /// The layout was worked out from the data; there is no table to follow.
    pub inferred: bool,
    /// absolute offsets of the entry sets seen while walking the folders
    pub seen_sets: HashSet<u64>,
    /// (start, end, path) of the space of every folder that was walked
    pub dir_ranges: Vec<(u64, u64, String)>,
}

#[derive(Clone, Debug)]
pub struct SetInfo {
    pub deleted: bool,
    pub is_dir: bool,
    pub name: String,
    pub first_cluster: u32,
    pub size: u64,
    pub valid_len: u64,
    pub no_fat_chain: bool,
    pub modified: Option<i64>,
    pub len_bytes: usize,
    pub checksum_ok: bool,
}

/// Parse one file entry set starting at b[0]. Accepts live (0x85) and deleted (0x05) sets.
pub fn parse_set(b: &[u8]) -> Option<SetInfo> {
    if b.len() < 96 || b[0] & 0x7F != 0x05 { return None; }
    let sc = b[1] as usize;
    if !(2..=18).contains(&sc) || b.len() < (sc + 1) * 32 { return None; }
    if b[32] & 0x7F != 0x40 { return None; }
    if (b[0] & 0x80) != (b[32] & 0x80) { return None; }
    let deleted = b[0] & 0x80 == 0;
    let name_len = b[35] as usize;
    if name_len == 0 { return None; }
    let need = name_len.div_ceil(15);
    if need > sc - 1 { return None; }
    let mut units: Vec<u16> = Vec::with_capacity(name_len);
    for k in 0..need {
        let e = &b[(2 + k) * 32..(3 + k) * 32];
        if e[0] & 0x7F != 0x41 { return None; }
        for j in 0..15 { if units.len() < name_len { units.push(le16(e, 2 + j * 2)); } }
    }
    if units.iter().any(|&u| u < 0x20 || u == b'/' as u16 || u == b'\\' as u16 || u == b':' as u16 || u == b'*' as u16
        || u == b'?' as u16 || u == b'"' as u16 || u == b'<' as u16 || u == b'>' as u16 || u == b'|' as u16) { return None; }
    let name = String::from_utf16(&units).ok()?;
    // checksum over the whole set, with the "in use" bits as they were when written
    let mut sum: u16 = 0;
    for i in 0..(sc + 1) * 32 {
        if i == 2 || i == 3 { continue; }
        let mut v = b[i];
        if i % 32 == 0 { v |= 0x80; }
        sum = (if sum & 1 != 0 { 0x8000u16 } else { 0 }).wrapping_add(sum >> 1).wrapping_add(v as u16);
    }
    let checksum_ok = sum == le16(b, 2);
    let attrs = le16(b, 4);
    let ts = le32(b, 12);
    let off = b[23];
    let q = if off & 0x80 != 0 { let v = (off & 0x7F) as i32; Some(if v >= 64 { v - 128 } else { v }) } else { None };
    let modified = dos_to_unix((ts >> 16) as u16, (ts & 0xFFFF) as u16, q);
    let flags = b[33];
    Some(SetInfo {
        deleted,
        is_dir: attrs & 0x10 != 0,
        name,
        first_cluster: le32(b, 52),
        size: le64(b, 56),
        valid_len: le64(b, 40),
        no_fat_chain: flags & 2 != 0,
        modified,
        len_bytes: (sc + 1) * 32,
        checksum_ok,
    })
}

struct DirJob { first: u32, size: u64, nofat: bool, path: String, deleted: bool, root: bool }

impl ExFat {
    fn from_boot(b: &[u8], src_size: u64) -> Option<ExFat> {
        if b.len() < 512 || &b[3..11] != b"EXFAT   " { return None; }
        let bps_shift = b[108]; let spc_shift = b[109];
        if !(9..=12).contains(&bps_shift) || spc_shift > 25 - bps_shift { return None; }
        let bps = 1u64 << bps_shift;
        let cs = bps << spc_shift;
        let fat_off = le32(b, 80) as u64 * bps;
        let heap_off = le32(b, 88) as u64 * bps;
        let cluster_count = le32(b, 92);
        let root_cluster = le32(b, 96);
        if fat_off == 0 || heap_off <= fat_off || cluster_count == 0 || root_cluster < 2 { return None; }
        if heap_off >= src_size { return None; }
        // a damaged number must not promise more clusters than the drive can hold
        let cluster_count = (cluster_count as u64).min((src_size - heap_off).div_ceil(cs)) as u32;
        Some(ExFat { bps, cs, fat_off, heap_off, cluster_count, root_cluster, label: String::new(), bitmap: Vec::new(),
            used_backup_boot: false, inferred: false, seen_sets: HashSet::new(), dir_ranges: Vec::new() })
    }

    /// An old volume of which only folder data is left.
    pub fn from_layout(cs: u64, heap_off: u64, src_size: u64) -> ExFat {
        ExFat { bps: 512, cs, fat_off: 0, heap_off, cluster_count: (src_size.saturating_sub(heap_off) / cs).min(u32::MAX as u64 - 16) as u32, root_cluster: 0,
            label: String::new(), bitmap: Vec::new(), used_backup_boot: false, inferred: true, seen_sets: HashSet::new(), dir_ranges: Vec::new() }
    }

    pub fn open(src: &dyn Source) -> Option<ExFat> {
        if let Some(b) = get(src, 0, 512) { if let Some(x) = Self::from_boot(&b, src.size()) { return Some(x); } }
        for bps in [512u64, 4096] {
            if let Some(b) = get(src, 12 * bps, 512) {
                if let Some(mut x) = Self::from_boot(&b, src.size()) { if x.bps == bps { x.used_backup_boot = true; return Some(x); } }
            }
        }
        None
    }

    #[inline] pub fn valid_cluster(&self, c: u32) -> bool { c >= 2 && (c as u64) < self.cluster_count as u64 + 2 }
    #[inline] pub fn cluster_off(&self, c: u32) -> u64 { self.heap_off + (c as u64 - 2) * self.cs }
    #[inline] pub fn is_alloc(&self, c: u32) -> bool {
        let i = (c - 2) as usize;
        self.bitmap.get(i / 8).map_or(false, |b| b & (1 << (i % 8)) != 0)
    }
    /// Is this byte offset inside space that the current file table marks as used?
    pub fn offset_alloc(&self, off: u64) -> bool {
        if off < self.heap_off { return true; }
        let c = (off - self.heap_off) / self.cs + 2;
        if c >= self.cluster_count as u64 + 2 { return false; }
        self.is_alloc(c as u32)
    }

    fn fat(&self, src: &dyn Source, c: u32) -> Option<u32> {
        let b = get(src, self.fat_off + c as u64 * 4, 4)?;
        Some(le32(&b, 0))
    }

    fn chain(&self, src: &dyn Source, first: u32, max: usize) -> Vec<u32> {
        let mut v = Vec::new();
        let mut c = first;
        while self.valid_cluster(c) && v.len() < max {
            v.push(c);
            if self.inferred { break; }
            match self.fat(src, c) { Some(n) if n != c => c = n, _ => break }
        }
        v
    }

    /// Clusters of a file or folder.
    fn clusters_of(&self, src: &dyn Source, first: u32, size: u64, nofat: bool, deleted: bool, notes: &mut u16) -> Vec<u32> {
        if size == 0 || !self.valid_cluster(first) { return Vec::new(); }
        let need = size.div_ceil(self.cs).min(self.cluster_count as u64) as usize;
        let last_valid = self.cluster_count as u64 + 1;
        if nofat {
            let avail = (last_valid - first as u64 + 1) as usize;
            if avail < need { *notes |= NOTE_INCOMPLETE; }
            return (0..need.min(avail)).map(|i| first + i as u32).collect();
        }
        let mut v = self.chain(src, first, need);
        if v.len() < need {
            if !deleted { *notes |= NOTE_INCOMPLETE; return v; }
            // the chain is gone: take the following free clusters, the usual layout of a file written in one go
            *notes |= NOTE_FRAG_GUESS;
            let mut c = *v.last().unwrap() as u64 + 1;
            while v.len() < need && c <= last_valid {
                if !self.is_alloc(c as u32) { v.push(c as u32); }
                c += 1;
            }
            if v.len() < need { *notes |= NOTE_INCOMPLETE; }
        }
        v
    }

    /// Pieces of a deleted folder whose chain was erased: look for the clusters that continue it.
    /// A piece fits when the file entry cut in two at the border gets its right checksum.
    fn rest_of_folder(&self, src: &dyn Source, first: u32, known: &HashSet<u32>, budget: &mut u64) -> Vec<u32> {
        let cs = self.cs as usize;
        let mut v = vec![first];
        let Some(mut data) = get(src, self.cluster_off(first), cs) else { return v };
        let mut at = 0usize; // everything before this was walked
        let mut c = first as u64 + 1;
        let last = self.cluster_count as u64 + 1;
        'grow: while data.len() < (64 << 20) {
            // walk to the entry set that is cut off, or to the border
            loop {
                if at >= data.len() { break; }
                if data[at] == 0 { return v; }
                let step = if data[at] & 0x7F == 5 && (2..=18).contains(&data[at + 1]) { (data[at + 1] as usize + 1) * 32 } else { 32 };
                if at + step > data.len() { break; }
                at += step;
            }
            let have = data.len() - at.min(data.len());
            // the folder's recorded size does not help: some drivers shorten it while deleting.
            // No end mark so far means that it goes on.
            let whole = if have > 0 { (data[at + 1] as usize + 1) * 32 } else { 0 };
            while c <= last && *budget > 0 {
                let cl = c as u32; c += 1;
                if self.is_alloc(cl) || known.contains(&cl) { continue; }
                *budget -= 1;
                let Some(head) = get(src, self.cluster_off(cl), 608.min(cs)) else { continue };
                let fits = if have > 0 {
                    let mut set = data[at..].to_vec();
                    set.extend_from_slice(&head[..(whole - have).min(head.len())]);
                    parse_set(&set).map_or(false, |s| s.checksum_ok)
                } else { parse_set(&head).map_or(false, |s| s.checksum_ok) };
                if !fits { continue; }
                let Some(all) = get(src, self.cluster_off(cl), cs) else { continue };
                data.extend_from_slice(&all);
                v.push(cl);
                continue 'grow;
            }
            break;
        }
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
        // trim to the real size
        let mut left = size;
        for r in runs.iter_mut() { if r.len > left { r.len = left; } left -= r.len; }
        runs.retain(|r| r.len > 0);
        runs
    }

    pub fn make_entry(&self, src: &dyn Source, s: &SetInfo, path: &str, deleted: bool, origin: Origin) -> Entry {
        let mut notes = 0u16;
        let clusters = self.clusters_of(src, s.first_cluster, s.size, s.no_fat_chain, deleted, &mut notes);
        let mut chance = Chance::Good;
        if deleted {
            if !self.bitmap.is_empty() && clusters.iter().any(|&c| self.is_alloc(c)) { notes |= NOTE_REUSED; chance = Chance::Poor; }
            else if notes & (NOTE_FRAG_GUESS | NOTE_INCOMPLETE) != 0 { chance = Chance::Partial; }
            if s.size > 0 && clusters.is_empty() { chance = Chance::Poor; }
        }
        let runs = self.to_runs(&clusters, s.size);
        Entry {
            name: s.name.clone(), path: path.to_string(), size: s.size, deleted, modified: s.modified, origin, chance, notes,
            data: if s.size == 0 { DataLoc::None } else { DataLoc::Runs { runs, init_size: s.valid_len.min(s.size), comp_unit: 0 } },
        }
    }

    /// Walk all folders. Lists live and deleted files.
    pub fn scan(&mut self, src: &dyn Source, prog: &Progress) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut visited: HashSet<u32> = HashSet::new();
        let mut known: HashSet<u32> = HashSet::from([self.root_cluster]);
        let mut budget = 400_000u64; // clusters looked at in search of folder pieces, for the whole scan
        let mut stack = vec![DirJob { first: self.root_cluster, size: 0, nofat: false, path: String::new(), deleted: false, root: true }];
        while let Some(job) = stack.pop() {
            if prog.cancelled() { break; }
            if !visited.insert(job.first) { continue; }
            let mut notes = 0u16;
            let clusters = if job.root { self.chain(src, job.first, (64 << 20) / self.cs as usize + 1) }
                else {
                    let need = job.size.min(64 << 20).div_ceil(self.cs) as usize;
                    let v = self.chain(src, job.first, need.max(1));
                    if job.deleted && !job.nofat && v.len() <= need && self.fat(src, *v.last().unwrap_or(&job.first)) != Some(0xFFFF_FFFF) && self.valid_cluster(job.first) {
                        let mut b = budget.min(120_000); let b0 = b;
                                                let v = self.rest_of_folder(src, job.first, &known, &mut b);
                        budget -= b0 - b;
                        v
                    } else { self.clusters_of(src, job.first, job.size.min(64 << 20), job.nofat, job.deleted, &mut notes) }
                };
            if clusters.is_empty() { continue; }
            let mut data = vec![0u8; clusters.len() * self.cs as usize];
            for (i, &c) in clusters.iter().enumerate() {
                let o = i * self.cs as usize;
                if src.read_at(self.cluster_off(c), &mut data[o..o + self.cs as usize]).is_err() { /* unreadable: stays zero */ }
            }
            for r in self.to_runs(&clusters, u64::MAX) { self.dir_ranges.push((r.offset, r.offset + r.len, job.path.clone())); }
            let (heap, csz) = (self.heap_off, self.cs as usize);
            let abs = |i: usize| heap + (clusters[i / csz] as u64 - 2) * csz as u64 + (i % csz) as u64;
            let mut i = 0usize;
            while i + 32 <= data.len() {
                let t = data[i];
                if t == 0 { break; }
                if job.root && t == 0x81 && self.bitmap.is_empty() {
                    let fc = le32(&data, i + 20); let len = le64(&data, i + 24);
                    if self.valid_cluster(fc) && len <= (1 << 30) {
                        let mut n = 0u16;
                        let cl = self.clusters_of(src, fc, len, false, false, &mut n);
                        let mut bm = vec![0u8; len as usize];
                        let mut p = 0usize;
                        for c in cl {
                            let k = (self.cs as usize).min(bm.len() - p);
                            if k == 0 { break; }
                            let _ = src.read_at(self.cluster_off(c), &mut bm[p..p + k]);
                            p += k;
                        }
                        self.bitmap = bm;
                    }
                }
                if job.root && t == 0x83 {
                    let n = (data[i + 1] as usize).min(11);
                    self.label = utf16le(&data[i + 2..i + 2 + n * 2]);
                }
                if t & 0x7F == 0x05 {
                    if let Some(s) = parse_set(&data[i..]) {
                        let a = abs(i);
                        self.seen_sets.insert(a);
                        let deleted = s.deleted || job.deleted;
                        if deleted && !s.checksum_ok && s.size > src.size() { i += 32; continue; }
                        if s.is_dir {
                            if self.valid_cluster(s.first_cluster) {
                                let p = if job.path.is_empty() { s.name.clone() } else { format!("{}/{}", job.path, s.name) };
                                known.insert(s.first_cluster);
                                stack.push(DirJob { first: s.first_cluster, size: s.size, nofat: s.no_fat_chain, path: p, deleted, root: false });
                            }
                        } else if s.size <= src.size() {
                            out.push(self.make_entry(src, &s, &job.path, deleted, Origin::FileSystem));
                            prog.found.fetch_add(1, Ordering::Relaxed);
                        }
                        i += s.len_bytes;
                        continue;
                    }
                }
                i += 32;
            }
        }
        out
    }

    /// Turn entry sets found anywhere on the drive (old folder data) into entries with rebuilt paths.
    /// `take`: which of them to turn into files (all of them help to rebuild the folders).
    pub fn build_lost(&self, src: &dyn Source, lost: &[(u64, SetInfo)], take: &dyn Fn(usize) -> bool) -> Vec<Entry> {
        // every folder we know of: walked ones and lost ones
        let mut ranges: Vec<(u64, u64, usize)> = Vec::new(); // start, end, index (usize::MAX-based for walked)
        let mut walked_paths: Vec<&str> = Vec::new();
        for (s, e, p) in &self.dir_ranges { ranges.push((*s, *e, usize::MAX - walked_paths.len())); walked_paths.push(p); }
        for (i, (_, s)) in lost.iter().enumerate() {
            if s.is_dir && self.valid_cluster(s.first_cluster) {
                let st = self.cluster_off(s.first_cluster);
                let len = if s.size == 0 { self.cs } else { s.size.min(64 << 20) };
                ranges.push((st, st + len, i));
            }
        }
        ranges.sort();
        let parent_of = |abs: u64| -> Option<usize> {
            let i = ranges.partition_point(|r| r.0 <= abs);
            // look back a little: ranges may overlap
            for k in (i.saturating_sub(8)..i).rev() { if abs >= ranges[k].0 && abs < ranges[k].1 { return Some(ranges[k].2); } }
            None
        };
        let path_of = |abs: u64| -> String {
            let mut parts: Vec<String> = Vec::new();
            let mut cur = abs;
            for _ in 0..32 {
                match parent_of(cur) {
                    Some(ix) if ix > usize::MAX / 2 => { // a folder that still exists
                        let p = walked_paths[usize::MAX - ix];
                        if !p.is_empty() { parts.push(p.to_string()); }
                        parts.reverse();
                        return parts.join("/");
                    }
                    Some(ix) => { parts.push(lost[ix].1.name.clone()); if lost[ix].0 == cur { break; } cur = lost[ix].0; }
                    None => break,
                }
            }
            // the name of this folder is gone, but its files should stay together
            if cur >= self.heap_off { parts.push(format!("Folder at cluster {}", (cur - self.heap_off) / self.cs + 2)); }
            parts.push("Lost folders".to_string());
            parts.reverse();
            parts.join("/")
        };
        let mut out = Vec::new();
        for (i, (abs, s)) in lost.iter().enumerate() {
            if s.is_dir || s.size > src.size() || !take(i) { continue; }
            let path = path_of(*abs);
            let mut e = self.make_entry(src, s, &path, true, Origin::LostIndex);
            if e.chance == Chance::Good && self.bitmap.is_empty() { e.chance = Chance::Unknown; }
            out.push(e);
        }
        out
    }
}
