#![cfg_attr(windows, windows_subsystem = "windows")]
//! File Rescue - window app. English and Vietnamese.
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use rescue_core::model::*;
use rescue_core::scan::{self, Progress, ScanOptions, ScanResult};
use rescue_core::source::{FileSource, MemSource, Src, SubSource};
use rescue_core::util::*;
use rescue_core::{carve, imaging, parts, platform, recover};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    {
        // reading a drive directly needs administrator rights
        let args: Vec<String> = std::env::args().collect();
        if !platform::is_admin() && !args.iter().any(|a| a == "--no-admin") {
            if platform::win::relaunch_as_admin("") { return Ok(()); }
        }
    }
    // PCs without a proper graphics driver (remote desktop, rescue systems) cannot open the normal window: try the other way
    #[cfg(windows)]
    let wgpu = std::env::args().any(|a| a == "--renderer=wgpu");
    let opts = eframe::NativeOptions {
        #[cfg(windows)]
        renderer: if wgpu { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
        viewport: egui::ViewportBuilder::default().with_icon(icon()).with_inner_size([1240.0, 780.0]).with_min_inner_size([900.0, 560.0]).with_title("File Rescue"),
        ..Default::default()
    };
    let r = eframe::run_native("File Rescue", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))));
    #[cfg(windows)]
    if let Err(e) = &r {
        if !wgpu {
            if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).args(std::env::args().skip(1)).arg("--renderer=wgpu").spawn(); }
            return Ok(());
        }
        platform::win::message("File Rescue", &format!("The window could not be opened: {}\n\nPlease update the graphics driver. file-rescue-cli.exe works without a window.\n\nKhông mở được cửa sổ. Hãy cập nhật trình điều khiển đồ hoạ.", e));
    }
    r
}

fn icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| i.thumbnail(256, 256).to_rgba8()).unwrap_or_default();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

#[derive(Clone, Copy)]
struct L(bool);
impl L { fn t(&self, en: &'static str, vi: &'static str) -> &'static str { if self.0 { vi } else { en } } }

fn settings_file() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(base).join("FileRescue").join("language.txt"))
}

#[derive(Clone)]
struct Chosen { open_path: String, title: String, ssd: Option<bool>, trim: Option<bool> }

fn image_file(p: &std::path::Path) -> Chosen {
    Chosen { open_path: p.to_string_lossy().to_string(), title: p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().to_string(), ssd: None, trim: None }
}

enum JobOut { Scan(ScanResult), Recover(recover::RecoverReport, PathBuf), Image(Result<imaging::ImageReport, String>, PathBuf), Failed(String) }
struct Job { prog: Arc<Progress>, out: Arc<Mutex<Option<JobOut>>>, started: Instant, what: &'static str }

/// Work in the background; whatever happens, the window gets an answer.
fn run_job(out: Arc<Mutex<Option<JobOut>>>, f: impl FnOnce() -> JobOut + Send + 'static) {
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|e| {
            JobOut::Failed(e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())
        });
        if let Ok(mut o) = out.lock() { *o = Some(r); }
    });
}

enum Prev { None, Loading, Image(egui::TextureHandle), Text(String), No }

#[derive(PartialEq, Clone, Copy)]
enum Screen { Home, Setup, Working, Results, RecDone, ImgDone }

#[derive(PartialEq, Clone, Copy)]
enum SortBy { Name, Folder, Size, Date, Chance }

struct App {
    l: L,
    screen: Screen,
    drives: Vec<platform::DriveInfo>,
    show_disks: bool,
    admin: bool,
    chosen: Option<Chosen>,
    base: Option<Src>,
    partitions: Vec<parts::Partition>,
    part_pick: Option<usize>,
    deep: bool,
    skip_used: bool,
    src: Option<Src>,
    job: Option<Job>,
    message: String,
    // results
    res: Option<ScanResult>,
    view: Vec<usize>,
    selected: Vec<bool>,
    sel_count: usize,
    sel_bytes: u64,
    filter: String,
    cat: Option<Category>,
    deleted_only: bool,
    hide_poor: bool,
    hide_empty: bool,
    folder: Option<String>,
    folders: Vec<(String, usize)>,
    sort: SortBy,
    sort_desc: bool,
    current: Option<usize>,
    preview: Prev,
    preview_slot: Arc<Mutex<Option<(usize, Result<(usize, usize, Vec<u8>), String>)>>>,
    keep_folders: bool,
    rec_report: Option<(recover::RecoverReport, PathBuf)>,
    img_report: Option<(Result<imaging::ImageReport, String>, PathBuf)>,
    /// Test switch --dest: save here without asking.
    dest_text: String,
    picker: Option<Picker>,
}

/// What a chosen path is for.
#[derive(Clone, Copy, PartialEq)]
enum Want { SaveFiles, SaveCopy, OpenCopy }

