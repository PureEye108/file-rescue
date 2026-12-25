//! NTFS: read the master file table (MFT), list files, find deleted ones.
use crate::model::*;
use crate::scan::Progress;
use crate::source::{get, read_lossy, Source};
use crate::util::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

pub struct Ntfs {
    pub bps: u64,
    pub cs: u64,
    pub record_size: usize,
    pub mft_off: u64,
    pub mirr_off: u64,
    pub total_bytes: u64,
    pub mft_runs: Vec<Extent>,
    pub bitmap: Vec<u8>,
    pub label: String,
    pub used_backup_boot: bool,
}

#[derive(Clone, Debug, Default)]
struct DataPiece {
    start_vcn: u64,
    runs: Vec<(u64, u64)>, // (lcn or SPARSE, clusters)
    real_size: u64,
    init_size: u64,
    flags: u16,
    comp_shift: u16,
    resident: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default)]
struct Rec {
    abs: u64,
    number: u64,
    lost: bool,
    in_use: bool,
    is_dir: bool,
    seq: u16,
    base: u64,
    names: Vec<(u64, u16, u8, String)>, // parent record, parent seq, namespace, name
    modified: Option<i64>,
    data: Vec<DataPiece>,
    label: Option<String>,
}

/// Collects MFT records (from the table itself or found loose on the drive) and builds the file list.
#[derive(Default)]
pub struct Collector {
    recs: Vec<Rec>,
    pub seen: HashSet<u64>,
}

/// Undo the "fixup" protection of a multi-sector record. False if the record is torn.
pub fn fixup(rec: &mut [u8]) -> bool {
    if rec.len() < 48 { return false; }
    let uo = le16(rec, 4) as usize; let uc = le16(rec, 6) as usize;
    if uc < 2 || uo + uc * 2 > rec.len() || (uc - 1) * 512 > rec.len() { return false; }
    let usn = [rec[uo], rec[uo + 1]];
    let mut ok = true;
    for i in 1..uc {
        let end = i * 512;
        if rec[end - 2] != usn[0] || rec[end - 1] != usn[1] { ok = false; continue; }
        rec[end - 2] = rec[uo + i * 2]; rec[end - 1] = rec[uo + i * 2 + 1];
    }
    ok
}

fn parse_runs(b: &[u8]) -> Vec<(u64, u64)> {
    let mut v = Vec::new();
    let mut i = 0usize; let mut lcn: i64 = 0;
    while i < b.len() {
        let h = b[i]; if h == 0 { break; }
        let ln = (h & 15) as usize; let on = (h >> 4) as usize;
        if ln == 0 || ln > 8 || on > 8 || i + 1 + ln + on > b.len() { break; }
        let mut len = 0u64;
        for k in 0..ln { len |= (b[i + 1 + k] as u64) << (8 * k); }
        if on == 0 { v.push((SPARSE, len)); }
        else {
            let mut off = 0i64;
            for k in 0..on { off |= (b[i + 1 + ln + k] as i64) << (8 * k); }
            if b[i + ln + on] & 0x80 != 0 && on < 8 { off -= 1i64 << (8 * on); }
            lcn += off;
            if lcn < 0 { break; }
            v.push((lcn as u64, len));
        }
        i += 1 + ln + on;
        if v.len() > 1_000_000 { break; }
    }
    v
}

