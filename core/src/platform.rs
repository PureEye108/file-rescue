//! Things that depend on the operating system: listing drives, admin rights, safety checks.
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct DriveInfo {
    /// Path to open, e.g. `\\.\E:` or `\\.\PhysicalDrive1`.
    pub open_path: String,
    pub is_disk: bool,
    /// Short name to show: "E:", "sdb1", "disk4s1".
    pub name: String,
    /// Where it is mounted (macOS, Linux).
    pub mount: String,
    pub letter: Option<char>,
    pub label: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
    pub removable: bool,
    pub model: String,
    pub usb: bool,
    /// Some(true): solid-state drive. Some(false): spinning disk. None: unknown.
    pub ssd: Option<bool>,
    pub trim: Option<bool>,
    pub disk_number: Option<u32>,
}

#[cfg(windows)]
pub mod win {
    use super::DriveInfo;
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(h: *mut c_void, code: u32, inb: *const c_void, inlen: u32, outb: *mut c_void, outlen: u32, ret: *mut u32, ov: *mut c_void) -> i32;
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(root: *const u16, name: *mut u16, namelen: u32, serial: *mut u32, maxcomp: *mut u32, flags: *mut u32, fs: *mut u16, fslen: u32) -> i32;
        fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn GetVolumePathNameW(file: *const u16, out: *mut u16, len: u32) -> i32;
        fn SetErrorMode(mode: u32) -> u32;
    }
    #[link(name = "user32")]
    extern "system" { fn MessageBoxW(h: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32; }
    #[link(name = "shell32")]
    extern "system" {
        fn IsUserAnAdmin() -> i32;
        fn ShellExecuteW(hwnd: *mut c_void, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }

    const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;
    const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
    const FSCTL_ALLOW_EXTENDED_DASD_IO: u32 = 0x0009_0083;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;

    pub fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }
    fn from_w(b: &[u16]) -> String { let n = b.iter().position(|&c| c == 0).unwrap_or(b.len()); String::from_utf16_lossy(&b[..n]) }

    fn ioctl(f: &File, code: u32, inb: &[u8], out: &mut [u8]) -> io::Result<u32> {
        let mut ret = 0u32;
        let ok = unsafe {
            DeviceIoControl(f.as_raw_handle() as *mut c_void, code,
                if inb.is_empty() { std::ptr::null() } else { inb.as_ptr() as *const c_void }, inb.len() as u32,
                if out.is_empty() { std::ptr::null_mut() } else { out.as_mut_ptr() as *mut c_void }, out.len() as u32,
                &mut ret, std::ptr::null_mut())
        };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(ret) }
    }

    /// (size in bytes, bytes per sector)
    pub fn device_size(f: &File) -> io::Result<(u64, u32)> {
        let mut sector = 512u32;
        let mut geo = [0u8; 256];
        let geo_ok = ioctl(f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geo).is_ok();
        if geo_ok {
            let s = u32::from_le_bytes([geo[20], geo[21], geo[22], geo[23]]);
            if s.is_power_of_two() && (512..=4096).contains(&s) { sector = s; }
        }
        let mut len = [0u8; 8];
        if ioctl(f, IOCTL_DISK_GET_LENGTH_INFO, &[], &mut len).is_ok() {
            return Ok((u64::from_le_bytes(len), sector));
        }
        if geo_ok {
            let mut a = [0u8; 8]; a.copy_from_slice(&geo[24..32]);
            return Ok((u64::from_le_bytes(a), sector));
        }
        Err(io::Error::last_os_error())
    }

    pub fn allow_extended_io(f: &File) { let _ = ioctl(f, FSCTL_ALLOW_EXTENDED_DASD_IO, &[], &mut []); }

    fn open_query(path: &str) -> Option<File> {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().access_mode(0).share_mode(7).open(path).ok()
    }

    fn device_number(f: &File) -> Option<u32> {
        let mut out = [0u8; 12];
        ioctl(f, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut out).ok()?;
        Some(u32::from_le_bytes([out[4], out[5], out[6], out[7]]))
    }

    fn storage_props(f: &File, d: &mut DriveInfo) {
        // device descriptor: model, bus, removable
        let mut q = [0u8; 12];
        let mut out = [0u8; 1024];
        if let Ok(n) = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut out) {
            if n >= 36 {
                let zs = |off: usize| -> String {
                    if off == 0 || off >= out.len() { return String::new(); }
                    let e = out[off..].iter().position(|&c| c == 0).unwrap_or(0);
                    String::from_utf8_lossy(&out[off..off + e]).trim().to_string()
                };
                let vendor = zs(u32::from_le_bytes([out[12], out[13], out[14], out[15]]) as usize);
                let product = zs(u32::from_le_bytes([out[16], out[17], out[18], out[19]]) as usize);
                d.model = format!("{} {}", vendor, product).trim().to_string();
                d.removable = d.removable || out[10] != 0;
                d.usb = u32::from_le_bytes([out[28], out[29], out[30], out[31]]) == 7;
            }
        }
        // seek penalty: no penalty = solid state
        q[0] = 7;
        let mut o2 = [0u8; 16];
        if let Ok(n) = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut o2) { if n >= 9 { d.ssd = Some(o2[8] == 0); } }
        q[0] = 8;
        let mut o3 = [0u8; 16];
        if let Ok(n) = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, &mut o3) { if n >= 9 { d.trim = Some(o3[8] != 0); } }
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        let mut v = Vec::new();
        unsafe { SetErrorMode(1); } // no "insert a disk" pop-ups
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if mask & (1 << i) == 0 { continue; }
            let letter = (b'A' + i as u8) as char;
            let root = w(&format!("{}:\\", letter));
            let ty = unsafe { GetDriveTypeW(root.as_ptr()) };
            if ty != 2 && ty != 3 { continue; } // removable or fixed only
            let mut d = DriveInfo { open_path: format!(r"\\.\{}:", letter), letter: Some(letter), name: format!("{}:", letter), removable: ty == 2, ..Default::default() };
            let mut name = [0u16; 261]; let mut fs = [0u16; 261];
            let ok = unsafe { GetVolumeInformationW(root.as_ptr(), name.as_mut_ptr(), 261, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), fs.as_mut_ptr(), 261) };
            if ok != 0 { d.label = from_w(&name); d.fs = from_w(&fs); } else { d.fs = "RAW".into(); }
            let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
            if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, &mut free) } != 0 { d.total = total; d.free = free; }
            if let Some(f) = open_query(&d.open_path) {
                d.disk_number = device_number(&f);
                storage_props(&f, &mut d);
                if d.total == 0 { if let Ok((s, _)) = device_size(&f) { d.total = s; } }
            }
            if d.total == 0 {
                if let Ok(f) = std::fs::OpenOptions::new().read(true).open(&d.open_path) { if let Ok((s, _)) = device_size(&f) { d.total = s; } }
            }
            v.push(d);
        }
        for n in 0..32u32 {
            let p = format!(r"\\.\PhysicalDrive{}", n);
            let Some(f) = open_query(&p) else { continue };
            let mut d = DriveInfo { open_path: p, is_disk: true, name: format!("Disk {}", n), disk_number: Some(n), ..Default::default() };
            storage_props(&f, &mut d);
            if let Ok((s, _)) = device_size(&f) { d.total = s; }
            v.push(d);
        }
        v
    }

    pub fn message(title: &str, text: &str) { unsafe { MessageBoxW(std::ptr::null_mut(), w(text).as_ptr(), w(title).as_ptr(), 0x30); } }

    pub fn is_admin() -> bool { unsafe { IsUserAnAdmin() != 0 } }

    /// Start this program again with administrator rights (shows the Windows prompt). True if it was started.
    pub fn relaunch_as_admin(args: &str) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let exe = w(&exe.to_string_lossy());
        let r = unsafe { ShellExecuteW(std::ptr::null_mut(), w("runas").as_ptr(), exe.as_ptr(), w(args).as_ptr(), std::ptr::null(), 1) };
        r > 32
    }

    pub fn open_in_explorer(path: &str) {
        unsafe { ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), w(path).as_ptr(), std::ptr::null(), std::ptr::null(), 1); }
    }

    /// Drive letter (upper case) and disk number of the volume that holds `path`.
    pub fn volume_of(path: &std::path::Path) -> (Option<char>, Option<u32>) {
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let mut out = [0u16; 300];
        let ok = unsafe { GetVolumePathNameW(w(&full.to_string_lossy()).as_ptr(), out.as_mut_ptr(), 300) };
        if ok == 0 { return (None, None); }
        let root = from_w(&out);
        let letter = root.chars().next().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase());
        let disk = letter.and_then(|l| open_query(&format!(r"\\.\{}:", l))).and_then(|f| device_number(&f));
        (letter, disk)
    }

    pub fn free_space(path: &std::path::Path) -> Option<u64> {
        let mut p = path.to_path_buf();
        while !p.exists() { if !p.pop() { return None; } }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(w(&p.to_string_lossy()).as_ptr(), &mut avail, &mut total, &mut free) } != 0 { Some(avail) } else { None }
    }
}

