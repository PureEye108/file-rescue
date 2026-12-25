# Runs on GitHub's real Windows, macOS and Linux machines, as administrator.
# Makes a real drive, lets the system itself format it, write and delete, then recovers and compares every byte.
import hashlib, os, platform, random, shutil, struct, subprocess, sys, tempfile, time, unicodedata
CLI, REPORT = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
HERE = os.path.dirname(os.path.abspath(__file__)); SYS = platform.system(); T = os.path.realpath(tempfile.mkdtemp())
res = []; log = open(REPORT, "w", encoding="utf-8")
def say(*a):
    s = " ".join(str(x) for x in a); print(s.encode("ascii", "backslashreplace").decode(), flush=True); log.write(s + "\n"); log.flush()
def run(a, check=True, inp=None, timeout=600):
    r = subprocess.run(a, capture_output=True, input=inp, timeout=timeout, shell=isinstance(a, str)); r.out = r.stdout.decode("utf-8", "replace"); r.err = r.stderr.decode("utf-8", "replace")
    if check and r.returncode: say("COMMAND FAILED", a, r.out[-1500:], r.err[-1500:]); raise RuntimeError("command")
    return r
def ps(s, check=True): return run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "$ErrorActionPreference='Stop';$ProgressPreference='SilentlyContinue';" + s], check)
def sha(p): return hashlib.sha256(open(p, "rb").read()).hexdigest()
def nfc(s): return unicodedata.normalize("NFC", s).replace("\\", "/")
def tree(root):
    o = {}
    for d, _, fs in os.walk(root):
        for f in fs:
            p = os.path.join(d, f)
            if f == "File Rescue report.csv" or f.startswith("._"): continue
            o[nfc(os.path.relpath(p, root))] = sha(p)
    return o

class Win:
    kinds = ["exfat", "ntfs", "fat32"]; letter = "R"
    def __init__(s, kind):
        s.kind = kind; s.vhd = os.path.join(T, kind + ".vhd"); s.root = "R:\\"
        s.dp(f'create vdisk file="{s.vhd}" maximum=400 type=fixed', f'select vdisk file="{s.vhd}"', "attach vdisk", "create partition primary", f"format fs={kind} label=RESCUE quick", "assign letter=R")
        s.src = r"\\.\R:"; s.disk = ps("(Get-Partition -DriveLetter R).DiskNumber").out.strip(); s.whole = rf"\\.\PhysicalDrive{s.disk}"
    def dp(s, *lines): f = os.path.join(T, "dp.txt"); open(f, "w").write("\n".join(lines)); return run(["diskpart", "/s", f])
    def flush(s): ps("Write-VolumeCache R"); time.sleep(1)
    settle = flush
    def format(s, kind): s.dp(f'select vdisk file="{s.vhd}"', "select partition 1", f"format fs={kind} label=NEW quick override"); time.sleep(1)
    def close(s): s.dp(f'select vdisk file="{s.vhd}"', "detach vdisk")
class Mac:
    kinds = ["exfat", "fat32"]; names = {"exfat": "ExFAT", "fat32": "MS-DOS FAT32"}
    def __init__(s, kind):
        s.kind = kind; s.dmg = os.path.join(T, kind + ".dmg")
        run(["hdiutil", "create", "-size", "400m", "-fs", s.names[kind], "-volname", "RESCUE", "-type", "UDIF", "-layout", "MBRSPUD", s.dmg]); s.attach()
    def attach(s):
        o = run(["hdiutil", "attach", "-nobrowse", s.dmg]).out; l = [x.split("\t") for x in o.splitlines() if "/Volumes/" in x][0]
        s.dev, s.root = l[0].strip(), l[-1].strip(); s.src = s.dev.replace("/dev/", "/dev/r"); s.whole = s.src.rsplit("s", 1)[0]
    def flush(s): run(["sync"]); time.sleep(1); run(["diskutil", "unmount", s.dev])
    def settle(s): s.flush(); s.mount()
    def format(s, kind): run(["diskutil", "eraseVolume", s.names[kind], "NEW", s.dev]); run(["diskutil", "unmount", s.dev], False)
    def mount(s): run(["diskutil", "mount", s.dev]); s.root = [l for l in run(["mount"]).out.splitlines() if l.startswith(s.dev + " ")][0].split(" on ", 1)[1].rsplit(" (", 1)[0]
    def close(s): run(["hdiutil", "detach", "-force", s.whole.replace("/dev/r", "/dev/")], False)