fn parse_record(b: &[u8], fallback_number: u64) -> Option<Rec> {
    if b.len() < 56 || &b[0..4] != b"FILE" { return None; }
    let flags = le16(b, 22);
    let first_attr = le16(b, 20) as usize;
    let used = (le32(b, 24) as usize).min(b.len());
    let mut r = Rec { in_use: flags & 1 != 0, is_dir: flags & 2 != 0, seq: le16(b, 16), base: le64(b, 32) & 0xFFFF_FFFF_FFFF, ..Default::default() };
    r.number = if le16(b, 4) >= 0x30 { le32(b, 44) as u64 } else { fallback_number };
    let mut si_mod = None; let mut fn_mod = None;
    let mut p = first_attr;
    let mut guard = 0;
    while p + 16 <= used {
        guard += 1; if guard > 256 { break; }
        let ty = le32(b, p);
        if ty == 0xFFFF_FFFF { break; }
        let len = le32(b, p + 4) as usize;
        if len < 16 || p + len > b.len() { break; }
        let a = &b[p..p + len];
        let nonres = a[8] != 0;
        let name_len = a[9] as usize;
        let aflags = le16(a, 12);
        let res = |a: &[u8]| -> Option<Vec<u8>> {
            if a.len() < 24 { return None; }
            let cl = le32(a, 16) as usize; let co = le16(a, 20) as usize;
            if co + cl <= a.len() { Some(a[co..co + cl].to_vec()) } else { None }
        };
        match ty {
            0x10 if !nonres => { if let Some(c) = res(a) { if c.len() >= 16 { si_mod = filetime_to_unix(le64(&c, 8)); } } }
            0x30 if !nonres => {
                if let Some(c) = res(a) {
                    if c.len() >= 66 {
                        let nl = c[64] as usize;
                        if 66 + nl * 2 <= c.len() {
                            let pr = le64(&c, 0);
                            r.names.push((pr & 0xFFFF_FFFF_FFFF, (pr >> 48) as u16, c[65], utf16le(&c[66..66 + nl * 2])));
                            if fn_mod.is_none() { fn_mod = filetime_to_unix(le64(&c, 16)); }
                        }
                    }
                }
            }
            0x60 if !nonres => { if let Some(c) = res(a) { r.label = Some(utf16le(&c)); } }
            0x80 if name_len == 0 => {
                if nonres {
                    if a.len() >= 64 {
                        let ro = le16(a, 32) as usize;
                        if ro < a.len() {
                            r.data.push(DataPiece { start_vcn: le64(a, 16), runs: parse_runs(&a[ro..]), real_size: le64(a, 48), init_size: le64(a, 56),
                                flags: aflags, comp_shift: le16(a, 34), resident: None });
                        }
                    }
                } else if let Some(c) = res(a) {
                    r.data.push(DataPiece { real_size: c.len() as u64, init_size: c.len() as u64, flags: aflags, resident: Some(c), ..Default::default() });
                }
            }
            _ => {}
        }
        p += len;
    }
    r.modified = si_mod.or(fn_mod);
    Some(r)
}

impl Collector {
    /// Add one raw record. `abs` is its position on the volume. Returns true if it was a usable record.
    pub fn add(&mut self, abs: u64, raw: &[u8], number: u64, lost: bool) -> bool {
        if raw.len() < 512 || &raw[0..4] != b"FILE" { return false; }
        if !self.seen.insert(abs) { return false; }
        let mut b = raw.to_vec();
        fixup(&mut b);
        match parse_record(&b, number) {
            Some(mut r) => { r.lost = lost; r.abs = abs; if !lost { r.number = number; } self.recs.push(r); true }
            None => false,
        }
    }
    pub fn len(&self) -> usize { self.recs.len() }
    pub fn is_empty(&self) -> bool { self.recs.is_empty() }

    /// Forget records inside these areas (they were already read as part of a volume).
    pub fn drop_ranges(&mut self, ranges: &[(u64, u64)]) { self.recs.retain(|r| !ranges.iter().any(|&(a, b)| r.abs >= a && r.abs < b)); }

    /// (first cluster, size) of the loose records, to work out the layout of an old volume.
    pub fn pairs(&self) -> Vec<(u64, u64)> {
        self.recs.iter().filter(|r| r.lost && !r.is_dir).filter_map(|r| {
            let d = r.data.iter().find(|d| d.start_vcn == 0 && d.resident.is_none())?;
            let f = d.runs.first()?;
            if f.0 == SPARSE { None } else { Some((f.0, d.real_size)) }
        }).collect()
    }

    pub fn label(&self) -> String {
        self.recs.iter().find(|r| !r.lost && r.number == 3).and_then(|r| r.label.clone()).unwrap_or_default()
    }

