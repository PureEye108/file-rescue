//! Damage practice drives at random and scan them: must never panic, hang or use up the memory.
//! fuzz <seconds> <seed> <image>...
use rescue_core::carve;
use rescue_core::model::EntryReader;
use rescue_core::scan::{scan, Progress, ScanOptions};
use rescue_core::source::{Source, Src};
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0.wrapping_mul(0x2545F4914F6CDD1D) }
    fn below(&mut self, n: u64) -> u64 { if n == 0 { 0 } else { self.next() % n } }
}
/// The image with some sectors changed, some unreadable, maybe cut short.
struct Overlay { base: Arc<Vec<u8>>, size: u64, secs: BTreeMap<u64, Vec<u8>>, bad: Vec<(u64, u64)> }
impl Overlay {
    fn sector(&mut self, s: u64) -> &mut Vec<u8> {
        let b = self.base.clone();
        self.secs.entry(s).or_insert_with(|| { let o = (s * 512) as usize; b[o..o + 512].to_vec() })
    }
}
impl Source for Overlay {
    fn size(&self) -> u64 { self.size }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = off.checked_add(buf.len() as u64).ok_or(io::ErrorKind::InvalidInput)?;
        if end > self.size { return Err(io::ErrorKind::UnexpectedEof.into()); }
        if self.bad.iter().any(|&(a, b)| off < b && end > a) { return Err(io::ErrorKind::Other.into()); }
        buf.copy_from_slice(&self.base[off as usize..end as usize]);
        for (&s, d) in self.secs.range(off / 512..end.div_ceil(512)) {
            let (a, b) = ((s * 512).max(off), (s * 512 + 512).min(end));
            if a < b { buf[(a - off) as usize..(b - off) as usize].copy_from_slice(&d[(a - s * 512) as usize..(b - s * 512) as usize]); }
        }
        Ok(())
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let secs: u64 = a[0].parse().unwrap();
    let mut rng = Rng(a[1].parse::<u64>().unwrap() * 7919 + 1);
    let imgs: Vec<(String, Arc<Vec<u8>>, Vec<u64>)> = a[2..].iter().map(|p| {
        let d = std::fs::read(p).unwrap();
        // interesting sectors: boot area, file records, folder entries, tables
        let mut hot: Vec<u64> = (0..64).collect();
        for s in 0..d.len() as u64 / 512 {
            let b = &d[(s * 512) as usize..(s * 512 + 512) as usize];
            let ex = (0..16).any(|k| b[k * 32] & 0x7F == 5 && b[k * 32 + 1] >= 2 && b[k * 32 + 1] <= 18 && (k == 15 || b[k * 32 + 32] & 0x7F == 0x40));
            if b.starts_with(b"FILE") || (s % 2 == 1 && d[(s * 512 - 512) as usize..].starts_with(b"FILE")) || ex || b.starts_with(b".       ") { hot.push(s); }
            else if carve::detect(b).is_some() { hot.push(s); }
        }
        (p.clone(), Arc::new(d), hot)
    }).collect();
    static HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::panic::set_hook(Box::new(|i| { HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); println!("panicked {}", i.location().map(|l| l.to_string()).unwrap_or_default()); println!("{}", std::backtrace::Backtrace::force_capture().to_string().lines().filter(|l| l.contains("rescue_core::")).take(4).collect::<Vec<_>>().join(" <")); }));
    let t0 = Instant::now();
    let (mut n, mut worst, mut files) = (0u64, (Duration::ZERO, String::new()), 0u64);
    let mut failures = 0;
    while t0.elapsed() < Duration::from_secs(secs) {
        let (name, base, hot) = &imgs[rng.below(imgs.len() as u64) as usize];
        let start = rng.0;
        let mut o = Overlay { base: base.clone(), size: base.len() as u64, secs: BTreeMap::new(), bad: vec![] };
        let total = o.size / 512;
        for _ in 0..1 + rng.below(12) {
            let s = if rng.below(8) == 0 { rng.below(total) } else if rng.below(4) == 0 { rng.below(32) } else { hot[rng.below(hot.len() as u64) as usize] };
            let (kind, at, v) = (rng.below(7), rng.below(505) as usize, rng.next());
            let x = [0u64, 1, 0xFF, 0x7FFF_FFFF, 0xFFFF_FFFF, u64::MAX, i64::MAX as u64, 1 << 40, v][rng.below(9) as usize];
            let sec = o.sector(s);
            match kind {
                0 => sec[at] ^= 1 << (v % 8),
                1 => sec[at] = v as u8,
                2 => sec[at..at + 2].copy_from_slice(&(x as u16).to_le_bytes()),
                3 => { let at = at & !3; sec[at..at + 4].copy_from_slice(&(x as u32).to_le_bytes()) }
                4 => { let at = (at & !7).min(504); sec[at..at + 8].copy_from_slice(&x.to_le_bytes()) }
                5 => sec.iter_mut().for_each(|b| *b = 0),
                _ => { for k in 0..64 { let i = (at + k) % 512; sec[i] = (v >> (k % 56)) as u8; } }
            }
        }
        if rng.below(6) == 0 { o.size = (1 + rng.below(total)) * 512 - if rng.below(3) == 0 { rng.below(511) } else { 0 }; }
        if rng.below(5) == 0 { for _ in 0..1 + rng.below(4) { let s = rng.below(o.size); o.bad.push((s / 512 * 512, s / 512 * 512 + 512 * (1 + rng.below(16)))); } }
        let src: Src = Arc::new(o);
        let deep = rng.below(2) == 0;
        let t = Instant::now();
        let s2 = src.clone();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let r = scan(s2.clone(), &ScanOptions { deep, skip_used: true, check_content: true }, &Progress::new());
            let mut buf = vec![0u8; 65536];
            for e in r.entries.iter().take(400) {
                let mut rd = EntryReader::new(&*s2, e);
                for p in [0, e.size / 2, e.size.saturating_sub(70)] { let _ = rd.read_at(p, &mut buf); }
            }
            r.entries.len()
        }));
        let el = t.elapsed();
        let r = if HITS.swap(0, std::sync::atomic::Ordering::Relaxed) > 0 { Err(Box::new(0) as Box<dyn std::any::Any + Send>) } else { r };
        match r { Ok(k) => files += k as u64, Err(_) => { failures += 1; println!("PANIC image {} state {} deep {}", name, start, deep); if failures > 10 { break; } } }
        if el > worst.0 { worst = (el, format!("{} state {} deep {}", name, start, deep)); }
        n += 1;
    }
    println!("damaged drives tried: {}  crashes: {}  files listed: {}  slowest: {:.2}s ({})", n, failures, files, worst.0.as_secs_f64(), worst.1);
    std::process::exit(if failures > 0 || worst.0 > Duration::from_secs(20) { 1 } else { 0 });
}