/// Folder chooser inside the window (macOS and Linux: system dialogs often do not work for an administrator).
struct Picker { want: Want, dir: PathBuf, items: Vec<(String, bool)>, file: String, new_folder: String, error: String }
impl Picker {
    #[allow(dead_code)]
    fn new(want: Want) -> Picker {
        let dir = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"));
        let mut p = Picker { want, dir, items: Vec::new(), file: if want == Want::SaveCopy { "drive copy.img".into() } else { String::new() }, new_folder: String::new(), error: String::new() };
        p.load(); p
    }
    fn load(&mut self) {
        self.error.clear();
        match std::fs::read_dir(&self.dir) {
            Ok(r) => {
                let files = self.want == Want::OpenCopy;
                let mut v: Vec<(String, bool)> = r.flatten().map(|e| (e.file_name().to_string_lossy().to_string(), e.path().is_dir())).filter(|(n, d)| !n.starts_with('.') && (*d || files)).collect();
                v.sort_by_key(|(n, d)| (!*d, n.to_lowercase()));
                self.items = v;
            }
            Err(e) => { self.items.clear(); self.error = e.to_string(); }
        }
    }
    fn go(&mut self, p: PathBuf) { self.dir = p; if self.want == Want::OpenCopy { self.file.clear(); } self.load(); }
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        // a font that has Vietnamese letters
        let mut fonts = egui::FontDefinitions::default();
        let ui_font = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").map(egui::FontData::from_owned).unwrap_or_else(|_| egui::FontData::from_static(include_bytes!("../assets/DejaVuSans.ttf")));
        fonts.font_data.insert("ui".into(), ui_font);
        fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "ui".into());
        cc.egui_ctx.set_fonts(fonts);
        let mut style = (*cc.egui_ctx.style()).clone();
        for (_, f) in style.text_styles.iter_mut() { f.size *= 1.15; }
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        // text in the list must not swallow the click that opens a file
        style.interaction.selectable_labels = false;
        cc.egui_ctx.set_style(style);
        for (theme, grey) in [(egui::Theme::Dark, 210u8), (egui::Theme::Light, 40u8)] {
            cc.egui_ctx.style_mut_of(theme, |s| { s.visuals.widgets.noninteractive.fg_stroke.color = egui::Color32::from_gray(grey); s.visuals.widgets.inactive.fg_stroke.color = egui::Color32::from_gray(grey); });
        }
        let vi = settings_file().and_then(|p| std::fs::read_to_string(p).ok()).map_or(false, |s| s.trim() == "vi");
                let mut a = App {
            l: L(vi), screen: Screen::Home, drives: platform::list_drives(), show_disks: false, admin: platform::is_admin(),
            chosen: None, base: None, partitions: Vec::new(), part_pick: None, deep: false, skip_used: true, src: None, job: None, message: String::new(),
            res: None, view: Vec::new(), selected: Vec::new(), sel_count: 0, sel_bytes: 0, filter: String::new(), cat: None, deleted_only: true,
            hide_poor: false, hide_empty: true, folder: None, folders: Vec::new(), sort: SortBy::Folder, sort_desc: false, current: None,
            preview: Prev::None, preview_slot: Arc::new(Mutex::new(None)), keep_folders: true, rec_report: None, img_report: None, dest_text: String::new(), picker: None,
        };
        // for testing: file-rescue <image file> [--deep] [--go] [--dest=<folder>]
        if let Some(d) = std::env::args().find_map(|x| x.strip_prefix("--dest=").map(|v| v.to_string())) { a.dest_text = d; }
        let args: Vec<String> = std::env::args().skip(1).filter(|x| !x.starts_with("--")).collect();
        if let Some(manual) = args.first().cloned() {
            a.choose(image_file(std::path::Path::new(&manual)));
            if std::env::args().any(|x| x == "--deep") { a.deep = true; }
            if std::env::args().any(|x| x == "--go") { a.start_scan(); }
        }
        a
    }

    fn choose(&mut self, c: Chosen) {
        self.message.clear();
        match FileSource::open(&c.open_path) {
            Ok(f) => {
                let base: Src = Arc::new(f);
                self.partitions = parts::probe(&*base);
                self.part_pick = if self.partitions.len() == 1 && self.partitions[0].start == 0 { None } else if self.partitions.is_empty() { None } else { Some(0) };
                // a drive Windows cannot read: go straight to the thorough scan
                self.deep = self.partitions.is_empty() || self.partitions.iter().all(|p| p.fs == parts::FsKind::Unknown);
                self.base = Some(base);
                self.chosen = Some(c);
                self.screen = Screen::Setup;
            }
            Err(e) => {
                self.message = format!("{} {} ({})", self.l.t("Cannot open", "Không mở được"), c.open_path, e);
                if !self.admin { self.message.push_str(self.l.t("  Close the app and start it again with \"Run as administrator\".", "  Hãy đóng ứng dụng và mở lại bằng \"Run as administrator\".")); }
            }
        }
    }

    fn start_scan(&mut self) {
        let Some(base) = self.base.clone() else { return };
        let src: Src = match self.part_pick.and_then(|i| self.partitions.get(i)) {
            Some(p) => Arc::new(SubSource::new(base, p.start, p.len)),
            None => base,
        };
        self.src = Some(src.clone());
        let prog = Progress::new();
        let out = Arc::new(Mutex::new(None));
        let (p2, o2) = (prog.clone(), out.clone());
        let opts = ScanOptions { deep: self.deep, skip_used: self.skip_used, check_content: true };
        run_job(o2, move || JobOut::Scan(scan::scan(src, &opts, &p2)));
        self.job = Some(Job { prog, out, started: Instant::now(), what: "scan" });
        self.screen = Screen::Working;
    }

    fn set_results(&mut self, r: ScanResult) {
        self.selected = vec![false; r.entries.len()];
        self.sel_count = 0; self.sel_bytes = 0;
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for e in &r.entries {
            if !e.deleted { continue; }
            let mut p = String::new();
            for part in e.path.split('/').filter(|s| !s.is_empty()) {
                if !p.is_empty() { p.push('/'); }
                p.push_str(part);
                *m.entry(p.clone()).or_default() += 1;
            }
        }
        self.folders = m.into_iter().collect();
        self.res = Some(r);
        self.folder = None; self.current = None; self.preview = Prev::None;
        self.refilter();
        self.screen = Screen::Results;
    }

    fn refilter(&mut self) {
        let Some(r) = &self.res else { return };
        let needle = self.filter.to_lowercase();
        let mut v: Vec<usize> = (0..r.entries.len()).filter(|&i| {
            let e = &r.entries[i];
            if self.deleted_only && !e.deleted { return false; }
            if self.hide_poor && e.chance == Chance::Poor { return false; }
            if self.hide_empty && e.size == 0 { return false; }
            if let Some(c) = self.cat { if category_of_ext(&ext_of(&e.name)) != c { return false; } }
            if let Some(f) = &self.folder { if !(e.path == *f || e.path.starts_with(&format!("{}/", f))) { return false; } }
            if !needle.is_empty() && !e.name.to_lowercase().contains(&needle) && !e.path.to_lowercase().contains(&needle) { return false; }
            true
        }).collect();
        let es = &r.entries;
        match self.sort {
            SortBy::Name => v.sort_by(|&a, &b| es[a].name.to_lowercase().cmp(&es[b].name.to_lowercase())),
            SortBy::Folder => v.sort_by(|&a, &b| es[a].path.cmp(&es[b].path).then_with(|| es[a].name.cmp(&es[b].name))),
            SortBy::Size => v.sort_by_key(|&a| es[a].size),
            SortBy::Date => v.sort_by_key(|&a| es[a].modified.unwrap_or(0)),
            SortBy::Chance => v.sort_by_key(|&a| es[a].chance),
        }
        if self.sort_desc { v.reverse(); }
        self.view = v;
    }

    fn toggle(&mut self, i: usize, on: bool) {
        if self.selected[i] == on { return; }
        self.selected[i] = on;
        let size = self.res.as_ref().map_or(0, |r| r.entries[i].size);
        if on { self.sel_count += 1; self.sel_bytes += size; } else { self.sel_count -= 1; self.sel_bytes -= size; }
    }

    fn load_preview(&mut self, i: usize, ctx: &egui::Context) {
        let (Some(r), Some(src)) = (&self.res, &self.src) else { return };
        let e = r.entries[i].clone();
        let ext = ext_of(&e.name);
        let cat = category_of_ext(&ext);
        let texty = matches!(ext.as_str(), "txt" | "csv" | "json" | "xml" | "html" | "htm" | "srt" | "vtt" | "md" | "ini" | "log" | "py" | "js" | "css" | "rs" | "bat");
        if texty {
            let mut rd = EntryReader::new(&**src, &e);
            self.preview = Prev::Text(String::from_utf8_lossy(&rd.read_head(6000)).to_string());
            return;
        }
        if cat != Category::Photo || e.size == 0 || e.size > (400 << 20) { self.preview = Prev::No; return; }
        self.preview = Prev::Loading;
        let (src, slot, ctx) = (src.clone(), self.preview_slot.clone(), ctx.clone());
        std::thread::spawn(move || {
            // pictures from a damaged drive can be badly broken: a failed preview must not matter
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(usize, usize, Vec<u8>), String> {
                let mut rd = EntryReader::new(&*src, &e);
                let mut data = vec![0u8; e.size as usize];
                let mut pos = 0usize;
                while pos < data.len() { let n = rd.read_at(pos as u64, &mut data[pos..]).map_err(|x| x.to_string())?; if n == 0 { break; } pos += n; }
                let img = match image::load_from_memory(&data) {
                    Ok(i) if !matches!(ext.as_str(), "nef" | "nrw" | "cr2" | "arw" | "dng" | "pef" | "orf" | "srw" | "rw2" | "raf" | "3fr" | "cr3") => i,
                    _ => {
                        // camera raw: show the largest picture stored inside it
                        let mem = MemSource(data);
                        let mut best: Option<(u64, u64)> = None;
                        let mut tries = 0;
                        for p in memchr::memmem::find_iter(&mem.0, b"\xFF\xD8\xFF") {
                            if tries > 24 { break; }
                            if let Some((o, l)) = best { if (p as u64) < o + l { continue; } }
                            tries += 1;
                            if let Some(c) = carve::carve(&mem, p as u64, carve::Kind::Jpeg) { if best.map_or(true, |b| c.len > b.1) { best = Some((p as u64, c.len)); } }
                        }
                        let (o, l) = best.ok_or("no picture inside")?;
                        image::load_from_memory(&mem.0[o as usize..(o + l) as usize]).map_err(|x| x.to_string())?
                    }
                };
                let img = img.thumbnail(1400, 1400).to_rgba8();
                Ok((img.width() as usize, img.height() as usize, img.into_raw()))
            })).unwrap_or_else(|_| Err("damaged".into()));
            *slot.lock().unwrap() = Some((i, r));
            ctx.request_repaint();
        });
    }

    /// Ask where to save or what to open; the answer comes to `chosen_path`.
    fn ask_path(&mut self, want: Want) {
        if want != Want::OpenCopy && !self.dest_text.is_empty() { let p = PathBuf::from(&self.dest_text); self.chosen_path(want, p); return; }
        #[cfg(windows)]
        {
            let p = match want {
                Want::SaveFiles => rfd::FileDialog::new().pick_folder(),
                Want::SaveCopy => rfd::FileDialog::new().set_file_name("drive copy.img").add_filter("Drive copy", &["img"]).save_file(),
                Want::OpenCopy => rfd::FileDialog::new().add_filter("Drive copy", &["img", "dd", "bin", "raw", "iso"]).add_filter("*", &["*"]).pick_file(),
            };
            if let Some(p) = p { self.chosen_path(want, p); }
        }
        #[cfg(not(windows))]
        { self.picker = Some(Picker::new(want)); }
    }

    fn chosen_path(&mut self, want: Want, p: PathBuf) {
        match want {
            Want::SaveFiles => self.start_recover(p),
            Want::SaveCopy => self.start_image(p),
            Want::OpenCopy => self.choose(image_file(&p)),
        }
    }

    fn ui_picker(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let Some(p) = &mut self.picker else { return };
        let mut go: Option<PathBuf> = None; let mut done: Option<PathBuf> = None; let mut close = false;
        let title = match p.want { Want::SaveFiles => l.t("Choose a folder on another drive", "Chọn một thư mục trên ổ khác"), Want::SaveCopy => l.t("Where to save the drive copy", "Lưu bản sao ổ ở đâu"), Want::OpenCopy => l.t("Open a drive copy", "Mở một bản sao ổ") };
        egui::Window::new(title).collapsible(false).resizable(true).default_size([620.0, 460.0]).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(l.t("Up", "Lên")).clicked() { if let Some(u) = p.dir.parent() { go = Some(u.to_path_buf()); } }
                if let Some(h) = std::env::var_os("HOME") { if ui.button(l.t("Home", "Thư mục chính")).clicked() { go = Some(PathBuf::from(h)); } }
                for d in ["/Volumes", "/media", "/run/media", "/mnt"] { if std::path::Path::new(d).is_dir() && ui.button(d).clicked() { go = Some(PathBuf::from(d)); } }
            });
            ui.label(egui::RichText::new(p.dir.display().to_string()).strong());
            if !p.error.is_empty() { ui.label(&p.error); }
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(280.0).show(ui, |ui| {
                for (n, d) in &p.items {
                    let r = ui.selectable_label(!*d && p.file == *n, if *d { format!("[{}]", n) } else { n.clone() });
                    if r.clicked() { if *d { go = Some(p.dir.join(n)); } else { p.file = n.clone(); } }
                }
                if p.items.is_empty() { ui.label(egui::RichText::new(l.t("(no folders inside)", "(không có thư mục con)")).weak()); }
            });
            ui.separator();
            if p.want != Want::OpenCopy {
                ui.horizontal(|ui| {
                    ui.label(l.t("New folder:", "Thư mục mới:"));
                    ui.add(egui::TextEdit::singleline(&mut p.new_folder).desired_width(220.0));
                    if ui.add_enabled(!p.new_folder.trim().is_empty(), egui::Button::new(l.t("Create", "Tạo"))).clicked() {
                        let d = p.dir.join(safe_name(p.new_folder.trim()));
                        // Nothing may be written before it is clear that this is not the drive being rescued.
                        let ok = self.chosen.as_ref().map_or(true, |c| platform::check_destination(&c.open_path, &d).is_ok());
                        if !ok { p.error = l.t("This is the drive you are rescuing. Choose another drive.", "Đây là ổ đang được cứu dữ liệu. Hãy chọn ổ khác.").into(); }
                        else { match std::fs::create_dir(&d) { Ok(_) => { platform::give_to_user(&d); p.new_folder.clear(); go = Some(d); } Err(e) => p.error = e.to_string() } }
                    }
                });
            }
            if p.want == Want::SaveCopy { ui.horizontal(|ui| { ui.label(l.t("File name:", "Tên tệp:")); ui.add(egui::TextEdit::singleline(&mut p.file).desired_width(300.0)); }); }
            ui.horizontal(|ui| {
                let ready = p.want == Want::SaveFiles || !p.file.trim().is_empty();
                let name = if p.want == Want::OpenCopy { l.t("Open", "Mở") } else { l.t("Save here", "Lưu vào đây") };
                if ui.add_enabled(ready, egui::Button::new(egui::RichText::new(name).strong())).clicked() {
                    done = Some(match p.want { Want::SaveFiles => p.dir.clone(), Want::SaveCopy => p.dir.join(safe_name(p.file.trim())), Want::OpenCopy => p.dir.join(&p.file) });
                }
                if ui.button(l.t("Cancel", "Huỷ")).clicked() { close = true; }
            });
        });
        if let Some(d) = go { p.go(d); }
        if let Some(d) = done { let want = p.want; self.picker = None; self.chosen_path(want, d); }
        else if close { self.picker = None; }
    }

    fn start_recover(&mut self, dest: PathBuf) {
        let l = self.l;
        let Some(ch) = &self.chosen else { return };
        if platform::check_destination(&ch.open_path, &dest).is_err() {
            self.message = l.t("That folder is on the drive you are rescuing. Saving there could destroy the lost files. Choose a folder on a different drive.",
                "Thư mục đó nằm trên chính ổ đang cứu dữ liệu. Lưu vào đó có thể phá hỏng các tệp đã mất. Hãy chọn thư mục trên một ổ khác.").to_string();
            return;
        }
        if let Some(free) = platform::free_space(&dest) {
            if free < self.sel_bytes {
                self.message = format!("{} {} / {}", l.t("Not enough free space in that folder:", "Thư mục đó không đủ chỗ trống:"), fmt_size(free), fmt_size(self.sel_bytes));
                return;
            }
        }
        self.message.clear();
        let (Some(r), Some(src)) = (&self.res, &self.src) else { return };
        let list: Vec<Entry> = (0..r.entries.len()).filter(|&i| self.selected[i]).map(|i| r.entries[i].clone()).collect();
        let prog = Progress::new();
        let out = Arc::new(Mutex::new(None));
        let (p2, o2, src, keep, d2) = (prog.clone(), out.clone(), src.clone(), self.keep_folders, dest.clone());
        run_job(o2, move || {
            let refs: Vec<&Entry> = list.iter().collect();
            let rep = recover::recover(&*src, &refs, &d2, keep, &p2);
            JobOut::Recover(rep, d2)
        });
        self.job = Some(Job { prog, out, started: Instant::now(), what: "recover" });
        self.screen = Screen::Working;
    }

    fn start_image(&mut self, dest: PathBuf) {
        let l = self.l;
        let (Some(ch), Some(base)) = (&self.chosen, &self.base) else { return };
        if platform::check_destination(&ch.open_path, &dest).is_err() {
            self.message = l.t("The copy cannot be saved on the drive that is being copied. Choose another drive.", "Không thể lưu bản sao lên chính ổ đang được sao chép. Hãy chọn ổ khác.").to_string();
            return;
        }
        if let Some(free) = platform::free_space(&dest) {
            if free < base.size() {
                self.message = format!("{} {} / {}", l.t("Not enough free space for the copy:", "Không đủ chỗ trống cho bản sao:"), fmt_size(free), fmt_size(base.size()));
                return;
            }
        }
        self.message.clear();
        let prog = Progress::new();
        let out = Arc::new(Mutex::new(None));
        let (p2, o2, b2, d2) = (prog.clone(), out.clone(), base.clone(), dest.clone());
        run_job(o2, move || {
            let r = imaging::make_image(&*b2, &d2, &p2).map_err(|e| e.to_string());
            JobOut::Image(r, d2)
        });
        self.job = Some(Job { prog, out, started: Instant::now(), what: "image" });
        self.screen = Screen::Working;
    }

    fn chance_text(&self, e: &Entry) -> String {
        let l = self.l;
        let base = match e.chance { Chance::Good => l.t("Good", "Tốt"), Chance::Partial => l.t("Partly", "Một phần"), Chance::Poor => l.t("Poor", "Kém"), Chance::Unknown => l.t("Unknown", "Chưa rõ") };
        let why = if e.notes & NOTE_REUSED != 0 { l.t("space reused", "vùng đã bị ghi đè") }
            else if e.notes & NOTE_WIPED != 0 { l.t("data is empty", "dữ liệu trống") }
            else if e.notes & NOTE_BAD_CONTENT != 0 { l.t("wrong content", "nội dung sai") }
            else if e.notes & NOTE_ENCRYPTED != 0 { l.t("encrypted", "đã mã hoá") }
            else if e.notes & NOTE_FRAG_GUESS != 0 { l.t("pieces guessed", "đoán các mảnh") }
            else if e.notes & NOTE_INCOMPLETE != 0 { l.t("may be cut short", "có thể bị thiếu") }
            else { "" };
        if e.notes & NOTE_IN_BIN != 0 && e.chance == Chance::Good { return format!("{} - {}", base, l.t("still in the Recycle Bin", "còn trong Thùng rác")); }
        if why.is_empty() || e.chance == Chance::Good { base.to_string() } else { format!("{} - {}", base, why) }
    }
}