    /// Build the file list. `base`: where the volume starts. `bitmap`: which clusters are in use now (may be empty).
    pub fn build(&self, cs: u64, base: u64, vol_size: u64, bitmap: &[u8]) -> Vec<Entry> {
        let is_alloc = |c: u64| bitmap.get((c / 8) as usize).map_or(false, |b| b & (1 << (c % 8)) != 0);
        // index: (lost, number) -> rec index, base records only
        let mut idx: HashMap<(bool, u64), usize> = HashMap::new();
        for (i, r) in self.recs.iter().enumerate() {
            if r.base == 0 {
                let k = (r.lost, r.number);
                // prefer a record that has a name
                match idx.get(&k) { Some(&j) if !self.recs[j].names.is_empty() => {} _ => { idx.insert(k, i); } }
            }
        }
        // data pieces kept in extension records
        let mut extra: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, r) in self.recs.iter().enumerate() {
            if r.base != 0 && !r.data.is_empty() {
                if let Some(&b) = idx.get(&(r.lost, r.base)).or_else(|| idx.get(&(!r.lost, r.base))) { extra.entry(b).or_default().push(i); }
            }
        }
        let best_name = |r: &Rec| -> Option<(u64, u16, String)> {
            r.names.iter().filter(|n| n.2 != 2).chain(r.names.iter()).next().map(|n| (n.0, n.1, n.3.clone()))
        };
        // folder path of a parent reference
        let mut memo: HashMap<(bool, u64, u16), String> = HashMap::new();
        fn resolve(recs: &[Rec], idx: &HashMap<(bool, u64), usize>, memo: &mut HashMap<(bool, u64, u16), String>,
                   best: &dyn Fn(&Rec) -> Option<(u64, u16, String)>, lost: bool, num: u64, seq: u16, depth: u32) -> String {
            if num == 5 { return String::new(); }
            if let Some(s) = memo.get(&(lost, num, seq)) { return s.clone(); }
            // the name of this folder is gone (its record was used again), but its files should stay together
            let orphan = format!("Lost files/Folder {}-{}", num, seq);
            if depth > 64 { return orphan; }
            let found = idx.get(&(lost, num)).or_else(|| if lost { idx.get(&(false, num)) } else { None });
            let s = match found {
                Some(&i) => {
                    let r = &recs[i];
                    let seq_ok = if r.in_use { r.seq == seq } else { r.seq == seq || r.seq == seq.wrapping_add(1) };
                    if !r.is_dir || !seq_ok { orphan }
                    else if let Some((p, ps, name)) = best(r) {
                        let parent = resolve(recs, idx, memo, best, r.lost, p, ps, depth + 1);
                        if parent.is_empty() { name } else { format!("{}/{}", parent, name) }
                    } else { orphan }
                }
                None => orphan,
            };
            memo.insert((lost, num, seq), s.clone());
            s
        }
        let mut out = Vec::new();
        for (i, r) in self.recs.iter().enumerate() {
            if r.base != 0 || r.is_dir { continue; }
            if !r.lost && r.number < 24 { continue; }
            let Some((parent, pseq, name)) = best_name(r) else { continue };
            if r.lost && r.number < 24 && name.starts_with('$') { continue; }
            let path = resolve(&self.recs, &idx, &mut memo, &best_name, r.lost, parent, pseq, 0);
            if path == "$Extend" || path.starts_with("$Extend/") { continue; }
            let deleted = !r.in_use || r.lost;
            let mut pieces: Vec<&DataPiece> = r.data.iter().collect();
            if let Some(v) = extra.get(&i) { for &j in v { pieces.extend(self.recs[j].data.iter()); } }
            pieces.sort_by_key(|p| p.start_vcn);
            let mut notes = 0u16;
            let mut chance = Chance::Good;
            let (size, data) = match pieces.first() {
                None => (0u64, DataLoc::None),
                Some(p0) if p0.resident.is_some() => { let v = p0.resident.clone().unwrap(); (v.len() as u64, DataLoc::Inline(v)) }
                Some(p0) => {
                    if p0.start_vcn != 0 { notes |= NOTE_INCOMPLETE; }
                    let size = p0.real_size;
                    let mut runs: Vec<Extent> = Vec::new();
                    let mut vcn = 0u64;
                    let mut reused = false; let mut bad = false;
                    for p in &pieces {
                        if p.resident.is_some() { continue; }
                        if p.start_vcn > vcn { runs.push(Extent { offset: SPARSE, len: (p.start_vcn - vcn).saturating_mul(cs) }); notes |= NOTE_INCOMPLETE; vcn = p.start_vcn; }
                        if p.start_vcn < vcn { continue; }
                        for &(lcn, n) in &p.runs {
                            if n == 0 || n > (1 << 40) { bad = true; break; }
                            if lcn == SPARSE { runs.push(Extent { offset: SPARSE, len: n * cs }); }
                            else {
                                if lcn.saturating_add(n).saturating_mul(cs).saturating_add(base) > vol_size { bad = true; break; }
                                runs.push(Extent { offset: base + lcn * cs, len: n * cs });
                                if deleted && !bitmap.is_empty() && !reused {
                                    let step = (n / 4096).max(1);
                                    let mut c = lcn;
                                    while c < lcn + n { if is_alloc(c) { reused = true; break; } c += step; }
                                    if !reused && is_alloc(lcn + n - 1) { reused = true; }
                                }
                            }
                            vcn = vcn.saturating_add(n);
                        }
                    }
                    if bad { notes |= NOTE_INCOMPLETE; }
                    if reused { notes |= NOTE_REUSED; chance = Chance::Poor; }
                    let have: u64 = runs.iter().map(|r| r.len).fold(0u64, |a, b| a.saturating_add(b));
                    // a damaged size field must not produce an endless file (sparse files may really be larger than the drive)
                    let size = if size > vol_size && p0.flags & 0x8001 == 0 { notes |= NOTE_INCOMPLETE; have.min(vol_size) } else { size };
                    if have < size { notes |= NOTE_INCOMPLETE; }
                    let comp_unit = if p0.flags & 1 != 0 && p0.comp_shift > 0 && p0.comp_shift < 8 && (cs << p0.comp_shift) <= (1 << 20) { notes |= NOTE_COMPRESSED; (cs << p0.comp_shift) as u32 } else { 0 };
                    if p0.flags & 0x4000 != 0 { notes |= NOTE_ENCRYPTED; chance = Chance::Poor; }
                    if size > 0 && runs.iter().all(|r| r.offset == SPARSE) && deleted { chance = Chance::Poor; }
                    (size, DataLoc::Runs { runs, init_size: p0.init_size.min(size), comp_unit })
                }
            };
            if deleted && chance == Chance::Good && notes & NOTE_INCOMPLETE != 0 { chance = Chance::Partial; }
            if deleted && r.lost && bitmap.is_empty() && chance == Chance::Good && !matches!(data, DataLoc::Inline(_)) { chance = Chance::Unknown; }
            out.push(Entry { name, path, size, deleted, modified: r.modified, origin: if r.lost { Origin::LostIndex } else { Origin::FileSystem }, chance, notes, data });
        }
        out
    }
}

