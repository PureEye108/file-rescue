//! The scan: read the drive's own index, then (deep scan) read the whole surface.
use crate::carve;
use crate::exfat::{self, ExFat};
use crate::fat::{self, Fat};
use crate::model::*;
use crate::ntfs::{self, Collector, Ntfs};
use crate::parts::{detect_fs, FsKind};
use crate::source::{get, read_lossy, CachedSource, Source, Src, SubSource};
use crate::util::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub const STAGE_INDEX: u32 = 1;
pub const STAGE_SURFACE: u32 = 2;
pub const STAGE_CHECK: u32 = 3;
pub const STAGE_DONE: u32 = 4;

#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub found: AtomicU64,
    pub bad_bytes: AtomicU64,
    pub stage: AtomicU32,
    pub cancel: AtomicBool,
}
impl Progress {
    pub fn new() -> Arc<Progress> { Arc::new(Progress::default()) }
    pub fn cancelled(&self) -> bool { self.cancel.load(Ordering::Relaxed) }
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Also read the whole surface: old folder data and search by file content.
    pub deep: bool,
    /// Deep scan: do not search inside space that current files use.
    pub skip_used: bool,
    /// Look at the first bytes of each deleted file to judge its chance.
    pub check_content: bool,
}
impl Default for ScanOptions { fn default() -> Self { ScanOptions { deep: false, skip_used: true, check_content: true } } }

pub struct ScanResult {
    pub fs: FsKind,
    pub label: String,
    pub cluster_size: u64,
    pub entries: Vec<Entry>,
    pub used_backup_boot: bool,
    pub cancelled: bool,
    pub bad_bytes: u64,
    /// Old volumes found during a deep scan whose files are listed too (start, kind, number of files).
    pub lost_volumes: Vec<(u64, FsKind, usize)>,
}

enum Fs { Ex(ExFat), Nt(Ntfs), Fa(Fat), None }

/// Run one part of the work; if damaged data trips it up, carry on with the rest instead of stopping the scan.
fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(fallback)
}

impl Fs {
    fn open(c: &dyn Source, kind: FsKind) -> Fs {
        match kind {
            FsKind::ExFat => ExFat::open(c).map(Fs::Ex),
            FsKind::Ntfs => Ntfs::open(c).map(Fs::Nt),
            FsKind::Fat12 | FsKind::Fat16 | FsKind::Fat32 => Fat::open(c).map(Fs::Fa),
            FsKind::Unknown => None,
        }.unwrap_or(Fs::None)
    }
    fn kind(&self) -> FsKind { match self { Fs::Ex(_) => FsKind::ExFat, Fs::Nt(_) => FsKind::Ntfs, Fs::Fa(f) => f.kind, Fs::None => FsKind::Unknown } }
    /// Is this byte in space that the volume's current files use?
    fn used(&self, off: u64) -> bool {
        match self { Fs::Ex(x) => x.offset_alloc(off), Fs::Nt(n) => n.offset_alloc(off), Fs::Fa(f) => f.offset_alloc(off), Fs::None => false }
    }
    /// Read the volume's own file list.
    fn read(&mut self, c: &dyn Source, prog: &Progress, col: &mut Collector) -> Vec<Entry> {
        match self {
            Fs::Ex(x) => guard(Vec::new(), || x.scan(c, prog)),
            Fs::Nt(n) => { guard((), || n.scan(c, prog, col)); Vec::new() }
            Fs::Fa(f) => guard(Vec::new(), || f.scan(c, prog)),
            Fs::None => Vec::new(),
        }
    }
}

/// Files of an old volume: shift them to their place on this drive, and note what current files have taken since.
fn adopt(mut list: Vec<Entry>, start: u64, prefix: &str, now: &Fs) -> Vec<Entry> {
    for e in list.iter_mut() {
        e.path = if e.path.is_empty() { prefix.to_string() } else { format!("{}/{}", prefix, e.path) };
        if !e.deleted { e.deleted = true; e.origin = Origin::LostIndex; }
        let mut reused = false;
        if let DataLoc::Runs { runs, .. } = &mut e.data {
            for r in runs.iter_mut().filter(|r| r.offset != SPARSE) {
                r.offset += start;
                if reused { continue; }
                let step = (r.len / 4096).max(4096);
                let mut o = 0;
                while o < r.len { if now.used(r.offset + o) { reused = true; break; } o += step; }
                if r.len > 0 && now.used(r.offset + r.len - 1) { reused = true; }
            }
        }
        if reused { e.notes |= NOTE_REUSED; e.chance = Chance::Poor; }
    }
    list
}