/// Linux: drives from /sys, mounted places from /proc.
#[cfg(target_os = "linux")]
pub mod nix {
    use super::DriveInfo;
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::path::{Path, PathBuf};

    fn read(p: impl AsRef<Path>) -> String { fs::read_to_string(p).unwrap_or_default().trim().to_string() }
    fn unescape(s: &str) -> String {
        // /proc writes spaces as \040; other bytes stay as they are
        let b = s.as_bytes(); let mut o = Vec::new(); let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\' && i + 3 < b.len() { if let Some(v) = std::str::from_utf8(&b[i + 1..i + 4]).ok().and_then(|x| u8::from_str_radix(x, 8).ok()) { o.push(v); i += 4; continue; } }
            o.push(b[i]); i += 1;
        }
        String::from_utf8_lossy(&o).to_string()
    }
    /// (device path, mounted folder, file system)
    pub fn mounts() -> Vec<(String, String, String)> {
        read("/proc/self/mountinfo").lines().filter_map(|l| {
            let (a, b) = l.split_once(" - ")?;
            let at = a.split(' ').nth(4)?;
            let mut t = b.split(' ');
            let (fs, dev) = (t.next()?, t.next()?);
            Some((unescape(dev), unescape(at), fs.to_string()))
        }).collect()
    }
    fn dev_name(p: &str) -> Option<String> {
        let c = fs::canonicalize(p).ok()?;
        let n = c.strip_prefix("/dev").ok()?.to_string_lossy().trim_start_matches('/').to_string();
        if Path::new("/sys/class/block").join(&n).exists() { Some(n) } else { None }
    }
    /// The device itself, the disk it is on, and the devices below it (encryption, LVM, RAID).
    fn family(name: &str) -> HashSet<String> {
        let mut out = HashSet::new(); let mut todo = vec![name.to_string()];
        while let Some(n) = todo.pop() {
            if !out.insert(n.clone()) { continue; }
            let sys = Path::new("/sys/class/block").join(&n);
            if sys.join("partition").exists() {
                if let Some(d) = fs::canonicalize(&sys).ok().and_then(|c| c.parent().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_string())) { todo.push(d); }
            }
            if let Ok(r) = fs::read_dir(sys.join("slaves")) { for e in r.flatten() { todo.push(e.file_name().to_string_lossy().to_string()); } }
        }
        out
    }
    pub fn devices_of(dest: &Path) -> HashSet<String> {
        let Ok(p) = fs::canonicalize(dest) else { return HashSet::new() };
        // the last mount wins when several cover the same folder
        let best = mounts().into_iter().enumerate().filter(|(_, m)| p.starts_with(&m.1)).max_by_key(|(i, m)| (m.1.len(), *i));
        let mut set = best.and_then(|(_, m)| dev_name(&m.0)).map(|n| family(&n)).unwrap_or_default();
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = fs::metadata(&p) {
            let (maj, min) = ((m.dev() >> 8) & 0xFFF, (m.dev() & 0xFF) | ((m.dev() >> 12) & 0xFFF00));
            if let Ok(c) = fs::canonicalize(format!("/sys/dev/block/{}:{}", maj, min)) { if let Some(n) = c.file_name() { set.extend(family(&n.to_string_lossy())); } }
        }
        set
    }
    pub fn source_name(open_path: &str) -> Option<String> { dev_name(open_path) }

    pub fn list_drives() -> Vec<DriveInfo> {
        let mut v = Vec::new();
        let mnt = mounts();
        let mut labels: HashMap<String, String> = HashMap::new();
        if let Ok(r) = fs::read_dir("/dev/disk/by-label") {
            for e in r.flatten() {
                if let Ok(c) = fs::canonicalize(e.path()) {
                    // udev writes unusual characters as \x20
                    let raw = e.file_name().to_string_lossy().to_string(); let mut o = Vec::new(); let b = raw.as_bytes(); let mut i = 0;
                    while i < b.len() { if b[i] == b'\\' && i + 3 < b.len() && b[i + 1] == b'x' { if let Ok(x) = u8::from_str_radix(&raw[i + 2..i + 4], 16) { o.push(x); i += 4; continue; } } o.push(b[i]); i += 1; }
                    labels.insert(c.to_string_lossy().to_string(), String::from_utf8_lossy(&o).to_string());
                }
            }
        }
        let mut disks: Vec<PathBuf> = fs::read_dir("/sys/block").map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        disks.sort();
        for d in disks {
            let name = d.file_name().unwrap_or_default().to_string_lossy().to_string();
            if ["ram", "zram", "sr", "fd"].iter().any(|p| name.starts_with(p)) { continue; }
            let size: u64 = read(d.join("size")).parse::<u64>().unwrap_or(0) * 512;
            if size == 0 { continue; }
            let real = fs::canonicalize(&d).unwrap_or_default().to_string_lossy().to_string();
            let base = DriveInfo {
                removable: read(d.join("removable")) == "1", usb: real.contains("/usb"),
                ssd: match read(d.join("queue/rotational")).as_str() { "0" => Some(!name.starts_with("mmcblk")), "1" => Some(false), _ => None },
                trim: Some(read(d.join("queue/discard_max_bytes")).parse::<u64>().unwrap_or(0) > 0),
                model: [read(d.join("device/vendor")), read(d.join("device/model"))].iter().filter(|s| !s.is_empty() && !s.starts_with("0x")).cloned().collect::<Vec<_>>().join(" "), ..Default::default()
            };
            let volume = |n: &str, size: u64| -> DriveInfo {
                let path = format!("/dev/{}", n);
                let m = mnt.iter().find(|m| fs::canonicalize(&m.0).map_or(false, |c| c == Path::new(&path)));
                let mut fsname = m.map(|m| m.2.clone()).unwrap_or_default();
                if matches!(fsname.as_str(), "" | "fuseblk" | "vfat" | "msdos" | "ntfs3" | "exfat") {
                    if let Ok(f) = crate::source::FileSource::open(&path) { let k = crate::source::get(&f, 0, 512).map(|b| crate::parts::detect_fs(&b)); if let Some(k) = k { if k != crate::parts::FsKind::Unknown { fsname = k.name().into(); } } }
                }
                DriveInfo { open_path: path.clone(), name: n.to_string(), label: labels.get(&path).cloned().unwrap_or_default(), fs: fsname, total: size, mount: m.map(|m| m.1.clone()).unwrap_or_default(), ..base.clone() }
            };
            let mut parts: Vec<(String, u64)> = fs::read_dir(&d).map(|r| r.flatten().filter(|e| e.path().join("partition").exists()).map(|e| (e.file_name().to_string_lossy().to_string(), read(e.path().join("size")).parse::<u64>().unwrap_or(0) * 512)).collect()).unwrap_or_default();
            parts.sort_by_key(|p| (p.0.len(), p.0.clone()));
            if parts.is_empty() { let d = volume(&name, size); if d.fs != "squashfs" { v.push(d); } }
            for (n, s) in &parts { v.push(volume(n, *s)); }
            if !parts.is_empty() { v.push(DriveInfo { open_path: format!("/dev/{}", name), name: name.clone(), is_disk: true, total: size, ..base.clone() }); }
        }
        v
    }

    /// Start again as administrator (asks for the password). True if it was started.
    pub fn relaunch_as_admin() -> bool {
        // an AppImage is mounted for this user only: the administrator must open the AppImage file itself
        let exe = match std::env::var_os("APPIMAGE") { Some(p) => std::path::PathBuf::from(p), None => match std::env::current_exe() { Ok(e) => e, Err(_) => return false } };
        let mut c = std::process::Command::new("pkexec");
        c.arg("env");
        for k in ["DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "LANG", "HOME"] { if let Ok(v) = std::env::var(k) { c.arg(format!("{}={}", k, v)); } }
        match c.arg(exe).spawn() {
            // still running after a moment: the password question is open or the app has started
            Ok(mut ch) => { std::thread::sleep(std::time::Duration::from_millis(700)); !matches!(ch.try_wait(), Ok(Some(_))) }
            Err(_) => false,
        }
    }
}

