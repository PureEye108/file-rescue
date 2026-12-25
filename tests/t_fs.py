# Tests on real file systems: delete, format, overwrite, fragment. Recovered files are compared bit for bit.
import os, sys, random, time
sys.path.insert(0, os.path.dirname(__file__))
from common import *
os.environ["LANG"] = "C.UTF-8"; os.environ["LC_ALL"] = "C.UTF-8"
MNT = WORK + "/mnt"

class FS:
    def __init__(s, kind, img, size_mb=600, extra=""):
        s.kind, s.img, s.size_mb, s.extra, s.loop = kind, img, size_mb, extra, None
    def mkfs(s, fresh=True):
        if fresh:
            clean(s.img); run("truncate", "-s", f"{s.size_mb}M", s.img)
        if s.kind == "exfat": run("mkfs.exfat", "-q", *s.extra.split(), s.img)
        elif s.kind == "ntfs": run("mkfs.ntfs", "-q", "-F", "-f", *s.extra.split(), s.img)
        elif s.kind == "fat32": run("mkfs.vfat", "-F", "32", *s.extra.split(), s.img)
        elif s.kind == "fat16": run("mkfs.vfat", "-F", "16", *s.extra.split(), s.img)
    def mount(s, opts=None):
        os.makedirs(MNT, exist_ok=True)
        if s.kind == "exfat":
            s.loop = run("losetup", "-f", "--show", s.img).stdout.strip()
            run("mount.exfat-fuse", s.loop, MNT)
        elif s.kind == "ntfs":
            run("ntfs-3g", *((["-o", opts]) if opts else []), s.img, MNT)
    def umount(s):
        run("sync")
        if s.kind in ("exfat", "ntfs"):
            for _ in range(20):
                if run("umount", MNT, check=False).returncode == 0: break
                time.sleep(0.3)
            if s.loop: run("losetup", "-d", s.loop); s.loop = None
    # --- operations (mtools for FAT, the mounted folder for the others)
    def put_tree(s, src):
        if s.kind.startswith("fat"):
            for name in sorted(os.listdir(src)): run("mcopy", "-i", s.img, "-s", "-Q", os.path.join(src, name), "::")
        else:
            s.mount(); run("cp", "-r", *[os.path.join(src, n) for n in sorted(os.listdir(src))], MNT); s.umount()
    def put_file(s, local, rel):
        if s.kind.startswith("fat"): run("mcopy", "-i", s.img, "-Q", local, "::" + rel)
        else: run("cp", local, os.path.join(MNT, rel))
    def delete(s, rels, dirs=()):
        if s.kind.startswith("fat"):
            for r in rels: run("mdel", "-i", s.img, "::" + r)
            for d in dirs: run("mdeltree", "-i", s.img, "::" + d)
        else:
            s.mount()
            for r in rels: os.remove(os.path.join(MNT, r))
            for d in dirs: shutil.rmtree(os.path.join(MNT, d))
            s.umount()

def scan_list(img, *flags):
    lst = WORK + "/list.tsv"
    r = run(CLI, "scan", img, "--list", lst, "--quiet", *flags)
    rows = []
    for line in open(lst, encoding="utf-8").read().splitlines()[1:]:
        d, origin, chance, notes, size, mod, path = line.split("\t")
        rows.append(dict(deleted=d == "1", origin=origin, chance=chance, notes=int(notes), size=int(size), path=path))
    return r.stdout, rows

def recover(img, *flags):
    out = WORK + "/out"; clean(out)
    r = run(CLI, "recover", img, out, "--quiet", *flags)
    return r.stdout.strip().splitlines()[-1], tree(out)

results = []
def record(name, ok): results.append((name, ok)); print("  =>", "PASS" if ok else "FAIL", name)

def test_delete(kind, extra=""):
    print(f"\n[{kind} {extra}] delete files and folders, quick scan")
    fs = FS(kind, WORK + f"/{kind}.img", extra=extra); fs.mkfs(); fs.put_tree(SET)
    orig = tree(SET)
    del_dirs = ["DCIM/100NIKON", "Music"]
    del_files = ["Videos/clip.mp4", "Videos/DSC_0100.MOV", "Documents/Công việc 2026/thư gửi bạn.docx", "Documents/Công việc 2026/paper.pdf",
                 "Documents/small resident.txt", "Archives/streamed.zip", "DCIM/101NIKON/IMG_0001.CR2"]
    fs.delete(del_files, del_dirs)
    want = {k: v for k, v in orig.items() if k in del_files or any(k.startswith(d + "/") for d in del_dirs)}
    summary, rows = scan_list(fs.img)
    print(" ", summary.strip().replace("\n", " | "))
    line, got = recover(fs.img)
    ok = compare(want, got, by_path=True, label="deleted files back, same name and folder", first_letter_lost=kind.startswith("fat"))
    # nothing that still exists may be listed as deleted
    wrong = [r["path"] for r in rows if r["deleted"] and r["path"] in orig and r["path"] not in want]
    if wrong: print("     live files listed as deleted:", wrong[:5]); ok = False
    lost = lambda p: os.path.join(os.path.dirname(p), "_" + os.path.basename(p)[1:])
    wantset = set(want) | ({lost(k) for k in want} if kind.startswith("fat") else set())
    poor = [r["path"] for r in rows if r["deleted"] and r["path"] in wantset and r["chance"] != "good"]
    if poor: print("     recoverable files not rated good:", poor[:8])
    record(f"{kind} delete", ok and not poor)
    # live files must also be readable (rescue from a drive Windows cannot open)
    line, got = recover(fs.img, "--existing")
    record(f"{kind} copy out existing files", compare(orig, got, by_path=True, label="all files incl. existing", first_letter_lost=kind.startswith("fat")))
    return fs