class Lin:
    kinds = ["exfat", "ntfs", "ntfs-kernel", "fat32"]; mk = {"exfat": ["mkfs.exfat"], "ntfs": ["mkfs.ntfs", "-Q", "-F"], "ntfs-kernel": ["mkfs.ntfs", "-Q", "-F"], "fat32": ["mkfs.vfat", "-F", "32"]}
    def __init__(s, kind):
        s.kind = kind; s.img = os.path.join(T, kind + ".img"); run(["truncate", "-s", "400M", s.img]); s.src = s.whole = run(["losetup", "-f", "--show", s.img]).out.strip()
        s.root = os.path.join(T, "mnt"); os.makedirs(s.root, exist_ok=True); run(s.mk[kind] + [s.src]); s.mount()
    def mount(s):
        for t in {"exfat": ["exfat", "exfat-fuse"], "ntfs": ["ntfs-3g"], "ntfs-kernel": ["ntfs3"], "fat32": ["vfat"]}[s.kind]:
            if run(["mount", "-t", t] + (["-o", "iocharset=utf8"] if t in ("vfat", "ntfs3", "exfat") else []) + [s.src, s.root], False).returncode == 0: s.driver = t; say("   mounted with", t); return
        raise RuntimeError("no driver for " + s.kind)
    def flush(s): run(["sync"]); run(["umount", s.root])
    def settle(s): s.flush(); s.mount()
    def format(s, kind): run(s.mk[kind] + [s.src])
    def close(s): run(["umount", s.root], False); run(["losetup", "-d", s.src], False)
Drive = {"Windows": Win, "Darwin": Mac, "Linux": Lin}[SYS]

def rmtree(p):
    # on a Mac, deleting a file can also remove its "._" twin in the middle of the walk
    if SYS == "Darwin": run(["rm", "-rf", p])
    else: shutil.rmtree(p)
def recover(src, *flags):
    out = os.path.join(T, "out"); shutil.rmtree(out, ignore_errors=True)
    t = time.time(); r = run([CLI, "recover", src, out, "--quiet", *flags], False); say("  ", (r.out.strip().splitlines() or [""])[-1], r.err.strip()[-300:], f"{time.time() - t:.1f} s")
    return tree(out) if os.path.isdir(out) else {}
def check(name, want, got, fat=False, min_share=1.0, content_only=False, own_name=False):
    def lost(p): d, b = os.path.split(p); return (d + "/" if d else "") + "_" + b[1:]
    by = {}; [by.setdefault(h, []).append(p) for p, h in got.items()]
    ok = [p for p, h in want.items() if (h in by if content_only else any(os.path.basename(g) == os.path.basename(p) for g in by.get(h, [])) if own_name else any(g == p or g.endswith("/" + p) or (fat and (g.lower() == lost(p).lower() or os.path.basename(g)[1:].lower() == os.path.basename(p)[1:].lower())) for g in by.get(h, [])))]
    good = len(ok) >= len(want) * min_share; res.append((name, good)); say("PASS" if good else "FAIL", name, f"{len(ok)}/{len(want)} exact" + ("" if content_only else ", with own name" if own_name else ", with name and folder"))
    if not good: [say("      missing:", p, "| same content as:", by.get(want[p], [])[:2]) for p in list(set(want) - set(ok))[:8]]

SET = os.path.join(T, "set"); shutil.copytree(os.path.join(HERE, "samples"), SET); rnd = random.Random(1); os.makedirs(SET + "/Tour/ngày 1")
for i in range(900):
    with open(f"{SET}/Tour/ngày 1/ảnh nhỏ {i:03}.jpg", "wb") as f: f.write(b"\xff\xd8\xff\xe0\0\x10JFIF" + rnd.randbytes(rnd.randint(500, 60000)))
os.makedirs(SET + "/keep"); open(SET + "/keep/stay.txt", "w").write("this file stays\n" * 500)
orig = tree(SET)
if SYS == "Windows": run("fsutil behavior set DisableDeleteNotify 1", False)  # a virtual drive would wipe deleted data at once, like an SSD
say("system:", platform.platform(), platform.machine()); say(run([CLI, "drives"], False).out)