fn eta(done: u64, total: u64, secs: f64) -> String {
    if done == 0 || total <= done || secs < 2.0 { return String::new(); }
    let left = (total - done) as f64 / (done as f64 / secs);
    if left > 3600.0 { format!("{:.0} h {:.0} min", (left / 3600.0).floor(), (left % 3600.0) / 60.0) } else if left > 60.0 { format!("{:.0} min", left / 60.0) } else { format!("{:.0} s", left) }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let l = self.l;
        // finished jobs
        if let Some(job) = &self.job {
            let done = job.out.lock().unwrap().take();
            match done {
                Some(JobOut::Scan(r)) => { self.job = None; self.set_results(r); }
                Some(JobOut::Recover(rep, d)) => { self.job = None; self.rec_report = Some((rep, d)); self.screen = Screen::RecDone; }
                Some(JobOut::Image(r, d)) => { self.job = None; self.img_report = Some((r, d)); self.screen = Screen::ImgDone; }
                Some(JobOut::Failed(why)) => {
                    let what = job.what;
                    self.job = None;
                    self.message = format!("{} ({})", l.t("The app ran into a problem it did not expect and stopped this step. Nothing on the drive was changed.", "Ứng dụng gặp lỗi không lường trước và đã dừng bước này. Không có gì trên ổ bị thay đổi."), why);
                    self.screen = if what == "recover" { Screen::Results } else { Screen::Setup };
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }
        let got = self.preview_slot.lock().unwrap().take();
        if let Some((i, r)) = got {
            if self.current == Some(i) {
                self.preview = match r {
                    Ok((w, h, rgba)) => Prev::Image(ctx.load_texture("preview", egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::LINEAR)),
                    Err(_) => Prev::No,
                };
            }
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("File Rescue");
                ui.label(egui::RichText::new(format!("v{}", rescue_core::VERSION)).weak());
                if self.screen != Screen::Home && self.screen != Screen::Working {
                    if ui.button(l.t("< Start again", "< Làm lại từ đầu")).clicked() {
                        self.screen = Screen::Home; self.res = None; self.src = None; self.base = None; self.message.clear();
                        self.drives = platform::list_drives();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut vi = self.l.0;
                    if ui.selectable_label(vi, "Tiếng Việt").clicked() { vi = true; }
                    if ui.selectable_label(!vi, "English").clicked() { vi = false; }
                    if vi != self.l.0 {
                        self.l = L(vi);
                        if let Some(p) = settings_file() { if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); } let _ = std::fs::write(p, if vi { "vi" } else { "en" }); }
                    }
                });
            });
            ui.add_space(2.0);
        });
        if !self.message.is_empty() {
            egui::TopBottomPanel::top("msg").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("!  {}", self.message)).strong());
                    if ui.small_button("OK").clicked() { self.message.clear(); }
                });
            });
        }
        match self.screen {
            Screen::Home => self.ui_home(ctx),
            Screen::Setup => self.ui_setup(ctx),
            Screen::Working => self.ui_working(ctx),
            Screen::Results => self.ui_results(ctx),
            Screen::RecDone => self.ui_rec_done(ctx),
            Screen::ImgDone => self.ui_img_done(ctx),
        }
        self.ui_picker(ctx);
    }
}