/// macOS: drives from diskutil.
#[cfg(target_os = "macos")]
pub mod nix {
    use super::DriveInfo;
    use std::collections::HashSet;
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::path::Path;
    use std::process::Command;

    extern "C" { fn ioctl(fd: i32, req: u64, ...) -> i32; }
    const DKIOCGETBLOCKSIZE: u64 = 0x4004_6418;
    const DKIOCGETBLOCKCOUNT: u64 = 0x4008_6419;

    /// (size, bytes per sector) of a /dev/disk or /dev/rdisk
    pub fn device_size(f: &File) -> io::Result<(u64, u32)> {
        let (mut bs, mut n) = (0u32, 0u64);
        let ok = unsafe { ioctl(f.as_raw_fd(), DKIOCGETBLOCKSIZE, &mut bs as *mut u32) == 0 && ioctl(f.as_raw_fd(), DKIOCGETBLOCKCOUNT, &mut n as *mut u64) == 0 };
        if ok && bs >= 512 { Ok((n * bs as u64, bs)) } else { Err(io::Error::last_os_error()) }
    }

    fn out(cmd: &str, args: &[&str]) -> String { Command::new(cmd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default() }
    fn unxml(s: &str) -> String { s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&") }
    /// Value of a key in a plist: text, number, or "true"/"false".
    pub fn value(plist: &str, key: &str) -> Option<String> {
        let i = plist.find(&format!("<key>{}</key>", key))?;
        let rest = plist[i..].split_once("</key>")?.1.trim_start();
        if rest.starts_with("<true/>") { return Some("true".into()); }
        if rest.starts_with("<false/>") { return Some("false".into()); }
        let tag = rest.strip_prefix('<')?.split('>').next()?;
        if tag != "string" && tag != "integer" && tag != "real" { return None; }
        let v = rest.split_once('>')?.1; Some(unxml(v.split("</").next()?))
    }
    fn all_values(plist: &str, key: &str) -> Vec<String> {
        let mut v = Vec::new(); let k = format!("<key>{}</key>", key); let mut p = plist;
        while let Some(i) = p.find(&k) { if let Some(x) = value(&p[i..], key) { v.push(x); } p = &p[i + k.len()..]; }
        v
    }
    fn info(id: &str) -> String { out("/usr/sbin/diskutil", &["info", "-plist", id]) }

    fn family(id: &str) -> HashSet<String> {
        let mut set = HashSet::new(); let mut todo = vec![id.trim_start_matches("/dev/").trim_start_matches('r').to_string()];
        while let Some(n) = todo.pop() {
            if n.is_empty() || !set.insert(n.clone()) { continue; }
            let p = info(&n);
            if let Some(w) = value(&p, "ParentWholeDisk") { todo.push(w); }
            // an APFS container lives on a partition of the real disk
            if let Some(i) = p.find("<key>APFSPhysicalStores</key>") { let part = p[i..].split("</array>").next().unwrap_or(""); todo.extend(all_values(part, "APFSPhysicalStore")); todo.extend(all_values(part, "DeviceIdentifier")); }
        }
        set
    }
    pub fn devices_of(dest: &Path) -> HashSet<String> {
        let t = out("/bin/df", &["-P", &dest.to_string_lossy()]);
        match t.lines().nth(1).and_then(|l| l.split_whitespace().next()) { Some(d) if d.starts_with("/dev/") => family(d), _ => HashSet::new() }
    }
    pub fn source_name(open_path: &str) -> Option<String> {
        let n = open_path.strip_prefix("/dev/")?; Some(n.strip_prefix('r').unwrap_or(n).to_string())
    }

    pub fn list_drives() -> Vec<DriveInfo> {
        let mut v = Vec::new();
        let list = out("/usr/sbin/diskutil", &["list", "-plist"]);
        let ids: Vec<String> = list.split_once("<key>AllDisks</key>").map(|x| x.1.split("</array>").next().unwrap_or("").split("<string>").skip(1).filter_map(|s| s.split("</string>").next()).map(|s| s.to_string()).collect()).unwrap_or_default();
        for id in ids {
            let p = info(&id);
            if p.is_empty() { continue; }
            let whole = value(&p, "WholeDisk").as_deref() == Some("true");
            let get = |k: &str| value(&p, k).unwrap_or_default();
            let kind = get("FilesystemType");
            // Apple's own formats cannot be read by this app; its hidden helper volumes only confuse
            if kind == "apfs" || get("Content").starts_with("EF57347C") || get("Content") == "EFI" || get("VolumeName") == "EFI" { continue; }
            let d = DriveInfo {
                open_path: format!("/dev/r{}", id), name: id.clone(), is_disk: whole && !matches!(kind.as_str(), "exfat" | "msdos" | "ntfs"),
                label: get("VolumeName"), fs: match kind.as_str() { "exfat" => "exFAT".into(), "msdos" => get("FilesystemUserVisibleName").replace("MS-DOS (", "").replace(')', ""), "ntfs" => "NTFS".into(), "" => get("Content").replace("Apple_", "").replace("GUID_partition_scheme", "").replace("FDisk_partition_scheme", ""), k => k.to_uppercase() },
                total: value(&p, "Size").or_else(|| value(&p, "TotalSize")).and_then(|s| s.parse().ok()).unwrap_or(0),
                mount: get("MountPoint"), removable: get("RemovableMedia") == "true" || get("Internal") == "false", usb: get("BusProtocol") == "USB",
                ssd: value(&p, "SolidState").map(|s| s == "true"), model: get("MediaName"), ..Default::default()
            };
            if d.total > 0 { v.push(d); }
        }
        v
    }

    pub fn relaunch_as_admin() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let uid = Command::new("/usr/bin/id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let sh = format!("SUDO_UID={} HOME='{}' '{}' >/dev/null 2>&1 &", uid, std::env::var("HOME").unwrap_or_default(), exe.to_string_lossy().replace('\'', "'\\''"));
        let script = format!("do shell script \"{}\" with administrator privileges", sh.replace('\\', "\\\\").replace('"', "\\\""));
        Command::new("/usr/bin/osascript").args(["-e", &script]).status().map_or(false, |s| s.success())
    }
}

#[cfg(all(not(windows), not(target_os = "linux"), not(target_os = "macos")))]
pub mod nix {
    use std::collections::HashSet;
    pub fn list_drives() -> Vec<super::DriveInfo> { Vec::new() }
    pub fn devices_of(_: &std::path::Path) -> HashSet<String> { HashSet::new() }
    pub fn source_name(_: &str) -> Option<String> { None }
    pub fn relaunch_as_admin() -> bool { false }
}

pub fn list_drives() -> Vec<DriveInfo> {
    #[cfg(windows)] { win::list_drives() }
    #[cfg(not(windows))] { nix::list_drives() }
}

#[cfg(unix)]
extern "C" { fn geteuid() -> u32; }

pub fn is_admin() -> bool {
    #[cfg(windows)] { win::is_admin() }
    #[cfg(unix)] { unsafe { geteuid() == 0 } }
}

/// Ask the system to start the app again with administrator rights.
pub fn relaunch_as_admin() -> bool {
    #[cfg(windows)] { win::relaunch_as_admin("") }
    #[cfg(not(windows))] { nix::relaunch_as_admin() }
}

/// Running as administrator on macOS or Linux: saved files should belong to the person, not to root.
#[cfg(unix)]
pub fn give_to_user(p: &Path) {
    use std::os::unix::fs::{chown, MetadataExt};
    if !is_admin() { return; }
    let uid = ["PKEXEC_UID", "SUDO_UID"].iter().find_map(|k| std::env::var(k).ok()).and_then(|v| v.parse::<u32>().ok());
    if let Some(u) = uid {
        let gid = std::env::var("HOME").ok().and_then(|h| std::fs::metadata(h).ok()).filter(|m| m.uid() == u).map(|m| m.gid());
        let _ = chown(p, Some(u), gid);
    }
}
#[cfg(not(unix))]
pub fn give_to_user(_: &Path) {}

/// Show a folder in the file manager.
pub fn open_folder(p: &Path) {
    #[cfg(windows)] { win::open_in_explorer(&p.to_string_lossy()); }
    #[cfg(target_os = "macos")] { let _ = std::process::Command::new("/usr/bin/open").arg(p).spawn(); }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        // as administrator, the file manager must run as the person who started the app
        match std::env::var("PKEXEC_UID").or_else(|_| std::env::var("SUDO_UID")) {
            Ok(u) if is_admin() => { let _ = std::process::Command::new("sudo").args(["-n", "-u", &format!("#{}", u), "env", &format!("XDG_RUNTIME_DIR=/run/user/{}", u), &format!("DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{}/bus", u), "xdg-open"]).arg(p).spawn(); }
            _ => { let _ = std::process::Command::new("xdg-open").arg(p).spawn(); }
        }
    }
}

fn existing(p: &Path) -> std::path::PathBuf {
    let mut p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    while !p.exists() { if !p.pop() { break; } }
    p
}

pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)] { win::free_space(path) }
    #[cfg(not(windows))]
    {
        let o = std::process::Command::new("df").args(["-Pk"]).arg(existing(path)).output().ok()?;
        String::from_utf8_lossy(&o.stdout).lines().nth(1)?.split_whitespace().rev().nth(2)?.parse::<u64>().ok().map(|k| k * 1024)
    }
}