for kind in Drive.kinds:
    say(f"\n== {kind}")
    try: d = Drive(kind)
    except RuntimeError as e: say("SKIP", kind, e); continue
    try:
        fat = kind == "fat32"
        for n in sorted(os.listdir(SET)): shutil.copytree(os.path.join(SET, n), os.path.join(d.root, n))
        say("  ", [l for l in run([CLI, "drives"], False).out.splitlines() if (d.src in l or d.src.replace("/dev/r", "/dev/") in l)])
        # 1. saving onto the drive itself must be refused while it is mounted
        r = run([CLI, "recover", d.src, os.path.join(d.root, "x", "y"), "--quiet"], False)
        ok = r.returncode == 3 and not os.path.exists(os.path.join(d.root, "x")); res.append((f"{kind} refuses to save on the same drive", ok)); say("PASS" if ok else "FAIL", kind, "refuses to save on the same drive", r.returncode)
        r = run([CLI, "recover", d.whole, os.path.join(d.root, "x", "y"), "--quiet"], False)
        ok = r.returncode == 3; res.append((f"{kind} refuses for the whole disk too", ok)); say("PASS" if ok else "FAIL", kind, "refuses for the whole disk too", r.returncode)
        # files that are deleted seconds after they were made never reach the drive: let the system write them first
        d.settle()
        # 2. delete files and folders the normal way
        gone = {}
        for n in ("Ảnh", "Tour"): rmtree(os.path.join(d.root, n)); gone.update({p: h for p, h in orig.items() if p.startswith(n + "/")})
        for p in ("Video/biển đêm.mp4", "Giấy tờ/Ghi chú.docx"): os.remove(os.path.join(d.root, *p.split("/"))); gone[p] = orig[p]
        d.flush()
        if kind == "ntfs-kernel":
            # Linux's own NTFS driver wipes the file's record when it deletes: only the content can come back
            check(f"{kind} deleted by {SYS}: thorough scan, content", {p: h for p, h in gone.items() if not p.startswith("Tour/")}, recover(d.src, "--deep"), content_only=True)
        else: check(f"{kind} deleted by {SYS}: quick scan", gone, recover(d.src), fat)
        if SYS == "Windows":
            b = {p: h for p, h in orig.items() if p.startswith("Music/") or p == "Giấy tờ/Kế hoạch chuyến đi.pdf"}
            scr = os.path.join(T, "bin.ps1")
            open(scr, "w", encoding="utf-8-sig").write("Add-Type -AssemblyName Microsoft.VisualBasic\n$f=[Microsoft.VisualBasic.FileIO.FileSystem]\n$f::DeleteFile('R:\\Giấy tờ\\Kế hoạch chuyến đi.pdf','OnlyErrorDialogs','SendToRecycleBin')\n$f::DeleteDirectory('R:\\Music','OnlyErrorDialogs','SendToRecycleBin')\n")
            run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", scr], False); d.flush()
            inbin = run('dir /s /b /a "R:\\$RECYCLE.BIN"', False).out; say("   in the Recycle Bin:", [x.strip()[-20:] for x in inbin.splitlines()][:8])
            if "$I" in inbin:
                want = {"Recycle Bin/" + p: h for p, h in b.items()}
                check(f"{kind} files still in the Recycle Bin", want, recover(d.src), fat)
                ps("Clear-RecycleBin -DriveLetter R -Force", False); d.flush(); got = recover(d.src)
                check(f"{kind} Recycle Bin emptied by {SYS}", want, got, fat)
                # making the Recycle Bin has reused a little of the freed space
                check(f"{kind} earlier deleted files after more use of the drive", gone, got, fat, 0.97, own_name=True)
            else: say("NOTE: this machine has no Recycle Bin for the test drive")
        # 3. quick format by the system, then a thorough scan
        d.format(kind); samples = {p: h for p, h in orig.items() if not p.startswith(("Tour/", "keep/")) and not p.endswith(".txt")}
        got = recover(d.src, "--deep")
        check(f"{kind} formatted by {SYS}: content", samples, got, fat, 0.7 if SYS == "Darwin" else 0.8, content_only=True); # a format writes over the list of the top folders, so their own names can be gone; everything below must be there
        check(f"{kind} formatted by {SYS}: names too (below the top folder)", {p.split("/", 1)[1]: h for p, h in samples.items()}, got, fat, 0 if kind == "ntfs-kernel" else 0.6 if fat or SYS == "Darwin" else 0.75)
    except Exception as e: res.append((f"{kind} test ran to its end", False)); say("FAIL", kind, type(e).__name__, e)
    finally:
        try: d.close()
        except Exception as e: say("   closing:", e)
bad = [n for n, ok in res if not ok]; say(f"\nREAL SYSTEM test result: {len(res) - len(bad)} of {len(res)} passed", "FAILED: " + "; ".join(bad) if bad else ""); sys.exit(1 if bad or not res else 0)
