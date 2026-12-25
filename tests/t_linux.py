# Linux: saving onto the rescued drive must be refused, also through links, whole disks and parent folders that do not exist yet
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
import t_fs
from common import *
res = []
def rec(n, ok): res.append(ok); print("PASS" if ok else "FAIL", n)
for kind in ("exfat", "ntfs"):
    fs = t_fs.FS(kind, WORK + f"/x_{kind}.img", size_mb=300); fs.mkfs(); fs.put_tree(SET); fs.delete(["Videos/clip.mp4"])
    loop = run("losetup", "-f", "--show", fs.img).stdout.strip(); os.makedirs(t_fs.MNT, exist_ok=True)
    run(*(["mount.exfat-fuse", loop, t_fs.MNT] if kind == "exfat" else ["ntfs-3g", loop, t_fs.MNT]))
    try:
        r = run(CLI, "recover", loop, t_fs.MNT + "/new/deeper", "--quiet", check=False); rec(f"{kind}: refused on the mounted drive", r.returncode == 3 and not os.path.exists(t_fs.MNT + "/new"))
        link = WORK + "/x_link"; 
        if os.path.islink(link): os.remove(link)
        os.symlink(t_fs.MNT, link)
        r = run(CLI, "recover", loop, link + "/sub", "--quiet", check=False); rec(f"{kind}: refused through a link", r.returncode == 3)
        r = run(CLI, "image", loop, t_fs.MNT + "/copy.img", check=False); rec(f"{kind}: drive copy onto itself refused", r.returncode == 3 and not os.path.exists(t_fs.MNT + "/copy.img"))
        out = WORK + "/x_out"; clean(out)
        env = dict(os.environ, SUDO_UID="1234", HOME="/tmp")
        r = subprocess.run([CLI, "recover", loop, out, "--quiet"], capture_output=True, text=True, env=env)
        rec(f"{kind}: allowed on another drive, file exact", tree(out).get("Videos/clip.mp4", (0, ""))[1] == sha(SET + "/Videos/clip.mp4"))
        rec(f"{kind}: saved files and folders belong to the person, not root", all(os.stat(p).st_uid == 1234 for p in (out, out + "/Videos", out + "/Videos/clip.mp4", out + "/File Rescue report.csv")))
    finally:
        for _ in range(10):
            if run("umount", t_fs.MNT, check=False).returncode == 0: break
        run("losetup", "-d", loop, check=False)
sys.exit(0 if all(res) else 1)
