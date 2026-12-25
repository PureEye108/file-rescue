//! Recycle Bin: Windows renames a deleted file to "$R" + 6 characters and keeps the original
//! path in a small "$I" file beside it. Put the original names and folders back.
use crate::model::*;
use crate::source::Source;
use crate::util::*;
use std::collections::HashMap;

pub const BIN: &str = "Recycle Bin";

/// Read a "$I" file: the full original path, for example `E:\Photos\Hội An\DSC_0001.JPG`.
pub fn parse_info(b: &[u8]) -> Option<String> {
    if b.len() < 28 { return None; }
    let raw: &[u8] = match le64(b, 0) {
        1 => &b[24..b.len().min(24 + 520)],
        2 => {
            let n = le32(b, 24) as usize;
            if n < 4 || n > 32768 { return None; }
            &b[28..b.len().min(28 + n * 2)]
        }
        _ => return None,
    };
    let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    let s = String::from_utf16(&units).ok()?;
    let c: Vec<char> = s.chars().take(3).collect();
    let drive = c.len() == 3 && c[0].is_ascii_alphabetic() && c[1] == ':' && c[2] == '\\';
    if !(drive || s.starts_with(r"\\")) || s.chars().any(|c| (c as u32) < 32) { return None; }
    Some(s)
}

/// "$RABC123.jpg" -> ("R", "ABC123.JPG"). The first letter may be lost ("_") on FAT drives.
fn split_bin_name(n: &str) -> Option<(char, String)> {
    let mut it = n.chars();
    let first = it.next()?;
    if first != '$' && first != '_' { return None; }
    let k = it.next()?.to_ascii_uppercase();
    if k != 'I' && k != 'R' { return None; }
    let rest: String = it.collect();
    let stem = rest.split('.').next().unwrap_or("");
    if stem.len() != 6 || !stem.chars().all(|c| c.is_ascii_alphanumeric()) { return None; }
    Some((k, rest.to_ascii_uppercase()))
}

fn split_original(p: &str) -> (String, String) {
    let no_drive = if p.len() > 2 && p.as_bytes()[1] == b':' { &p[3..] } else { p.trim_start_matches('\\') };
    let parts: Vec<&str> = no_drive.split('\\').filter(|s| !s.is_empty()).collect();
    match parts.split_last() {
        Some((n, dirs)) => (std::iter::once(BIN).chain(dirs.iter().copied()).collect::<Vec<_>>().join("/"), n.to_string()),
        None => (BIN.to_string(), String::new()),
    }
}

fn in_bin(path: &str) -> bool {
    path.split('/').any(|p| {
        let u = p.to_ascii_uppercase();
        u == "$RECYCLE.BIN" || u == "RECYCLER" || u == ".TRASHES" || (u.starts_with(".TRASH-") && u.len() > 7)
    })
}

/// Rename bin entries to their original names; files still in the bin count as deleted.
/// Returns how many files got their name back.
pub fn restore_names(src: &dyn Source, entries: &mut Vec<Entry>) -> usize {
    // (folder, key) -> original path
    let mut info: HashMap<(String, String), String> = HashMap::new();
    let mut used_info: Vec<bool> = vec![false; entries.len()];
    let mut info_index: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if e.size < 28 || e.size > 70_000 || e.origin == Origin::Content { continue; }
        let Some(('I', key)) = split_bin_name(&e.name) else { continue };
        let head = EntryReader::new(src, e).read_head(70_000);
        if let Some(p) = parse_info(&head) {
            let k = (e.path.clone(), key);
            info_index.entry(k.clone()).or_default().push(i);
            // a file that still exists knows better than an old leftover
            if !e.deleted || !info.contains_key(&k) { info.insert(k, p); }
        }
    }
    let mut n = 0;
    for e in entries.iter_mut() {
        if e.origin == Origin::Content { continue; }
        if !e.deleted && in_bin(&e.path) && !matches!(split_bin_name(&e.name), Some(('I', _))) && !e.name.eq_ignore_ascii_case("desktop.ini") && !e.name.ends_with(".trashinfo") {
            e.deleted = true;
            e.notes |= NOTE_IN_BIN;
        }
        // the file itself
        if let Some(('R', key)) = split_bin_name(&e.name) {
            let k = (e.path.clone(), key);
            if let Some(orig) = info.get(&k) {
                let (dir, name) = split_original(orig);
                if !name.is_empty() {
                    for &j in &info_index[&k] { used_info[j] = true; }
                    e.path = dir; e.name = name; n += 1;
                    continue;
                }
            }
        }
        // a file inside a deleted folder ".../$RABC123/sub/file"
        if info.is_empty() || !e.path.contains("R") && !e.path.contains("r") { continue; }
        let parts: Vec<&str> = e.path.split('/').collect();
        let mut new_path = None;
        for (d, part) in parts.iter().enumerate() {
            if let Some(('R', key)) = split_bin_name(part) {
                let k = (parts[..d].join("/"), key);
                if let Some(orig) = info.get(&k) {
                    let (dir, name) = split_original(orig);
                    for &j in &info_index[&k] { used_info[j] = true; }
                    let mut v = vec![dir, name];
                    v.extend(parts[d + 1..].iter().map(|s| s.to_string()));
                    new_path = Some(v.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/"));
                    break;
                }
            }
        }
        if let Some(p) = new_path { e.path = p; n += 1; }
    }
    // the little "$I" files have done their work
    let mut i = 0;
    entries.retain(|_| { i += 1; !used_info[i - 1] });
    n
}