def test_format(kind, extra=""):
    print(f"\n[{kind} {extra}] quick format, deep scan")
    fs = FS(kind, WORK + f"/{kind}.img", extra=extra); fs.mkfs(); fs.put_tree(SET)
    orig = tree(SET)
    fs.mkfs(fresh=False)
    summary, rows = scan_list(fs.img, "--deep")
    print(" ", summary.strip().replace("\n", " | "))
    line, got = recover(fs.img, "--deep")
    print(" ", line)
    ok_all = compare({k: v for k, v in orig.items() if not k.endswith((".txt", ".bin"))}, got, by_path=False, label="files with a known type back (any name)")
    named = {k: v for k, v in orig.items()}
    hits = 0
    for rel, (size, h) in named.items():
        base = os.path.basename(rel)
        if any(os.path.basename(g) == base and v[1] == h for g, v in got.items()): hits += 1
    print(f"  original file names back: {hits}/{len(named)}")
    record(f"{kind} format (content)", ok_all)
    return hits, len(named)

def test_overwrite(kind):
    print(f"\n[{kind}] delete files, then new files written over part of the space")
    fs = FS(kind, WORK + f"/{kind}.img", size_mb=300); fs.mkfs(); fs.put_tree(SET)
    orig = tree(SET)
    want = {k: v for k, v in orig.items() if k.startswith(("DCIM/", "Videos/"))}
    fs.delete(sorted(want))   # files only: the folders stay, so their old entries can still be read
    total = sum(v[0] for v in want.values())
    for share, name in ((0.5, "half"), (0.35, "more")):
        junk = WORK + "/junk.bin"
        open(junk, "wb").write(os.urandom(int(total * share / 2)))
        if kind == "fat32":
            # make the next file start at the first free space (over the deleted files), as a used card does
            with open(fs.img, "r+b") as f: f.seek(512 + 492); f.write(b"\xff\xff\xff\xff")
        if not kind.startswith("fat"): fs.mount()
        fs.put_file(junk, f"new{name[0]}1.bin"); fs.put_file(junk, f"new{name[0]}2.bin")
        if not kind.startswith("fat"): fs.umount()
        summary, rows = scan_list(fs.img)
        line, got = recover(fs.img)
        good_wrong, good_right, poor_right, poor_wrong = [], 0, [], 0
        lost = {(os.path.join(os.path.dirname(k), "_" + os.path.basename(k)[1:])): k for k in want}
        for r in rows:
            k = r["path"] if r["path"] in want else lost.get(r["path"]) if kind.startswith("fat") else None
            if not r["deleted"] or k is None: continue
            same = got.get(r["path"], (0, ""))[1] == want[k][1]
            if r["chance"] == "good":
                if same: good_right += 1
                else: good_wrong.append(r["path"])
            elif same: poor_right.append(r["path"])
            else: poor_wrong += 1
        listed = good_right + len(good_wrong) + len(poor_right) + poor_wrong
        print(f"  {name} reused: listed {listed}/{len(want)}; Good and intact {good_right}; Good but damaged {len(good_wrong)} {good_wrong[:6]}; not Good and damaged {poor_wrong}; not Good but intact {len(poor_right)} {poor_right[:4]}")
        # the test only counts if files are listed and some really are damaged
        record(f"{kind} overwrite rating honest ({name})", not good_wrong and listed >= len(want) - (4 if kind == "ntfs" else 0) and poor_wrong > 0 and len(poor_right) <= 2)

