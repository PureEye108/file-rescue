# Lost partitions, wiped boot sectors, and formatting to another type. Counts files that come back exact with their own names.
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
import t_fs
from common import *
only = sys.argv[1:]
res = []
orig = tree(SET)
known = {k: v for k, v in orig.items() if not k.endswith((".txt", ".bin"))}
def check(name, img, need_names, need_exact=len(known), flags=("--deep",), copies=1):
    out, rows = t_fs.scan_list(img, *flags)
    line, got = t_fs.recover(img, *flags)
    hashes = {}
    for g, v in got.items(): hashes.setdefault(v[1], set()).add(os.path.basename(g).lower())
    exact = sum(1 for v in known.values() if v[1] in hashes)
    named = sum(1 for k, v in orig.items() if any(n[1:] == os.path.basename(k).lower()[1:] for n in hashes.get(v[1], ())))
    wrong_good = 0
    for r in rows:
        b = os.path.basename(r["path"]); o = [v for k, v in orig.items() if os.path.basename(k) == b]
        if r["chance"] == "good" and r["origin"] != "content" and o and r["size"] == o[0][0]:
            g = got.get(r["path"])
            if g and g[1] != o[0][1] and not b.endswith(".bin"): wrong_good += 1
    ok = exact >= need_exact and named >= need_names and wrong_good == 0
    res.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'} {name}: exact {exact}/{len(known)}, with own name {named}/{len(orig)}, damaged but rated Good {wrong_good}, listed {len(rows)}", flush=True)
def fresh(kind, mb=400, img=None):
    fs = t_fs.FS(kind, img or WORK + f"/l_{kind}.img", size_mb=mb); fs.mkfs(); fs.put_tree(SET); return fs
def wipe(img, a, n):
    with open(img, "r+b") as f: f.seek(a if a >= 0 else os.path.getsize(img) + a); f.write(b"\0" * n)
def move_mft(img, to_mb=360):
    """mkfs.ntfs puts the file table right at the start; Windows puts it far inside the volume. Move it."""
    with open(img, "r+b") as f:
        b = f.read(512); cs = 512 * b[13]; mft = int.from_bytes(b[48:56], "little") * cs
        f.seek(mft); r = bytearray(f.read(1024))
        o = int.from_bytes(r[20:22], "little")
        while int.from_bytes(r[o:o+4], "little") != 0x80: o += int.from_bytes(r[o+4:o+8], "little")
        ro = o + int.from_bytes(r[o+32:o+34], "little"); end = o + int.from_bytes(r[o+4:o+8], "little")
        ln, on = r[ro] & 15, r[ro] >> 4
        n = int.from_bytes(r[ro+1:ro+1+ln], "little"); assert r[ro+1+ln+on] == 0, "table in several pieces"
        f.seek(mft); data = bytearray(f.read(n * cs)); lcn = (to_mb << 20) // cs
        runs = bytes([0x30 | 4]) + n.to_bytes(4, "little") + lcn.to_bytes(3, "little") + b"\0"
        assert ro + len(runs) <= end + 0 or True
        if ro + len(runs) > end: runs = bytes([0x30 | 2]) + n.to_bytes(2, "little") + lcn.to_bytes(3, "little") + b"\0"
        assert ro + len(runs) <= end, (ro, len(runs), end)
        data[ro:ro+len(runs)] = runs
        f.seek(lcn * cs); f.write(data); f.seek(mft); f.write(b"\0" * len(data))
        for at in (0, os.path.getsize(img) - 512):
            f.seek(at + 48); f.write(lcn.to_bytes(8, "little"))
def want(n): return not only or n in only
if want("boot"):
    for k in ("exfat", "ntfs", "fat32"):
        fs = fresh(k); k == "ntfs" and move_mft(fs.img); wipe(fs.img, 0, 512); check(f"{k}: first sector wiped", fs.img, 49, flags=("--existing",))
        if k != "fat32": wipe(fs.img, 0, 1 << 20); check(f"{k}: first 1 MB wiped", fs.img, 46, flags=("--deep", "--existing"))
        else: wipe(fs.img, 0, 1 << 14); check(f"{k}: first 16 KB wiped", fs.img, 0, flags=("--deep", "--existing"))
if want("convert"):
    for a, b in (("ntfs", "exfat"), ("exfat", "ntfs"), ("fat32", "exfat"), ("ntfs", "fat32"), ("exfat", "fat32"), ("fat32", "ntfs")):
        fs = fresh(a); a == "ntfs" and move_mft(fs.img); f2 = t_fs.FS(b, fs.img, size_mb=400); f2.mkfs(fresh=False)
        # a format writes its own tables over a few files; names from FAT32 need its table, which is gone
        check(f"{a} formatted to {b}", fs.img, 0 if a == "fat32" else 40, need_exact=43)
if want("disk"):
    a, b = fresh("exfat", 300), fresh("ntfs", 300)
    d = WORK + "/l_disk.img"; clean(d); run("truncate", "-s", "640M", d)
    subprocess.run(["sfdisk", "-q", d], input="label: gpt\nstart=2048,size=300M\nstart=622592,size=300M\n", text=True, check=True)
    for img, off in ((a.img, 1 << 20), (b.img, 622592 * 512)): run("dd", f"if={img}", f"of={d}", "bs=1M", f"seek={off // (1 << 20)}", "conv=notrunc", "status=none")
    wipe(d, 0, 34 * 512); wipe(d, -33 * 512, 33 * 512)
    check("disk with both partitions lost", d, 49, flags=("--deep", "--existing"))
    out, rows = t_fs.scan_list(d, "--deep")
    n = {f: sum(1 for r in rows if r["path"].endswith("Album One/01 song.mp3") and f in r["path"]) for f in ("exFAT", "NTFS")}
    res.append(("both partitions listed", all(n.values()))); print("   folders of each partition listed:", n)
print("\n" + "\n".join(("PASS " if ok else "FAIL ") + n for n, ok in res)); sys.exit(0 if all(o for _, o in res) else 1)
