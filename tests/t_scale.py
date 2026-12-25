# Size and speed: many files, large free space, and files that are cut off (worst case for the search)
import os, sys, time, random, resource, struct
sys.path.insert(0, os.path.dirname(__file__))
import t_fs
from common import *
def timed(*a):
    r = subprocess.run(["/usr/bin/time", "-f", "TIME %e MEM %M", *a], capture_output=True, text=True)
    t = r.stderr.strip().splitlines()[-1].split(); return r, float(t[1]), int(t[3]) // 1024
res = []
def rec(n, ok, info): res.append(ok); print("PASS" if ok else "FAIL", n, info, flush=True)
which = sys.argv[1:]
if not which or "many" in which:
    for kind in ("ntfs", "exfat"):
        img = WORK + f"/many_{kind}.img"
        if not os.path.exists(img + ".ok"):
            fs = t_fs.FS(kind, img, size_mb=900, extra="-c 4K" if kind == "exfat" else ""); fs.mkfs(); fs.mount()
            for d in range(100):
                os.makedirs(f"{t_fs.MNT}/set {d:03}/ảnh")
                for i in range(1000):
                    with open(f"{t_fs.MNT}/set {d:03}/ảnh/IMG_{d:03}{i:04}.jpg", "wb") as f: f.write(b"\xff\xd8\xff\xe0\0\x10JFIF" + struct.pack("<II", d, i) * 80)
            fs.umount(); fs.mount()
            for d in range(0, 100, 2): shutil.rmtree(f"{t_fs.MNT}/set {d:03}")
            fs.umount(); open(img + ".ok", "w").close()
        r, t, mem = timed(CLI, "scan", img, "--quiet", "--list", WORK + "/many.tsv")
        n = sum(1 for l in open(WORK + "/many.tsv") if l.startswith("1\t"))
        rec(f"{kind} 100,000 files, half deleted: quick scan", n == 50000 and t < 20 and mem < 1500, f"found {n}, {t:.1f} s, {mem} MB")
        r, t, mem = timed(CLI, "scan", img, "--deep", "--quiet")
        rec(f"{kind} same drive: thorough scan", t < 60 and mem < 1500, f"{t:.1f} s, {mem} MB")
if not which or "fatfolder" in which:
    src = WORK + "/manyfat"; clean(src); os.makedirs(src + "/Tour")
    for i in range(700):
        with open(f"{src}/Tour/ảnh Hội An {i:04}.jpg", "wb") as f: f.write(b"\xff\xd8\xff\xe0\0\x10JFIF" + os.urandom(random.randint(500, 60000)))
    fs = t_fs.FS("fat32", WORK + "/manyfat.img", size_mb=200); fs.mkfs(); fs.put_tree(src); fs.delete([], ["Tour"])
    r, t, mem = timed(CLI, "scan", fs.img, "--quiet", "--list", WORK + "/many.tsv")
    n = sum(1 for l in open(WORK + "/many.tsv") if l.startswith("1\t") and "Hội An" in l)
    rec("fat32 deleted folder with 700 files: quick scan", n == 700 and t < 20, f"found {n}, {t:.1f} s, {mem} MB")
if not which or "big" in which:
    img = WORK + "/big.img"; GB = 1 << 30
    if not os.path.exists(img):
        block = os.urandom(64 << 20)
        with open(img, "wb") as f:
            for i in range(4 * 16): f.write(block)
            # cut-off files: a start without an end, 400 of each
            heads = [b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj\n", open(SET + "/Archives/streamed.zip", "rb").read(4096), open(SET + "/Videos/film.mkv", "rb").read(4096).replace(b"\x18\x53\x80\x67\x01", b"\x18\x53\x80\x67\xff", 1),
                     open(SET + "/Music/Album One/03 lossless.flac", "rb").read(65536), open(SET + "/DCIM/100NIKON/DSC_0001.JPG", "rb").read(65536), open(SET + "/Videos/clip.mp4", "rb").read(65536), open(SET + "/Archives/pack.7z", "rb").read(4096)]
            random.seed(5)
            for h in heads:
                for _ in range(400): f.seek(random.randrange(4 * GB // 512 - 400) * 512); f.write(h)
    subprocess.run(["cat", img], stdout=subprocess.DEVNULL)
    r, t, mem = timed(CLI, "scan", img, "--deep", "--quiet")
    rec("4 GB drive with 2,800 cut-off files: thorough scan", t < 60 and mem < 1500, f"{t:.1f} s = {4096 / t:.0f} MB/s, {mem} MB, {r.stdout.splitlines()[1]}")
sys.exit(0 if all(res) else 1)