impl Ntfs {
    fn from_boot(b: &[u8], src_size: u64) -> Option<Ntfs> {
        if b.len() < 512 || &b[3..11] != b"NTFS    " { return None; }
        let bps = le16(b, 11) as u64;
        if ![512u64, 1024, 2048, 4096].contains(&bps) { return None; }
        let spc = b[13];
        let spc = if spc > 0x80 { 1u64 << (256 - spc as u32).min(31) } else { spc as u64 };
        if spc == 0 { return None; }
        let cs = bps * spc;
        if !cs.is_power_of_two() || cs > (2 << 20) { return None; }
        let c = b[64] as i8;
        let record_size = if c < 0 { 1usize << (-(c as i32)).min(20) } else { (c as usize) * cs as usize };
        if !(512..=65536).contains(&record_size) { return None; }
        let total_bytes = le64(b, 40).saturating_mul(bps);
        let mft_off = le64(b, 48).checked_mul(cs)?;
        let mirr_off = le64(b, 56).checked_mul(cs)?;
        if mft_off >= src_size { return None; }
        Some(Ntfs { bps, cs, record_size, mft_off, mirr_off, total_bytes, mft_runs: Vec::new(), bitmap: Vec::new(), label: String::new(), used_backup_boot: false })
    }

    pub fn open(src: &dyn Source) -> Option<Ntfs> {
        let mut n = None;
        if let Some(b) = get(src, 0, 512) { n = Self::from_boot(&b, src.size()); }
        if n.is_none() && src.size() >= 1024 {
            // backup boot sector: last sector of the partition
            for back in [512u64, 4096] {
                if let Some(b) = src.size().checked_sub(back).and_then(|o| get(src, o, 512)) {
                    if let Some(mut x) = Self::from_boot(&b, src.size()) { x.used_backup_boot = true; n = Some(x); break; }
                }
            }
        }
        let mut n = n?;
        // the table describes itself in its first record
        let mut rec0 = None;
        for off in [n.mft_off, n.mirr_off] {
            if let Some(mut b) = get(src, off, n.record_size) {
                if &b[0..4] == b"FILE" { fixup(&mut b); if let Some(r) = parse_record(&b, 0) { if !r.data.is_empty() { rec0 = Some(r); break; } } }
            }
        }
        let r0 = rec0?;
        for p in &r0.data { for &(lcn, len) in &p.runs { if lcn != SPARSE { n.mft_runs.push(Extent { offset: lcn.saturating_mul(n.cs), len: len.saturating_mul(n.cs).min(src.size()) }); } } }
        if n.mft_runs.is_empty() { return None; }
        Some(n)
    }

    pub fn offset_alloc(&self, off: u64) -> bool {
        let c = off / self.cs;
        self.bitmap.get((c / 8) as usize).map_or(false, |b| b & (1 << (c % 8)) != 0)
    }

