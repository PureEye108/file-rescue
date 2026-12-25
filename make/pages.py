# Writes docs/index.html, docs/vi.html, README.md and README.vi.md from one set of texts.
import json, os, re, html
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
V = re.search(r'^version = "([^"]+)"', open(R + "/app/Cargo.toml").read(), re.M).group(1)
REPO = "https://github.com/PureEye108/file-rescue"; SITE = "https://pureeye108.github.io/file-rescue/"
sizes = json.load(open(R + "/make/sizes.json")) if os.path.exists(R + "/make/sizes.json") else {}
FILES = [("windows", f"FileRescue-{V}-windows-x64.zip"), ("windows-arm", f"FileRescue-{V}-windows-arm64.zip"), ("mac", f"FileRescue-{V}-macos-apple.dmg"), ("mac-intel", f"FileRescue-{V}-macos-intel.dmg"),
         ("linux", f"FileRescue-{V}-linux-x64.AppImage"), ("linux-arm", f"FileRescue-{V}-linux-arm64.AppImage"), ("practice", "practice-drive.zip")]
T = {
"en": dict(
  lang="en", other="Tiếng Việt", otherfile="vi.html", file="index.html", title="File Rescue: get back deleted or lost files",
  h1="Get your deleted files back.", lead="File Rescue finds deleted photos, videos and documents on hard disks, USB sticks and memory cards, and on drives that were formatted by mistake. Free, offline, no limits, no account.",
  dl="Download", alldl="All downloads", shotalt="File Rescue listing deleted photos with a preview",
  rulesh="Before anything else", rules=[("Stop using the drive.", "Every new file can land on top of a lost one. Do not save, install or copy anything to it."), ("Save to another drive.", "File Rescue only reads the drive you scan. It refuses to save recovered files onto it."), ("Copy a weak drive first.", "If it clicks, disconnects or is very slow, use “Make a drive copy first” and scan the copy. If it gets worse, turn it off and ask a recovery lab.")],
  whath="What happened to your files?", whatcols=("What happened", "What to do", "What usually comes back"),
  what=[("Deleted, or the Recycle Bin was emptied", "Quick scan", "The files with their names and folders, if nothing was written over them"),
        ("Card or drive formatted by mistake", "Thorough scan", "Most files, and most names. The names of the top folders can be gone"),
        ("Windows says the drive must be formatted", "Quick scan, then thorough scan", "Often everything, with names. Do not let Windows format it"),
        ("The partition disappeared", "Thorough scan of the whole disk", "The files of the old partitions, with names"),
        ("Deleted from an SSD", "Quick scan, soon", "Usually nothing. SSDs wipe deleted files within minutes, and no software can undo that"),
        ("Deleted in a phone's own memory", "Not possible with this app", "Phones do not let any app read their storage directly. A phone's memory card works in a card reader")],
  howh="How it works", how=["Choose the drive that lost the files.", "Start with the quick scan. It takes seconds to a few minutes.", "Tick the files. Click one to see a preview. “Chance” tells how likely it is to be intact.", "Choose a folder on a different drive and save."],
  setupalt="Choosing between the quick scan and the thorough scan",
  readsh="What it reads", reads=[("Drive formats", "exFAT, NTFS, FAT32, FAT16. On other formats, such as Mac (APFS) and Linux (ext4) drives, files can only be found by content, without names."), ("Photos", "JPG, HEIC, PNG, TIFF, WEBP, PSD and camera RAW: NEF, CR2, CR3, ARW, DNG, RAF, RW2, ORF, PEF."), ("Video and sound", "MP4, MOV, MTS, AVI, MKV, WMV, MP3, WAV, FLAC, M4A, OGG, APE, DSF."), ("Documents", "PDF, Word, Excel, PowerPoint, OpenDocument, EPUB, ZIP, RAR, 7Z.")],
  readsnote="With the drive's own file list, every kind of file comes back. The list above is for files that are found by content only.",
  dlh="Downloads", dlcols=("Your computer", "File", "Size"), names={"windows": "Windows 10 or 11", "windows-arm": "Windows on ARM", "mac": "Mac with Apple chip (M1 and later)", "mac-intel": "Mac with Intel chip", "linux": "Linux, most computers", "linux-arm": "Linux on ARM", "practice": "Practice drive, to try the app safely"},
  firsth="The first start", first=[("Windows", "Unpack the ZIP and open File Rescue. If a blue window appears, choose “More info”, then “Run anyway”. Say Yes to the administrator question: only an administrator may read a drive directly."), ("Mac", "Drag the app to Applications and open it. If it is blocked, open System Settings, Privacy & Security, and choose “Open Anyway”. Then press “Start again as administrator” in the app."), ("Linux", "Allow the AppImage to run (right click, Properties, Executable), open it, and press “Start again as administrator”.")],
  signed="The app is not signed with a paid certificate, so the computer warns you the first time. The checksums of all files are on the release page.",
  testh="How it was tested", limh="What it cannot do", lim=["Bring back data that was already overwritten.", "Rebuild a file found only by content when it was stored in several pieces. Large videos from a full drive can come back only in part.", "Open BitLocker or other encrypted drives that are locked. Unlock them first.", "Give back the names of files that Linux deleted from an NTFS drive with its built-in driver. Their content can still be found.", "Rebuild RAID sets or repair broken hardware."],
  links="Links", src="Source code (MIT)", issues="Problems and ideas", rel="All versions", more="Other free tools by the same maker", cli="Command line: file-rescue-cli is included."),
"vi": dict(
  lang="vi", other="English", otherfile="index.html", file="vi.html", title="File Rescue: lấy lại tệp đã xoá hoặc bị mất",
  h1="Lấy lại những tệp đã xoá.", lead="File Rescue tìm lại ảnh, video và tài liệu đã xoá trên ổ cứng, USB và thẻ nhớ, kể cả ổ bị format nhầm. Miễn phí, chạy offline, không giới hạn, không cần tài khoản.",
  dl="Tải về", alldl="Tất cả bản tải", shotalt="File Rescue liệt kê ảnh đã xoá kèm phần xem trước",
  rulesh="Việc cần làm đầu tiên", rules=[("Ngừng dùng ổ đó.", "Mỗi tệp mới có thể ghi đè lên một tệp đã mất. Đừng lưu, cài đặt hay chép gì vào ổ."), ("Lưu sang ổ khác.", "File Rescue chỉ đọc ổ bạn quét và từ chối lưu tệp cứu được lên chính ổ đó."), ("Ổ yếu thì sao chép trước.", "Nếu ổ kêu lách cách, tự ngắt hoặc rất chậm, hãy dùng “Tạo bản sao ổ trước” rồi quét bản sao. Nếu ổ tệ hơn, hãy tắt đi và mang đến nơi cứu dữ liệu chuyên nghiệp.")],
  whath="Chuyện gì đã xảy ra với tệp của bạn?", whatcols=("Chuyện đã xảy ra", "Cách làm", "Thường lấy lại được gì"),
  what=[("Đã xoá, hoặc đã dọn sạch Thùng rác", "Quét nhanh", "Tệp cùng tên và thư mục, nếu chưa bị ghi đè"),
        ("Format nhầm thẻ hoặc ổ", "Quét kỹ", "Phần lớn tệp và phần lớn tên. Tên các thư mục ngoài cùng có thể bị mất"),
        ("Windows đòi format ổ", "Quét nhanh, rồi quét kỹ", "Thường là tất cả, kèm tên. Đừng để Windows format"),
        ("Phân vùng biến mất", "Quét kỹ toàn bộ đĩa", "Tệp của các phân vùng cũ, kèm tên"),
        ("Đã xoá trên ổ SSD", "Quét nhanh, càng sớm càng tốt", "Thường là không được gì. SSD tự xoá sạch tệp đã xoá sau vài phút, không phần mềm nào lấy lại được"),
        ("Đã xoá trong bộ nhớ của điện thoại", "Ứng dụng này không làm được", "Điện thoại không cho ứng dụng nào đọc trực tiếp bộ nhớ. Thẻ nhớ của điện thoại thì đọc được qua đầu đọc thẻ")],
  howh="Cách dùng", how=["Chọn ổ bị mất tệp.", "Bắt đầu bằng quét nhanh. Chỉ mất vài giây đến vài phút.", "Đánh dấu các tệp cần lấy. Bấm vào một tệp để xem trước. Cột “Cơ hội” cho biết khả năng tệp còn nguyên vẹn.", "Chọn một thư mục trên ổ khác rồi lưu."],
  setupalt="Chọn giữa quét nhanh và quét kỹ",
  readsh="Đọc được những gì", reads=[("Định dạng ổ", "exFAT, NTFS, FAT32, FAT16. Với định dạng khác, như ổ của Mac (APFS) và Linux (ext4), chỉ tìm được tệp theo nội dung, không có tên."), ("Ảnh", "JPG, HEIC, PNG, TIFF, WEBP, PSD và ảnh RAW: NEF, CR2, CR3, ARW, DNG, RAF, RW2, ORF, PEF."), ("Video và âm thanh", "MP4, MOV, MTS, AVI, MKV, WMV, MP3, WAV, FLAC, M4A, OGG, APE, DSF."), ("Tài liệu", "PDF, Word, Excel, PowerPoint, OpenDocument, EPUB, ZIP, RAR, 7Z.")],
  readsnote="Khi danh sách tệp của ổ vẫn còn, mọi loại tệp đều lấy lại được. Danh sách trên dành cho tệp chỉ tìm được theo nội dung.",
  dlh="Tải về", dlcols=("Máy của bạn", "Tệp", "Dung lượng"), names={"windows": "Windows 10 hoặc 11", "windows-arm": "Windows chip ARM", "mac": "Mac chip Apple (M1 trở lên)", "mac-intel": "Mac chip Intel", "linux": "Linux, đa số máy", "linux-arm": "Linux chip ARM", "practice": "Ổ tập, để dùng thử an toàn"},
  firsth="Lần mở đầu tiên", first=[("Windows", "Giải nén tệp ZIP rồi mở File Rescue. Nếu hiện cửa sổ màu xanh, chọn “More info”, rồi “Run anyway”. Bấm Yes khi Windows hỏi quyền quản trị: chỉ quản trị viên mới được đọc ổ trực tiếp."), ("Mac", "Kéo ứng dụng vào Applications rồi mở. Nếu bị chặn, vào System Settings, Privacy & Security, chọn “Open Anyway”. Sau đó bấm “Mở lại với quyền quản trị” trong ứng dụng."), ("Linux", "Cho phép tệp AppImage chạy (bấm chuột phải, Properties, Executable), mở ra, rồi bấm “Mở lại với quyền quản trị”.")],
  signed="Ứng dụng chưa có chứng thư trả phí nên máy sẽ cảnh báo ở lần mở đầu. Mã kiểm tra (checksum) của mọi tệp có trên trang phát hành.",
  testh="Đã kiểm tra thế nào", limh="Những gì không làm được", lim=["Lấy lại dữ liệu đã bị ghi đè.", "Ghép lại tệp chỉ tìm được theo nội dung nhưng nằm rải rác nhiều mảnh. Video lớn trên ổ gần đầy có thể chỉ lấy lại được một phần.", "Mở ổ BitLocker hoặc ổ mã hoá đang khoá. Hãy mở khoá trước.", "Lấy lại tên của tệp bị Linux xoá trên ổ NTFS bằng trình điều khiển có sẵn. Nội dung vẫn có thể tìm được.", "Dựng lại RAID hoặc sửa phần cứng hỏng."],
  links="Liên kết", src="Mã nguồn (MIT)", issues="Báo lỗi và góp ý", rel="Mọi phiên bản", more="Các công cụ miễn phí khác của cùng tác giả", cli="Có kèm công cụ dòng lệnh file-rescue-cli."),
}
TEST = json.load(open(R + "/make/tests.json", encoding="utf-8"))
e = html.escape
def url(f): return f"{REPO}/releases/download/v{V}/{f}"
CSS = open(R + "/make/page.css", encoding="utf-8").read()
def page(t):
    L = t["lang"]; o = []
    w = o.append
    w(f'''<!doctype html>
<html lang="{L}">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{e(t["title"])}</title>
<meta name="description" content="{e(t["lead"])}">
<link rel="icon" href="img/icon.png"><link rel="canonical" href="{SITE}{'' if L == 'en' else 'vi.html'}">
<link rel="alternate" hreflang="en" href="{SITE}"><link rel="alternate" hreflang="vi" href="{SITE}vi.html">
<meta property="og:title" content="{e(t["title"])}"><meta property="og:description" content="{e(t["lead"])}"><meta property="og:image" content="{SITE}img/share-{L}.png"><meta name="twitter:card" content="summary_large_image">
<style>{CSS}</style>
</head>
<body>
<header class="top"><a class="brand" href="{t["file"]}"><img src="img/icon.png" alt="" width="36" height="36">File Rescue</a>
<nav><a href="#download">{e(t["dl"])}</a><a href="{REPO}">GitHub</a><a href="{t["otherfile"]}" lang="{'vi' if L == 'en' else 'en'}">{t["other"]}</a></nav></header>
<main>
<section class="hero"><div class="words"><h1>{e(t["h1"])}</h1><p>{e(t["lead"])}</p>
<p class="go"><a class="btn" id="main-dl" href="{url(FILES[0][1])}">{e(t["dl"])}: <span>{e(t["names"]["windows"])}</span></a><a class="quiet" href="#download">{e(t["alldl"])}</a></p></div>
<img class="shot" src="img/results-{L}.webp" width="1240" height="780" alt="{e(t["shotalt"])}"></section>
<section class="rules"><h2>{e(t["rulesh"])}</h2><ol>''')
    for a, b in t["rules"]: w(f"<li><strong>{e(a)}</strong> {e(b)}</li>")
    w(f'</ol></section>\n<section><h2>{e(t["whath"])}</h2><div class="scroll"><table class="what"><thead><tr>' + "".join(f"<th>{e(c)}</th>" for c in t["whatcols"]) + "</tr></thead><tbody>")
    for r in t["what"]: w("<tr>" + "".join(f'<td data-h="{e(h)}">{e(c)}</td>' for h, c in zip(t["whatcols"], r)) + "</tr>")
    w(f'</tbody></table></div></section>\n<section class="how"><div><h2>{e(t["howh"])}</h2><ol>' + "".join(f"<li>{e(x)}</li>" for x in t["how"]) + f'</ol></div><img class="shot" loading="lazy" src="img/setup-{L}.webp" width="1170" height="215" alt="{e(t["setupalt"])}"></section>')
    w(f'<section><h2>{e(t["readsh"])}</h2><dl>' + "".join(f"<div><dt>{e(a)}</dt><dd>{e(b)}</dd></div>" for a, b in t["reads"]) + f'</dl><p class="note">{e(t["readsnote"])}</p></section>')
    w(f'<section id="download" class="dl"><h2>{e(t["dlh"])} <small>{V}</small></h2><div class="scroll"><table><thead><tr>' + "".join(f"<th>{e(c)}</th>" for c in t["dlcols"]) + "</tr></thead><tbody>")
    for k, f in FILES: w(f'<tr data-os="{k}"><td>{e(t["names"][k])}</td><td><a href="{url(f)}">{f}</a></td><td>{sizes.get(f, "")}</td></tr>')
    w(f'</tbody></table></div><h3>{e(t["firsth"])}</h3><dl>' + "".join(f"<div><dt>{e(a)}</dt><dd>{e(b)}</dd></div>" for a, b in t["first"]) + f'</dl><p class="note">{e(t["signed"])} {e(t["cli"])}</p></section>')
    w(f'<section class="two"><div><h2>{e(t["testh"])}</h2>' + "".join(f"<p>{e(x)}</p>" for x in TEST[L]) + f'</div><div><h2>{e(t["limh"])}</h2><ul>' + "".join(f"<li>{e(x)}</li>" for x in t["lim"]) + "</ul></div></section>")
    w(f'''</main>
<footer><a href="{REPO}">{e(t["src"])}</a><a href="{REPO}/releases">{e(t["rel"])}</a><a href="{REPO}/issues">{e(t["issues"])}</a><a href="https://pureeye108.github.io/{'' if L == 'en' else 'vi.html'}">{e(t["more"])}</a></footer>
<script>
(function(){{var u=navigator.userAgent,k=/Windows/.test(u)?"windows":/Mac OS X/.test(u)&&!/iPhone|iPad/.test(u)?"mac":/Linux/.test(u)&&!/Android/.test(u)?"linux":null,r=k&&document.querySelector('tr[data-os="'+k+'"]'),b=document.getElementById("main-dl");
if(!r){{b.href="#download";b.querySelector("span").textContent="Windows, Mac, Linux";return}}r.className="mine";b.href=r.querySelector("a").href;b.querySelector("span").textContent=r.cells[0].textContent}})();
</script>
</body></html>''')
    return "\n".join(o)