/// Old lists say "cluster N, size S"; the content search says "a file of size S starts at byte X".
/// Enough agreeing pairs give the cluster size and the start of cluster 0 of the old volume.
fn work_out_layout(pairs: &[(u64, u64)], by_len: &HashMap<u64, Vec<u64>>, not: Option<(u64, u64)>) -> Option<(u64, u64)> {
    let mut votes: HashMap<(u64, u64), HashSet<u64>> = HashMap::new();
    for &(cluster, size) in pairs.iter().take(200_000) {
        if size < 4096 { continue; }
        let Some(offs) = by_len.get(&size) else { continue };
        for &off in offs.iter().take(8) {
            if let Some((cs, zero)) = not { if (cluster * cs).checked_add(zero) == Some(off) { continue; } }
            for shift in 9..=25u32 {
                let cs = 1u64 << shift;
                if let Some(zero) = cluster.checked_mul(cs).and_then(|x| off.checked_sub(x)) { if zero % 512 == 0 { votes.entry((cs, zero)).or_default().insert(cluster); } }
            }
        }
    }
    votes.into_iter().map(|(k, v)| (v.len(), k)).filter(|v| v.0 >= 3).max().map(|(_, k)| k)
}

/// Where a volume could start, judged from one of its boot sectors (the first one or its backup), with its length.
fn volume_starts(abs: u64, sec: &[u8], kind: FsKind) -> Vec<(u64, u64)> {
    let (len, back) = match kind {
        FsKind::ExFat => { let bps = 1u64 << sec[108].clamp(9, 12); (le64(sec, 72).saturating_mul(bps), 12 * bps) }
        FsKind::Ntfs => { let l = le64(sec, 40).saturating_mul(le16(sec, 11) as u64); (l.saturating_add(512), l) }
        _ => { let bps = le16(sec, 11) as u64; ((if le16(sec, 19) != 0 { le16(sec, 19) as u64 } else { le32(sec, 32) as u64 }).saturating_mul(bps), 6 * bps) }
    };
    let mut v = vec![(abs, len)];
    if let Some(s) = abs.checked_sub(back) { if back > 0 { v.push((s, len)); } }
    v
}