    fn read_whole(&self, src: &dyn Source, runs: &[(u64, u64)], size: u64) -> Vec<u8> {
        let mut v = vec![0u8; size as usize];
        let mut p = 0usize;
        for &(lcn, n) in runs {
            if p >= v.len() { break; }
            let k = ((n * self.cs) as usize).min(v.len() - p);
            if lcn != SPARSE { read_lossy(src, lcn * self.cs, &mut v[p..p + k]); }
            p += k;
        }
        v
    }

    /// Read every record of the table, plus old records that lie right after it (left by a format).
    pub fn scan(&mut self, src: &dyn Source, prog: &Progress, col: &mut Collector) {
        let rs = self.record_size;
        let batch = (1usize << 20) / rs * rs;
        let mut buf = vec![0u8; batch];
        let mut number = 0u64;
        let mut ri = 0usize;
        while ri < self.mft_runs.len() {
            let run = self.mft_runs[ri].clone();
            let mut done = 0u64;
            while done < run.len {
                if prog.cancelled() { return; }
                let n = ((run.len - done) as usize).min(batch) / rs * rs;
                if n == 0 { break; }
                read_lossy(src, run.offset + done, &mut buf[..n]);
                for k in 0..n / rs {
                    let raw = &buf[k * rs..(k + 1) * rs];
                    let abs = run.offset + done + (k * rs) as u64;
                    if col.add(abs, raw, number, false) {
                        prog.found.fetch_add(1, Ordering::Relaxed);
                        // a very fragmented table continues in extension records of record 0
                        if number != 0 && number < 64 {
                            let mut b = raw.to_vec(); fixup(&mut b);
                            let base_ref = le64(&b, 32);
                            if base_ref != 0 && base_ref & 0xFFFF_FFFF_FFFF == 0 && le16(&b, 22) & 1 != 0 {
                                if let Some(r) = parse_record(&b, number) {
                                    for p in &r.data { for &(lcn, len) in &p.runs {
                                        if lcn == SPARSE { continue; }
                                        let e = Extent { offset: lcn.saturating_mul(self.cs), len: len.saturating_mul(self.cs) };
                                        if e.offset < src.size() && !self.mft_runs.iter().any(|m| m.offset == e.offset) { self.mft_runs.push(e); }
                                    } }
                                }
                            }
                        }
                    }
                    number += 1;
                }
                done += n as u64;
            }
            ri += 1;
        }
        // cluster map ($Bitmap is record 6) and label (record 3)
        self.label = col.label();
        if let Some(mut b) = self.record(src, 6) {
            fixup(&mut b);
            if let Some(r) = parse_record(&b, 6) {
                if let Some(p) = r.data.first() {
                    if let Some(res) = &p.resident { self.bitmap = res.clone(); }
                    else if p.real_size <= src.size() / self.cs / 8 + 65536 { self.bitmap = self.read_whole(src, &p.runs, p.real_size); }
                }
            }
        }
        // old records after the end of the table (quick format leaves them)
        if let Some(last) = self.mft_runs.iter().max_by_key(|r| r.offset + r.len) {
            let mut off = last.offset + last.len;
            let mut empty = 0u64;
            let limit = off.saturating_add(16 << 30).min(src.size());
            while off + batch as u64 <= limit && empty < (8 << 20) {
                if prog.cancelled() { return; }
                read_lossy(src, off, &mut buf);
                let mut any = false;
                for k in 0..batch / rs {
                    let raw = &buf[k * rs..(k + 1) * rs];
                    if &raw[0..4] == b"FILE" && col.add(off + (k * rs) as u64, raw, u64::MAX, true) { any = true; prog.found.fetch_add(1, Ordering::Relaxed); }
                }
                if any { empty = 0; } else { empty += batch as u64; }
                off += batch as u64;
            }
        }
    }

    fn record(&self, src: &dyn Source, number: u64) -> Option<Vec<u8>> {
        let mut pos = number * self.record_size as u64;
        for r in &self.mft_runs {
            if pos < r.len { return get(src, r.offset + pos, self.record_size); }
            pos -= r.len;
        }
        None
    }
}

/// Does this sector look like the start of an MFT record? (used by the deep scan)
pub fn looks_like_record(b: &[u8]) -> bool {
    if b.len() < 56 || &b[0..4] != b"FILE" { return false; }
    let uo = le16(b, 4); let uc = le16(b, 6);
    let fa = le16(b, 20); let alloc = le32(b, 28);
    (uo == 0x30 || uo == 0x2A) && (2..=9).contains(&uc) && (0x30..=0x48).contains(&fa) && (alloc == 1024 || alloc == 4096)
}