def bin_info(orig_path, size, v=2):
    import struct
    ft = 133_800_000_000_000_000
    u = (orig_path + "\0").encode("utf-16le")
    if v == 1: return struct.pack("<QQQ", 1, size, ft) + u.ljust(520, b"\0")
    return struct.pack("<QQQI", 2, size, ft, len(u) // 2) + u

def test_recycle_bin(kind):
    print(f"\n[{kind}] Windows Recycle Bin: emptied, and not emptied")
    src = WORK + "/binset"; clean(src)
    b = src + "/$RECYCLE.BIN/S-1-5-21-1111-2222-3333-1001"; os.makedirs(b + "/$RF0LD3R/bên trong")
    items = [("$RAB12C3.JPG", "DCIM/100NIKON/DSC_0001.JPG", "E:\\Photos\\Hội An\\DSC_0001.JPG", 2),
             ("$RZZ9Y8X.docx", "Documents/Công việc 2026/thư gửi bạn.docx", "E:\\Giấy tờ\\thư gửi bạn.docx", 2),
             ("$RQ1W2E3.mp4", "Videos/clip.mp4", "E:\\clip.mp4", 1)]
    want = {}
    for r, rel, orig, v in items:
        shutil.copy(SET + "/" + rel, b + "/" + r)
        open(b + "/$I" + r[2:], "wb").write(bin_info(orig, os.path.getsize(b + "/" + r), v))
        want["Recycle Bin/" + orig[3:].replace("\\", "/")] = (os.path.getsize(b + "/" + r), sha(b + "/" + r))
    shutil.copy(SET + "/Videos/old.avi", b + "/$RF0LD3R/old.avi"); shutil.copy(SET + "/Documents/Công việc 2026/paper.pdf", b + "/$RF0LD3R/bên trong/paper.pdf")
    open(b + "/$IF0LD3R", "wb").write(bin_info("E:\\Tour 2026", 0))
    want["Recycle Bin/Tour 2026/old.avi"] = (os.path.getsize(b + "/$RF0LD3R/old.avi"), sha(b + "/$RF0LD3R/old.avi"))
    want["Recycle Bin/Tour 2026/bên trong/paper.pdf"] = (34824, sha(b + "/$RF0LD3R/bên trong/paper.pdf"))
    open(b + "/desktop.ini", "w").write("[.ShellClassInfo]\r\n")
    os.makedirs(src + "/keep", exist_ok=True); shutil.copy(SET + "/Videos/web.webm", src + "/keep/web.webm")
    fs = FS(kind, WORK + f"/{kind}.img", size_mb=200); fs.mkfs(); fs.put_tree(src)
    _, got = recover(fs.img)
    record(f"{kind} files still in the bin: original names", compare(want, got, label="not emptied") and not any("$I" in k for k in got))
    rel = "$RECYCLE.BIN/S-1-5-21-1111-2222-3333-1001/"
    fs.delete([rel + r for r, *_ in items] + [rel + "$I" + r[2:] for r, *_ in items] + [rel + "$IF0LD3R"], [rel + "$RF0LD3R"])
    _, got = recover(fs.img)
    record(f"{kind} emptied bin: original names", compare(want, got, label="emptied", first_letter_lost=kind == "fat32") and not any("$I" in k for k in got))

def test_fragment(kind):
    print(f"\n[{kind}] a file in many pieces, deleted")
    fs = FS(kind, WORK + f"/{kind}.img", size_mb=200); fs.mkfs()
    random.seed(3)
    small = WORK + "/small.bin"; open(small, "wb").write(os.urandom(300_000))
    big = WORK + "/big.jpg"
    run("convert", "-size", "5000x4000", "plasma:fractal", "-attenuate", "0.8", "+noise", "Gaussian", "-quality", "95", big)
    if not kind.startswith("fat"): fs.mount()
    for i in range(40): fs.put_file(small, f"s{i:02}.bin")
    if not kind.startswith("fat"): fs.umount()
    fs.delete([f"s{i:02}.bin" for i in range(0, 40, 2)])
    if not kind.startswith("fat"): fs.mount()
    fs.put_file(big, "big.jpg")
    if not kind.startswith("fat"): fs.umount()
    live = recover(fs.img, "--existing")[1]
    frag_ok = live.get("big.jpg", (0, ""))[1] == sha(big)
    print("  in pieces and still there: read correctly:", frag_ok)
    fs.delete(["big.jpg"])
    summary, rows = scan_list(fs.img)
    got = recover(fs.img)[1]
    back = sha(big) in {v[1] for v in got.values()}
    rating = [r["chance"] for r in rows if r["path"][1:] == "ig.jpg"]
    print(f"  in pieces and deleted: identical: {back}; rating shown: {rating}; size {os.path.getsize(big)}")
    record(f"{kind} fragmented live file", frag_ok)
    # a deleted file in pieces cannot always be rebuilt; what matters is that the rating does not promise too much
    record(f"{kind} fragmented deleted file (identical or not rated good)", back or (rating and rating[0] != "good"))

if __name__ == "__main__":
    which = sys.argv[1:] or ["exfat", "ntfs", "fat32"]
    for k in which:
        test_delete(k); test_format(k); test_overwrite(k); test_fragment(k); test_recycle_bin(k)
    print("\nSUMMARY")
    for n, ok in results: print("  ", "PASS" if ok else "FAIL", n)
    sys.exit(0 if all(ok for _, ok in results) else 1)