/// Why saving to `dest` is not allowed for this source, if it is not.
/// The rule of the whole program: never write to the drive that is being rescued.
#[derive(Debug, PartialEq, Eq)]
pub enum Unsafe { SameDrive, SameDisk }

pub fn check_destination(source_open_path: &str, dest: &Path) -> Result<(), Unsafe> {
    #[cfg(windows)]
    {
        let sp = source_open_path.to_ascii_uppercase();
        // look at the path as written and at the place it really leads to (links, SUBST letters)
        let here = existing(dest);
        let mut places = vec![here.clone()];
        if let Ok(c) = std::fs::canonicalize(&here) {
            let s = c.to_string_lossy().to_string();
            places.push(std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)));
        }
        for p in places {
            let (letter, disk) = win::volume_of(&p);
            if let Some(rest) = sp.strip_prefix(r"\\.\PHYSICALDRIVE") {
                if let (Ok(n), Some(d)) = (rest.parse::<u32>(), disk) { if n == d { return Err(Unsafe::SameDisk); } }
            } else if let Some(rest) = sp.strip_prefix(r"\\.\") {
                let src_letter = rest.chars().next();
                if src_letter.is_some() && src_letter == letter { return Err(Unsafe::SameDrive); }
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let Some(src) = nix::source_name(source_open_path) else { return Ok(()) }; // an image file
        if nix::devices_of(&existing(dest)).contains(&src) { return Err(Unsafe::SameDrive); }
        Ok(())
    }
}