impl App {
    fn ui_home(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let mut pick: Option<Chosen> = None; let mut open_copy = false; let mut restart = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(egui::RichText::new(l.t("Before you start", "Trước khi bắt đầu")).strong());
                    ui.label(l.t("1. Stop using the drive that lost the files. Do not save or install anything on it.",
                        "1. Ngừng dùng ổ đã mất tệp. Không lưu hay cài bất cứ thứ gì lên ổ đó."));
                    ui.label(l.t("2. This app only reads that drive. It saves what it finds to a different drive that you choose.",
                        "2. Ứng dụng này chỉ đọc ổ đó. Những gì tìm được sẽ lưu sang một ổ khác do bạn chọn."));
                    ui.label(l.t("3. If the drive clicks, disconnects or is very slow, make a drive copy first and scan the copy.",
                        "3. Nếu ổ kêu lách cách, tự ngắt hoặc rất chậm, hãy tạo bản sao ổ trước rồi quét bản sao."));
                });
                if !self.admin {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(l.t("The system lets only an administrator read a drive directly.", "Hệ thống chỉ cho quản trị viên đọc ổ trực tiếp.")).strong());
                        if ui.button(l.t("Start again as administrator", "Mở lại với quyền quản trị")).clicked() { restart = true; }
                    });
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.heading(l.t("Which drive lost the files?", "Ổ nào bị mất tệp?"));
                    if ui.button(l.t("Refresh", "Tải lại")).clicked() { self.drives = platform::list_drives(); }
                });
                let rows: Vec<platform::DriveInfo> = self.drives.iter().filter(|d| !d.is_disk).cloned().collect();
                let disks: Vec<platform::DriveInfo> = self.drives.iter().filter(|d| d.is_disk).cloned().collect();
                let kind = |d: &platform::DriveInfo| -> String {
                    let mut v: Vec<&str> = Vec::new();
                    if d.usb || d.removable { v.push(l.t("removable", "tháo rời")); }
                    match d.ssd { Some(true) => v.push("SSD"), Some(false) => v.push(l.t("hard disk", "ổ cứng")), None => {} }
                    v.join(", ")
                };
                egui::Grid::new("drives").striped(true).num_columns(6).spacing([22.0, 9.0]).show(ui, |ui| {
                    for h in [l.t("Drive", "Ổ"), l.t("Name", "Tên"), l.t("Format", "Định dạng"), l.t("Size", "Dung lượng"), l.t("Kind", "Loại"), ""] { ui.label(egui::RichText::new(h).strong()); }
                    ui.end_row();
                    for d in &rows {
                        ui.label(egui::RichText::new(&d.name).strong());
                        ui.label([&d.label, &d.mount, &d.model].iter().filter(|x| !x.is_empty()).map(|x| x.as_str()).take(2).collect::<Vec<_>>().join("  -  "));
                        ui.label(if d.fs == "RAW" { l.t("unreadable (RAW)", "không đọc được (RAW)").to_string() } else { d.fs.clone() });
                        ui.label(fmt_size(d.total));
                        ui.label(kind(d));
                        if ui.button(l.t("Choose", "Chọn")).clicked() {
                            pick = Some(Chosen { open_path: d.open_path.clone(), title: format!("{} {}", d.name, d.label), ssd: d.ssd, trim: d.trim });
                        }
                        ui.end_row();
                    }
                });
                if rows.is_empty() { ui.label(l.t("No drives listed.", "Không thấy ổ nào.")); }
                ui.add_space(8.0);
                ui.checkbox(&mut self.show_disks, l.t("Show whole disks too (for a drive that has no letter or lost its partitions)", "Hiện cả các đĩa nguyên (cho ổ không có ký tự hoặc mất phân vùng)"));
                if self.show_disks {
                    egui::Grid::new("disks").striped(true).num_columns(4).spacing([22.0, 9.0]).show(ui, |ui| {
                        for d in &disks {
                            ui.label(&d.name);
                            ui.label(&d.model);
                            ui.label(fmt_size(d.total));
                            if ui.button(l.t("Choose", "Chọn")).clicked() {
                                pick = Some(Chosen { open_path: d.open_path.clone(), title: format!("{} {}", d.name, d.model), ssd: d.ssd, trim: d.trim });
                            }
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(12.0);
                ui.separator();
                ui.label(egui::RichText::new(l.t("Or open a drive copy (image file)", "Hoặc mở một bản sao ổ (tệp ảnh đĩa)")).strong());
                ui.horizontal(|ui| {
                    if ui.button(l.t("Open drive copy...", "Mở bản sao ổ...")).clicked() { open_copy = true; }
                });
            });
        });
        if open_copy { self.ask_path(Want::OpenCopy); }
        if restart { if platform::relaunch_as_admin() { std::process::exit(0); } else { self.message = l.t("The app could not be started again as administrator. Start it from a terminal with: sudo ./file-rescue", "Không thể mở lại ứng dụng với quyền quản trị. Hãy mở từ terminal bằng lệnh: sudo ./file-rescue").to_string(); } }
        if let Some(c) = pick { self.choose(c); }
    }

    fn ui_setup(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let Some(ch) = self.chosen.clone() else { self.screen = Screen::Home; return };
        let size = self.base.as_ref().map_or(0, |b| b.size());
        let mut go = false; let mut img = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(format!("{}  ({})", ch.title, fmt_size(size)));
            if ch.ssd == Some(true) {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(egui::RichText::new(l.t("This is an SSD.", "Đây là ổ SSD.")).strong());
                    ui.label(if ch.trim == Some(false) {
                        l.t("TRIM looks switched off for it, so deleted files may still be there.", "TRIM có vẻ đang tắt nên các tệp đã xoá có thể vẫn còn.")
                    } else {
                        l.t("SSDs usually wipe deleted files within seconds or minutes (TRIM). Files deleted from an SSD often cannot be recovered by any software. Formatted or damaged drives and memory cards have a much better chance.",
                            "SSD thường xoá sạch tệp đã xoá sau vài giây hoặc vài phút (TRIM). Tệp đã xoá trên SSD thường không phần mềm nào cứu được. Ổ bị format, bị lỗi và thẻ nhớ có cơ hội cao hơn nhiều.")
                    });
                });
            }
            if self.partitions.len() > 1 || self.partitions.first().map_or(false, |p| p.start != 0) {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(l.t("Which part of the disk?", "Phần nào của đĩa?")).strong());
                for p in &self.partitions {
                    ui.radio_value(&mut self.part_pick, Some(p.index), format!("{} {}  -  {}  {}  {}", l.t("Part", "Phần"), p.index + 1, fmt_size(p.len), p.fs.name(), p.label));
                }
                ui.radio_value(&mut self.part_pick, None, l.t("The whole disk", "Toàn bộ đĩa"));
            } else if self.partitions.is_empty() {
                ui.label(l.t("No readable format was found on it. The thorough scan can still find files.", "Không tìm thấy định dạng đọc được. Quét kỹ vẫn có thể tìm ra tệp."));
            }
            ui.add_space(10.0);
            ui.label(egui::RichText::new(l.t("How to search", "Cách tìm")).strong());
            ui.radio_value(&mut self.deep, false, l.t("Quick scan - files you deleted. Keeps names and folders. Seconds to a few minutes.",
                "Quét nhanh - tệp bạn đã xoá. Giữ tên và thư mục. Vài giây đến vài phút."));
            ui.radio_value(&mut self.deep, true, l.t("Thorough scan - reads the whole drive. For a formatted or damaged drive, or when the quick scan did not find the files. Can take hours on a large drive.",
                "Quét kỹ - đọc toàn bộ ổ. Dành cho ổ bị format hoặc bị lỗi, hoặc khi quét nhanh không thấy tệp. Có thể mất nhiều giờ với ổ lớn."));
            if self.deep {
                ui.indent("deepopt", |ui| {
                    ui.checkbox(&mut self.skip_used, l.t("Skip the space that current files use (much faster, fewer repeats)", "Bỏ qua vùng đang được các tệp hiện có sử dụng (nhanh hơn nhiều, ít trùng lặp)"));
                });
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(egui::RichText::new(l.t("Start scan", "Bắt đầu quét")).strong()).min_size(egui::vec2(170.0, 38.0))).clicked() { go = true; }
                ui.add_space(20.0);
                if ui.button(l.t("Make a drive copy first...", "Tạo bản sao ổ trước...")).on_hover_text(l.t("Copies the whole drive into one file on another drive. Best for a weak drive.", "Sao toàn bộ ổ vào một tệp trên ổ khác. Tốt nhất cho ổ yếu.")).clicked() { img = true; }
            });
        });
        if go { self.start_scan(); }
        if img { self.ask_path(Want::SaveCopy); }
    }

    fn ui_working(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let Some(job) = &self.job else { return };
        let p = &job.prog;
        let (done, total, found, bad) = (p.done.load(Ordering::Relaxed), p.total.load(Ordering::Relaxed), p.found.load(Ordering::Relaxed), p.bad_bytes.load(Ordering::Relaxed));
        let secs = job.started.elapsed().as_secs_f64();
        let stage = p.stage.load(Ordering::Relaxed);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(30.0);
            let title = match job.what {
                "scan" => match stage {
                    scan::STAGE_INDEX => l.t("Reading the drive's file list...", "Đang đọc danh sách tệp của ổ..."),
                    scan::STAGE_SURFACE => l.t("Reading the whole drive...", "Đang đọc toàn bộ ổ..."),
                    scan::STAGE_CHECK => l.t("Checking the files that were found...", "Đang kiểm tra các tệp tìm được..."),
                    _ => l.t("Working...", "Đang xử lý..."),
                },
                "recover" => l.t("Saving the files...", "Đang lưu các tệp..."),
                _ => l.t("Copying the drive...", "Đang sao chép ổ..."),
            };
            ui.heading(title);
            ui.add_space(10.0);
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            if total > 0 { ui.add(egui::ProgressBar::new(frac).show_percentage().desired_width(600.0)); } else { ui.spinner(); }
            ui.add_space(8.0);
            let bytes_stage = job.what != "scan" || stage == scan::STAGE_SURFACE;
            if bytes_stage && total > 0 {
                ui.label(format!("{} / {}    {}/s    {} {}", fmt_size(done), fmt_size(total), fmt_size((done as f64 / secs.max(0.5)) as u64), l.t("time left about", "còn khoảng"), eta(done, total, secs)));
            }
            ui.label(format!("{}: {}", if job.what == "recover" { l.t("Files saved", "Tệp đã lưu") } else { l.t("Found so far", "Đã tìm thấy") }, found));
            if bad > 0 { ui.label(egui::RichText::new(format!("{}: {}", l.t("Unreadable (damaged) data", "Dữ liệu không đọc được (hỏng)"), fmt_size(bad))).strong()); }
            ui.add_space(16.0);
            if ui.button(if job.what == "scan" { l.t("Stop and show what was found", "Dừng và xem những gì đã tìm được") } else { l.t("Stop", "Dừng") }).clicked() { p.cancel.store(true, Ordering::Relaxed); }
        });
    }

    fn ui_results(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let mut refilter = false;
        let mut recover_now = false;
        let (n_all, fs_name, lost_vol, cancelled) = match &self.res { Some(r) => (r.entries.iter().filter(|e| e.deleted).count(), r.fs.name(), r.lost_volumes.clone(), r.cancelled), None => return };
        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{}: {}   ({})", l.t("Ticked", "Đã chọn"), self.sel_count, fmt_size(self.sel_bytes))).strong());
                ui.checkbox(&mut self.keep_folders, l.t("Keep folders", "Giữ thư mục"));
                let b = ui.add_enabled(self.sel_count > 0, egui::Button::new(egui::RichText::new(l.t("Recover ticked files...", "Khôi phục các tệp đã chọn...")).strong()).min_size(egui::vec2(230.0, 34.0)));
                if b.clicked() { recover_now = true; }
                ui.label(egui::RichText::new(l.t("You will choose a folder on another drive.", "Bạn sẽ chọn một thư mục trên ổ khác.")).weak());
            });
            ui.add_space(4.0);
        });
        egui::SidePanel::left("folders").default_width(215.0).show(ctx, |ui| {
            ui.label(egui::RichText::new(l.t("Folders", "Thư mục")).strong());
            if ui.selectable_label(self.folder.is_none(), format!("{} ({})", l.t("Everything", "Tất cả"), n_all)).clicked() { self.folder = None; refilter = true; }
            let rows = self.folders.len();
            egui::ScrollArea::both().auto_shrink([false, false]).show_rows(ui, 22.0, rows, |ui, range| {
                for i in range {
                    let (p, n) = &self.folders[i];
                    let depth = p.matches('/').count();
                    let name = p.rsplit('/').next().unwrap_or(p);
                    let sel = self.folder.as_deref() == Some(p.as_str());
                    ui.horizontal(|ui| {
                        ui.add_space(depth as f32 * 14.0);
                        if ui.selectable_label(sel, format!("{} ({})", name, n)).clicked() { self.folder = Some(p.clone()); refilter = true; }
                    });
                }
            });
        });
        egui::SidePanel::right("preview").default_width(330.0).min_width(300.0).show(ctx, |ui| {
            ui.label(egui::RichText::new(l.t("Preview", "Xem trước")).strong());
            match (self.current, &self.res) {
                (Some(i), Some(r)) => {
                    let e = &r.entries[i];
                    ui.label(egui::RichText::new(&e.name).strong());
                    ui.label(format!("{}   {}", fmt_size(e.size), fmt_time(e.modified)));
                    ui.label(format!("{}: {}", l.t("Chance", "Cơ hội"), self.chance_text(e)));
                    ui.label(egui::RichText::new(match e.origin {
                        Origin::FileSystem => l.t("From the drive's file list", "Từ danh sách tệp của ổ"),
                        Origin::LostIndex => l.t("From an old file list left on the drive", "Từ danh sách tệp cũ còn sót trên ổ"),
                        Origin::Content => l.t("Found by its content; the original name is not known", "Tìm theo nội dung; không biết tên gốc"),
                    }).weak());
                    ui.separator();
                    match &self.preview {
                        Prev::Image(t) => { let s = t.size_vec2(); let w = ui.available_width(); ui.image((t.id(), s * (w / s.x).min(1.0).min(ui.available_height() / s.y))); }
                        Prev::Text(s) => { egui::ScrollArea::vertical().show(ui, |ui| { ui.label(egui::RichText::new(s).monospace()); }); }
                        Prev::Loading => { ui.spinner(); }
                        Prev::No => { ui.label(l.t("No preview for this file. A picture that shows correctly here will be recovered correctly.", "Không xem trước được tệp này. Ảnh hiển thị đúng ở đây thì sẽ được khôi phục đúng.")); }
                        Prev::None => {}
                    }
                }
                _ => { ui.label(l.t("Click a file to see it.", "Bấm vào một tệp để xem.")); }
            }
        });
        let mut click: Option<usize> = None;
        let mut toggles: Vec<(usize, bool)> = Vec::new();
        let mut sort_click: Option<SortBy> = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(l.t("Find:", "Tìm:"));
                if ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(170.0)).changed() { refilter = true; }
                let cats = [(None, l.t("All kinds", "Mọi loại")), (Some(Category::Photo), l.t("Photos", "Ảnh")), (Some(Category::Video), l.t("Videos", "Video")),
                    (Some(Category::Audio), l.t("Audio", "Âm thanh")), (Some(Category::Document), l.t("Documents", "Tài liệu")), (Some(Category::Archive), l.t("Archives", "Tệp nén")), (Some(Category::Other), l.t("Other", "Khác"))];
                for (c, name) in cats { if ui.selectable_label(self.cat == c, name).clicked() { self.cat = c; refilter = true; } }
            });
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut self.deleted_only, l.t("Only lost or deleted files", "Chỉ tệp đã mất hoặc đã xoá")).changed() { refilter = true; }
                if ui.checkbox(&mut self.hide_poor, l.t("Hide poor chance", "Ẩn tệp cơ hội kém")).changed() { refilter = true; }
                if ui.checkbox(&mut self.hide_empty, l.t("Hide empty files", "Ẩn tệp rỗng")).changed() { refilter = true; }
                if ui.button(l.t("Tick all shown", "Chọn tất cả đang hiện")).clicked() { for &i in &self.view { toggles.push((i, true)); } }
                if ui.button(l.t("Untick all", "Bỏ chọn tất cả")).clicked() { for i in 0..self.selected.len() { toggles.push((i, false)); } }
                ui.label(egui::RichText::new(format!("{} {}   ({})", self.view.len(), l.t("files shown", "tệp đang hiện"), fs_name)).weak());
            });
            if cancelled { ui.label(egui::RichText::new(l.t("The scan was stopped early; the list is not complete.", "Đã dừng quét sớm; danh sách chưa đầy đủ.")).strong()); }
            if n_all == 0 {
                ui.label(egui::RichText::new(if self.deep { l.t("Nothing was found.", "Không tìm thấy gì.") } else { l.t("No deleted files in the drive's file list. Go back and try the thorough scan.", "Danh sách tệp của ổ không có tệp đã xoá. Hãy quay lại và thử quét kỹ.") }).strong());
            }
            if !lost_vol.is_empty() {
                ui.label(egui::RichText::new(format!("{} {}", lost_vol.len(), l.t("old partition(s) found: their files are in the folders \"Before the format\" and \"Lost partition\".", "phân vùng cũ đã tìm thấy: tệp nằm trong thư mục \"Before the format\" và \"Lost partition\"."))).weak());
            }
            ui.separator();
            let Some(r) = &self.res else { return };
            let view = &self.view;
            let arrow = |s: SortBy| if self.sort == s { if self.sort_desc { " v" } else { " ^" } } else { "" };
            // in a small window the table can be moved sideways instead of being cut off
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_min_width(720.0);
            TableBuilder::new(ui).striped(true).resizable(true).sense(egui::Sense::click()).cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(26.0)).column(Column::initial(200.0).clip(true)).column(Column::initial(105.0).clip(true))
                .column(Column::initial(76.0)).column(Column::initial(122.0)).column(Column::remainder().at_least(110.0).clip(true))
                .header(24.0, |mut h| {
                    h.col(|_| {});
                    for (s, name) in [(SortBy::Name, l.t("Name", "Tên")), (SortBy::Chance, l.t("Chance", "Cơ hội")), (SortBy::Size, l.t("Size", "Cỡ")), (SortBy::Date, l.t("Changed", "Sửa lúc")), (SortBy::Folder, l.t("Folder", "Thư mục"))] {
                        h.col(|ui| { if ui.button(egui::RichText::new(format!("{}{}", name, arrow(s))).strong()).clicked() { sort_click = Some(s); } });
                    }
                })
                .body(|body| {
                    body.rows(24.0, view.len(), |mut row| {
                        let i = view[row.index()];
                        let e = &r.entries[i];
                        row.set_selected(self.current == Some(i));
                        row.col(|ui| { let mut on = self.selected[i]; if ui.checkbox(&mut on, "").changed() { toggles.push((i, on)); } });
                        row.col(|ui| { ui.label(&e.name); });
                        row.col(|ui| {
                            let t = self.chance_text(e);
                            let t = if !e.deleted { l.t("Not deleted", "Chưa xoá").to_string() } else { t };
                            ui.label(if e.chance == Chance::Good { egui::RichText::new(t) } else { egui::RichText::new(t).italics() });
                        });
                        row.col(|ui| { ui.label(fmt_size(e.size)); });
                        row.col(|ui| { ui.label(fmt_time(e.modified)); });
                        row.col(|ui| { ui.label(&e.path); });
                        if row.response().clicked() { click = Some(i); }
                    });
                });
            });
        });
        for (i, on) in toggles { self.toggle(i, on); }
        if let Some(s) = sort_click { if self.sort == s { self.sort_desc = !self.sort_desc; } else { self.sort = s; self.sort_desc = false; } refilter = true; }
        if refilter { self.refilter(); }
        if let Some(i) = click { self.current = Some(i); self.load_preview(i, ctx); }
        if recover_now { self.ask_path(Want::SaveFiles); }
    }

    fn ui_rec_done(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let mut back = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some((rep, dest)) = &self.rec_report else { return };
            ui.add_space(20.0);
            ui.heading(if rep.cancelled { l.t("Stopped", "Đã dừng") } else { l.t("Finished", "Hoàn tất") });
            ui.label(format!("{}: {}   ({})", l.t("Files saved", "Tệp đã lưu"), rep.ok + rep.with_errors, fmt_size(rep.bytes)));
            if rep.with_errors > 0 { ui.label(egui::RichText::new(format!("{}: {}", l.t("Saved, but parts of the drive could not be read (those parts are empty)", "Đã lưu, nhưng một số phần của ổ không đọc được (phần đó để trống)"), rep.with_errors)).strong()); }
            if rep.failed > 0 { ui.label(egui::RichText::new(format!("{}: {}", l.t("Could not be saved", "Không lưu được"), rep.failed)).strong()); }
            ui.label(format!("{}: {}", l.t("Folder", "Thư mục"), dest.display()));
            ui.label(l.t("A list of the saved files is in \"File Rescue report.csv\" in that folder. Open a few files to check them before you trust the result.",
                "Danh sách tệp đã lưu nằm trong \"File Rescue report.csv\" ở thư mục đó. Hãy mở thử vài tệp để kiểm tra trước khi tin vào kết quả."));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(l.t("Open the folder", "Mở thư mục")).clicked() { platform::open_folder(dest); }
                if ui.button(l.t("Back to the list", "Quay lại danh sách")).clicked() { back = true; }
            });
        });
        if back { self.screen = Screen::Results; }
    }

    fn ui_img_done(&mut self, ctx: &egui::Context) {
        let l = self.l;
        let mut open: Option<String> = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some((rep, dest)) = &self.img_report else { return };
            ui.add_space(20.0);
            match rep {
                Ok(r) => {
                    ui.heading(if r.cancelled { l.t("Copy stopped. Start it again with the same file name to continue.", "Đã dừng sao chép. Chạy lại với cùng tên tệp để tiếp tục.") } else { l.t("Drive copy finished", "Đã sao chép ổ xong") });
                    ui.label(format!("{}   {}", dest.display(), fmt_size(r.bytes)));
                    if r.bad_bytes > 0 { ui.label(egui::RichText::new(format!("{}: {} ({} {})", l.t("Could not be read", "Không đọc được"), fmt_size(r.bad_bytes), r.bad_ranges.len(), l.t("places; listed in a text file next to the copy", "chỗ; liệt kê trong tệp văn bản cạnh bản sao"))).strong()); }
                    if !r.cancelled && ui.button(egui::RichText::new(l.t("Scan this copy now", "Quét bản sao này ngay")).strong()).clicked() { open = Some(dest.to_string_lossy().to_string()); }
                }
                Err(e) => { ui.heading(l.t("The copy failed", "Sao chép thất bại")); ui.label(e); }
            }
        });
        if let Some(p) = open { self.choose(image_file(std::path::Path::new(&p))); }
    }
}