def readme(t):
    L = t["lang"]; o = [f"# File Rescue\n", f"[{t['other']}]({'README.vi.md' if L == 'en' else 'README.md'}) · [{'Web page' if L == 'en' else 'Trang web'}]({SITE}{'' if L == 'en' else 'vi.html'}) · [{t['dl']}]({REPO}/releases/latest)\n", t["lead"] + "\n", f"![{t['shotalt']}](docs/img/results-{L}.webp)\n", f"## {t['rulesh']}\n"]
    o += [f"{i}. **{a}** {b}" for i, (a, b) in enumerate(t["rules"], 1)]
    o += [f"\n## {t['whath']}\n", "| " + " | ".join(t["whatcols"]) + " |", "|---|---|---|"] + ["| " + " | ".join(r) + " |" for r in t["what"]]
    o += [f"\n## {t['howh']}\n"] + [f"{i}. {x}" for i, x in enumerate(t["how"], 1)]
    o += [f"\n## {t['readsh']}\n"] + [f"- **{a}:** {b}" for a, b in t["reads"]] + ["\n" + t["readsnote"]]
    o += [f"\n## {t['dlh']}\n", "| " + " | ".join(t["dlcols"][:2]) + " |", "|---|---|"] + [f"| {t['names'][k]} | [{f}]({url(f)}) |" for k, f in FILES]
    o += [f"\n### {t['firsth']}\n"] + [f"- **{a}:** {b}" for a, b in t["first"]] + ["\n" + t["signed"]]
    o += [f"\n## {t['testh']}\n"] + [x + "\n" for x in TEST[L]] + [f"## {t['limh']}\n"] + [f"- {x}" for x in t["lim"]]
    if L == "en": o += ["\n## Command line and building\n", "```\nfile-rescue-cli drives\nfile-rescue-cli scan <drive or image> [--deep] [--list files.tsv]\nfile-rescue-cli recover <drive or image> <folder> [--deep]\nfile-rescue-cli image <drive> <copy.img>\n```\n", "Build with `cargo build --release` (Rust 1.80 or later). `core/` is the recovery engine without any write access to the source, `cli/` the command line, `app/` the window. Tests: `cargo test`, `tests/real_os.py` (as administrator, on a virtual drive it makes itself) and `tests/fuzz.sh`.\n", "Licence: MIT. Fonts: DejaVu Sans (app), Be Vietnam Pro, SIL OFL (web page). Sample photos and the icon are drawn by `make/art.py`."]
    else: o += ["\nGiấy phép: MIT."]
    return "\n".join(o) + "\n"
for t in T.values():
    open(f"{R}/docs/{t['file']}", "w", encoding="utf-8").write(page(t)); open(f"{R}/README{'' if t['lang'] == 'en' else '.vi'}.md", "w", encoding="utf-8").write(readme(t))
print("pages written, version", V)
