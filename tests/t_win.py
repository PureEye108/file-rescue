# Windows build under Wine: a practice drive attached as a real drive letter (E:), read through \\.\E:
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
import t_fs
from common import *
WR = os.path.dirname(os.path.abspath(__file__)) + "/winrun.sh"
EXE = "/home/claude/file-rescue/target/x86_64-pc-windows-gnu/release/file-rescue-cli.exe"
DD = WORK + "/wp4/dosdevices"
def win(*a): return run(WR, EXE, *a, check=False)
res = []
def rec(n, ok): res.append(ok); print("  =>", "PASS" if ok else "FAIL", n)
for kind in ["exfat", "ntfs", "fat32"]:
    fs = t_fs.FS(kind, WORK + f"/w_{kind}.img", size_mb=300); fs.mkfs(); fs.put_tree(SET)
    orig = tree(SET)
    fs.delete(["Videos/clip.mp4", "Archives/streamed.zip"], ["Music"])
    want = {k: v for k, v in orig.items() if k in ("Videos/clip.mp4", "Archives/streamed.zip") or k.startswith("Music/")}
    loop = run("losetup", "-r", "-f", "--show", fs.img).stdout.strip()
    before = sha(fs.img)
    root = WORK + "/w_eroot"; os.makedirs(root, exist_ok=True)
    for l, t in (("e:", root), ("e::", loop)):
        p = f"{DD}/{l}"
        if os.path.islink(p): os.remove(p)
        os.symlink(t, p)
    try:
        r = win("drives"); print("  ", [l for l in r.stdout.splitlines() if "E:" in l])
        out = WORK + "/w_out"; clean(out)
        r = win("recover", r"\\.\E:", "Z:" + out.replace("/", "\\"), "--quiet")
        print("  ", r.stdout.strip().splitlines()[-1:], r.stderr.strip()[-200:])
        got = tree(out) if os.path.isdir(out) else {}
        rec(f"{kind}: read through the drive letter", compare(want, got, label=f"{kind} \\\\.\\E:", first_letter_lost=kind == "fat32"))
        r = win("recover", r"\\.\E:", r"E:\saved", "--quiet")
        rec(f"{kind}: saving onto the scanned drive refused", r.returncode == 3 and not os.path.exists(root + "/saved"))
        r = win("recover", r"\\.\e:", r"e:\sub\..\saved", "--quiet")
        rec(f"{kind}: refused with small letters and .. too", r.returncode == 3 and not os.path.exists(root + "/saved"))
        rec(f"{kind}: the drive was not changed", sha(fs.img) == before)
    finally:
        run("losetup", "-d", loop)
        for l in ("e:", "e::"): os.remove(f"{DD}/{l}")
sys.exit(0 if all(res) else 1)
