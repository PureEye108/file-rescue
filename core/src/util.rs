use chrono::{Local, NaiveDate, TimeZone};

#[inline] pub fn le16(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
#[inline] pub fn le32(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
#[inline] pub fn le64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8]; a.copy_from_slice(&b[o..o + 8]); u64::from_le_bytes(a)
}
#[inline] pub fn be16(b: &[u8], o: usize) -> u16 { u16::from_be_bytes([b[o], b[o + 1]]) }
#[inline] pub fn be32(b: &[u8], o: usize) -> u32 { u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }
#[inline] pub fn be64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8]; a.copy_from_slice(&b[o..o + 8]); u64::from_be_bytes(a)
}

pub fn utf16le(b: &[u8]) -> String {
    let v: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&v)
}

/// Windows FILETIME (100 ns since 1601) to unix seconds (UTC).
pub fn filetime_to_unix(ft: u64) -> Option<i64> {
    if ft == 0 { return None; }
    let s = (ft / 10_000_000) as i64 - 11_644_473_600;
    if !(0..=4_102_444_800).contains(&s) { return None; } // 1970..2100
    Some(s)
}

/// DOS date + time (local time) to unix seconds, using this computer's time zone.
/// `utc_off_quarters`: Some(n) when the entry stores its own UTC offset (exFAT), in 15 minute steps.
pub fn dos_to_unix(date: u16, time: u16, utc_off_quarters: Option<i32>) -> Option<i64> {
    let y = 1980 + (date >> 9) as i32;
    let m = ((date >> 5) & 15) as u32;
    let d = (date & 31) as u32;
    let hh = (time >> 11) as u32;
    let mm = ((time >> 5) & 63) as u32;
    let ss = ((time & 31) * 2) as u32;
    let nd = NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(hh.min(23), mm.min(59), ss.min(59))?;
    match utc_off_quarters {
        Some(q) => Some(nd.and_utc().timestamp() - (q as i64) * 900),
        None => Local.from_local_datetime(&nd).earliest().map(|t| t.timestamp()),
    }
}

/// "YYYY:MM:DD HH:MM:SS" (EXIF) to unix seconds, taken as local time.
pub fn exif_to_unix(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 { return None; }
    let n = |a: usize, l: usize| -> Option<u32> { std::str::from_utf8(&b[a..a + l]).ok()?.parse().ok() };
    let nd = NaiveDate::from_ymd_opt(n(0, 4)? as i32, n(5, 2)?, n(8, 2)?)?.and_hms_opt(n(11, 2)?, n(14, 2)?, n(17, 2)?)?;
    if nd.and_utc().timestamp() < 315_532_800 { return None; }
    Local.from_local_datetime(&nd).earliest().map(|t| t.timestamp())
}

pub fn fmt_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64; let mut i = 0;
    while v >= 1024.0 && i < 4 { v /= 1024.0; i += 1; }
    if i == 0 { format!("{} B", n) } else if v >= 100.0 { format!("{:.0} {}", v, U[i]) } else { format!("{:.1} {}", v, U[i]) }
}

pub fn fmt_time(t: Option<i64>) -> String {
    match t.and_then(|t| Local.timestamp_opt(t, 0).single()) {
        Some(d) => d.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

/// Make a name safe to create on Windows.
pub fn safe_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| match c {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        c if (c as u32) < 32 => '_',
        c => c,
    }).collect();
    while s.ends_with('.') || s.ends_with(' ') { s.pop(); }
    if s.is_empty() { s.push('_'); }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RES: [&str; 22] = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    if RES.contains(&stem.as_str()) { s.insert(0, '_'); }
    if s.chars().count() > 200 {
        let ext = s.rsplit_once('.').map(|(_, e)| e.to_string()).filter(|e| e.len() <= 10);
        let keep: String = s.chars().take(180).collect();
        s = match ext { Some(e) => format!("{}.{}", keep, e), None => keep };
    }
    s
}

pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') { Some((_, e)) if e.len() <= 8 => e.to_ascii_lowercase(), _ => String::new() }
}