pub fn scan(raw: Src, opts: &ScanOptions, prog: &Progress) -> ScanResult {
    let cached = Arc::new(CachedSource::new(raw.clone()));
    let c: &dyn Source = &*cached;
    prog.stage.store(STAGE_INDEX, Ordering::Relaxed);
    let kind = get(c, 0, 512).map(|b| detect_fs(&b)).unwrap_or(FsKind::Unknown);
    let mut fs = Fs::None;
    for k in [kind, FsKind::Ntfs, FsKind::ExFat, FsKind::Fat32] {
        fs = Fs::open(c, k);
        if !matches!(fs, Fs::None) { break; }
    }
    let mut res = ScanResult { fs: fs.kind(), label: String::new(), cluster_size: 0, entries: Vec::new(), used_backup_boot: false,
        cancelled: false, bad_bytes: 0, lost_volumes: Vec::new() };
    let mut col = Collector::default();
    let mut entries: Vec<Entry> = fs.read(c, prog, &mut col);
    match &fs {
        Fs::Ex(x) => { res.label = x.label.clone(); res.cluster_size = x.cs; res.used_backup_boot = x.used_backup_boot; }
        Fs::Nt(n) => { res.label = n.label.clone(); res.cluster_size = n.cs; res.used_backup_boot = n.used_backup_boot; }
        Fs::Fa(f) => { res.label = f.label.clone(); res.cluster_size = f.cs; }
        Fs::None => {}
    }

    let mut carved: Vec<Entry> = Vec::new();
    // layout of loose NTFS records: (cluster size, start of the volume)
    let mut nt_layout: (u64, u64) = match &fs { Fs::Nt(n) => (n.cs, 0), _ => (4096, 0) };
    let mut nt_prefix = "";
    if opts.deep && !prog.cancelled() {
        prog.stage.store(STAGE_SURFACE, Ordering::Relaxed);
        let mut lost_sets: Vec<(u64, exfat::SetInfo)> = Vec::new();
        let mut lost_dirs: Vec<u64> = Vec::new();
        let mut boots: Vec<(u64, FsKind, Vec<u8>)> = Vec::new();
        let size = raw.size();
        prog.total.store(size, Ordering::Relaxed);
        prog.done.store(0, Ordering::Relaxed);
        const CH: usize = 4 << 20;
        let mut buf = vec![0u8; CH];
        let mut pos = 0u64;
        let mut skip_until = 0u64;
        while pos < size {
            if prog.cancelled() { break; }
            let n = ((size - pos) as usize).min(CH);
            // a stretch that current files fill completely holds nothing lost: do not even read it
            if opts.skip_used && pos >= CH as u64 && res.cluster_size >= 512 {
                let step = res.cluster_size.max(4096);
                let mut o = pos;
                let mut full = fs.used(pos + n as u64 - 1);
                while full && o < pos + n as u64 { full = fs.used(o); o += step; }
                if full { pos += n as u64; prog.done.store(pos, Ordering::Relaxed); continue; }
            }
            let bad = read_lossy(&*raw, pos, &mut buf[..n]);
            if bad > 0 { prog.bad_bytes.fetch_add(bad, Ordering::Relaxed); }
            let mut s = 0usize;
            while s + 512 <= n {
                let abs = pos + s as u64;
                let sec = &buf[s..s + 512];
                s += 512;
                if abs < skip_until { continue; }
                let used = opts.skip_used && fs.used(abs);
                // --- old index data
                if &sec[0..4] == b"FILE" && ntfs::looks_like_record(sec) {
                    let rs = (le32(sec, 28) as usize).clamp(1024, 4096);
                    if !col.seen.contains(&abs) { if let Some(r) = get(c, abs, rs) { if col.add(abs, &r, u64::MAX, true) { prog.found.fetch_add(1, Ordering::Relaxed); } } }
                    continue;
                }
                if boots.len() < 256 && (sec[3..11] == *b"NTFS    " || sec[3..11] == *b"EXFAT   " || (sec[510] == 0x55 && sec[511] == 0xAA)) {
                    let k = detect_fs(sec);
                    // the current volume's own boot sectors and files that merely contain a disk image are not old volumes
                    if k != FsKind::Unknown && k != FsKind::Fat12 && !(used && abs > (1 << 20)) { boots.push((abs, k, sec.to_vec())); }
                }
                if used { continue; }
                for slot in 0..16 {
                    let e = &sec[slot * 32..slot * 32 + 32];
                    if e[0] & 0x7F == 0x05 && (2..=18).contains(&e[1]) {
                        let a = abs + (slot * 32) as u64;
                        if matches!(&fs, Fs::Ex(x) if x.seen_sets.contains(&a)) { continue; }
                        if let Some(b) = get(c, a, (e[1] as usize + 1) * 32) {
                            if let Some(set) = exfat::parse_set(&b) { if set.checksum_ok { lost_sets.push((a, set)); prog.found.fetch_add(1, Ordering::Relaxed); } }
                        }
                    }
                }
                if fat::looks_like_dir(sec) { lost_dirs.push(abs); }
                // --- search by content
                if let Some(k) = carve::detect(sec) {
                    if let Some(cv) = guard(None, || carve::carve(c, abs, k)) {
                        if cv.len >= 64 {
                            if cv.complete { skip_until = abs + cv.len.div_ceil(512) * 512; }
                            carved.push(carved_entry(abs, &cv));
                            prog.found.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            pos += n as u64;
            prog.done.store(pos, Ordering::Relaxed);
        }

        // --- 1. old volumes that still have a boot sector: read them as they were
        let place = |start: u64, k: FsKind, n: usize| if start == 0 { format!("Before the format ({})", k.name()) } else { format!("Lost partition {} ({})", n, k.name()) };
        let mut covered: Vec<(u64, u64)> = Vec::new();
        let mut tried: HashSet<(u64, FsKind)> = HashSet::new();
        for (abs, k, sec) in &boots {
            if res.lost_volumes.len() >= 32 || prog.cancelled() { break; }
            let mut best: Option<(u64, Vec<Entry>, Vec<(u64, u64)>)> = None;
            for (start, len) in volume_starts(*abs, sec, *k) {
                if start >= size || (start == 0 && *k == fs.kind()) || res.lost_volumes.iter().any(|v| v.0 == start && v.1 == *k) { best = None; break; }
                if !tried.insert((start, *k)) { continue; }
                let sub = SubSource::new(cached.clone(), start, len.max(1 << 16));
                let mut old = Fs::open(&sub, *k);
                if matches!(old, Fs::None) { continue; }
                let mut col2 = Collector::default();
                let quiet = Progress::default();
                let mut list = old.read(&sub, &quiet, &mut col2);
                let mut ranges: Vec<(u64, u64)> = Vec::new();
                match &old {
                    Fs::Nt(n) => { list = guard(Vec::new(), || col2.build(n.cs, 0, sub.size(), &n.bitmap)); ranges.extend(n.mft_runs.iter().map(|r| (start + r.offset, start + r.offset + r.len))); }
                    Fs::Ex(x) => ranges.extend(x.dir_ranges.iter().map(|r| (start + r.0, start + r.1))),
                    Fs::Fa(f) => ranges.extend(f.dir_paths.keys().map(|&cl| (start + f.cluster_off(cl), start + f.cluster_off(cl) + f.cs))),
                    Fs::None => {}
                }
                if best.as_ref().map_or(!list.is_empty(), |b| list.len() > b.1.len()) { best = Some((start, list, ranges)); }
            }
            if let Some((start, list, ranges)) = best {
                prog.found.fetch_add(list.len() as u64, Ordering::Relaxed);
                res.lost_volumes.push((start, *k, list.len()));
                entries.extend(adopt(list, start, &place(start, *k, res.lost_volumes.len()), &fs));
                covered.extend(ranges);
            }
        }
        let in_covered = |a: u64| covered.iter().any(|&(x, y)| a >= x && a < y);
        lost_sets.retain(|s| !in_covered(s.0));
        lost_dirs.retain(|&a| !in_covered(a));
        col.drop_ranges(&covered);

        // --- 2. loose old folder data: use the current layout, or work out the old one
        let mut by_len: HashMap<u64, Vec<u64>> = HashMap::new();
        for e in &carved { if e.notes & NOTE_INCOMPLETE == 0 { if let Some(o) = e.first_offset() { by_len.entry(e.size).or_default().push(o); } } }
        let inferred = |k: FsKind, zero: u64, first: u64, lost: &mut Vec<(u64, FsKind, usize)>, n: usize| -> String {
            // `first`: bytes from the start of the volume to cluster 0 cannot be known; a small distance means "same volume"
            lost.push((zero, k, n));
            if zero < first { place(0, k, 0) } else { place(zero, k, lost.len()) }
        };
        if !lost_sets.is_empty() {
            let pairs: Vec<(u64, u64)> = lost_sets.iter().filter(|s| !s.1.is_dir && s.1.first_cluster >= 2).map(|s| (s.1.first_cluster as u64, s.1.size)).collect();
            let now = match &fs { Fs::Ex(x) => Some((x.cs, x.heap_off.wrapping_sub(2 * x.cs))), _ => None };
            let old = work_out_layout(&pairs, &by_len, now).map(|(cs, zero)| ExFat::from_layout(cs, zero + 2 * cs, size));
            // which layout does each file belong to? the one where its content really is
            let score = |x: &ExFat, s: &exfat::SetInfo| -> i32 {
                if s.size == 0 { return 0; }
                if !x.valid_cluster(s.first_cluster) { return -2; }
                let off = x.cluster_off(s.first_cluster);
                if by_len.get(&s.size).map_or(false, |v| v.contains(&off)) { return 3; }
                match get(c, off, 512).and_then(|h| carve::matches_ext(&h, &ext_of(&s.name))) { Some(true) => 2, Some(false) => -1, None => 0 }
            };
            let cur = match &fs { Fs::Ex(x) => Some(x), _ => None };
            let to_old: Vec<bool> = lost_sets.iter().map(|(_, s)| match (&old, cur) { (Some(o), Some(x)) => score(o, s) > score(x, s), (Some(_), None) => true, _ => false }).collect();
            if let Some(x) = cur { entries.extend(guard(Vec::new(), || x.build_lost(c, &lost_sets, &|i| !to_old[i]))); }
            if let Some(o) = &old {
                let list = guard(Vec::new(), || o.build_lost(c, &lost_sets, &|i| to_old[i]));
                if !list.is_empty() { let p = inferred(FsKind::ExFat, o.heap_off, 256 << 20, &mut res.lost_volumes, list.len()); entries.extend(adopt(list, 0, &p, &fs)); }
            }
        }
        if !lost_dirs.is_empty() {
            let mut pairs: Vec<(u64, u64)> = Vec::new();
            for &o in lost_dirs.iter().take(20_000) {
                if let Some(d) = get(c, o, (16384u64.min(size - o)) as usize) { for e in fat::parse_dir(&d, true).0 { if !e.is_dir && e.cluster >= 2 { pairs.push((e.cluster as u64, e.size)); } } }
            }
            let now = match &fs { Fs::Fa(f) => Some((f.cs, f.data_off.wrapping_sub(2 * f.cs))), _ => None };
            let old = work_out_layout(&pairs, &by_len, now).map(|(cs, zero)| Fat::from_layout(cs, zero + 2 * cs, size));
            let mut cur_list = if let Fs::Fa(f) = &fs { guard(Vec::new(), || f.build_lost(c, &lost_dirs)) } else { Vec::new() };
            if let Some(o) = &old {
                let mut list = guard(Vec::new(), || o.build_lost(c, &lost_dirs));
                // the same entry read with both layouts: keep the one whose content is really there
                let score = |e: &Entry| -> i32 {
                    if e.size == 0 { return 0; }
                    let Some(off) = e.first_offset() else { return -2 };
                    if by_len.get(&e.size).map_or(false, |v| v.contains(&off)) { return 3; }
                    match get(c, off, 512).and_then(|h| carve::matches_ext(&h, &ext_of(&e.name))) { Some(true) => 2, Some(false) => -1, None => 0 }
                };
                let key = |e: &Entry| (e.name.clone(), e.size, e.modified);
                let a: HashMap<_, i32> = cur_list.iter().map(|e| (key(e), score(e))).collect();
                let b: HashMap<_, i32> = list.iter().map(|e| (key(e), score(e))).collect();
                cur_list.retain(|e| b.get(&key(e)).map_or(true, |s| *s <= a[&key(e)]));
                list.retain(|e| a.get(&key(e)).map_or(true, |s| *s < b[&key(e)]));
                if !list.is_empty() { let p = inferred(FsKind::Fat32, o.data_off, 256 << 20, &mut res.lost_volumes, list.len()); entries.extend(adopt(list, 0, &p, &fs)); }
            }
            entries.extend(cur_list);
        }
        if !matches!(fs, Fs::Nt(_)) && !col.is_empty() {
            if let Some((cs, zero)) = work_out_layout(&col.pairs(), &by_len, None) { nt_layout = (cs, zero); }
            nt_prefix = if nt_layout.1 == 0 { "Before the format (NTFS)" } else { "Lost partition (NTFS)" };
        }
    }
    // NTFS list (table records plus loose ones)
    if col.len() > 0 {
        let bitmap: &[u8] = match &fs { Fs::Nt(n) => &n.bitmap, _ => &[] };
        let list = guard(Vec::new(), || col.build(nt_layout.0, nt_layout.1, raw.size(), bitmap));
        if nt_prefix.is_empty() { entries.extend(list); }
        else if !list.is_empty() { res.lost_volumes.push((nt_layout.1, FsKind::Ntfs, list.len())); entries.extend(adopt(list, 0, nt_prefix, &fs)); }
    }
    crate::recycle::restore_names(c, &mut entries);
    // files found by content that the index already knows are dropped
    let known: HashSet<u64> = entries.iter().filter_map(|e| e.first_offset()).collect();
    carved.retain(|e| e.first_offset().map_or(true, |o| !known.contains(&o)));
    entries.extend(carved);

    if opts.check_content && !prog.cancelled() {
        prog.stage.store(STAGE_CHECK, Ordering::Relaxed);
        check_content(c, &mut entries, prog);
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.name.cmp(&b.name)));
    res.entries = entries;
    res.cancelled = prog.cancelled();
    res.bad_bytes = prog.bad_bytes.load(Ordering::Relaxed);
    prog.stage.store(STAGE_DONE, Ordering::Relaxed);
    res
}

fn carved_entry(abs: u64, cv: &carve::Carved) -> Entry {
    use chrono::{Local, TimeZone};
    let stamp = cv.date.and_then(|d| Local.timestamp_opt(d, 0).single()).map(|d| d.format("%Y-%m-%d %H.%M.%S").to_string());
    let base = match (&stamp, &cv.tag) { (Some(d), Some(t)) => format!("{} {}", d, t), (Some(d), None) => d.clone(), (None, Some(t)) => t.clone(), _ => "file".to_string() };
    let cat = match category_of_ext(cv.ext) { Category::Photo => "Photos", Category::Video => "Videos", Category::Audio => "Audio",
        Category::Document => "Documents", Category::Archive => "Archives", Category::Other => "Other" };
    Entry {
        name: format!("{} [{}].{}", base, abs / 512, cv.ext),
        path: format!("Found by content/{}/{}", cat, cv.ext.to_ascii_uppercase()),
        size: cv.len, deleted: true, modified: cv.date, origin: Origin::Content,
        chance: if cv.complete { Chance::Good } else { Chance::Partial },
        notes: if cv.complete { NOTE_CONTENT_OK } else { NOTE_INCOMPLETE },
        data: DataLoc::Runs { runs: vec![Extent { offset: abs, len: cv.len }], init_size: cv.len, comp_unit: 0 },
    }
}

/// Look at the first bytes of every deleted file: empty data or a wrong file start lowers the chance.
fn check_content(c: &dyn Source, entries: &mut [Entry], prog: &Progress) {
    let mut order: Vec<usize> = (0..entries.len()).filter(|&i| {
        let e = &entries[i];
        e.deleted && e.origin != Origin::Content && e.size >= 16 && e.notes & NOTE_ENCRYPTED == 0 && !matches!(e.data, DataLoc::None)
    }).collect();
    order.sort_by_key(|&i| entries[i].first_offset().unwrap_or(0));
    prog.total.store(order.len() as u64, Ordering::Relaxed);
    prog.done.store(0, Ordering::Relaxed);
    for (k, i) in order.into_iter().enumerate() {
        if prog.cancelled() { break; }
        if k % 64 == 0 { prog.done.store(k as u64, Ordering::Relaxed); }
        let head = { let e = &entries[i]; let mut r = EntryReader::new(c, e); r.read_head(512) };
        let e = &mut entries[i];
        let ext = ext_of(&e.name);
        if head.len() >= 512 && head.iter().all(|&b| b == 0) && !matches!(ext.as_str(), "iso" | "img" | "bin" | "dat" | "raw" | "vhd" | "vhdx" | "vmdk" | "tar" | "dd" | "db") {
            e.notes |= NOTE_WIPED; e.chance = Chance::Poor; continue;
        }
        match carve::matches_ext(&head, &ext) {
            Some(true) => { e.notes |= NOTE_CONTENT_OK; if e.chance == Chance::Unknown { e.chance = Chance::Good; } }
            Some(false) => { e.notes |= NOTE_BAD_CONTENT; e.chance = Chance::Poor; }
            None => {}
        }
    }
}
