# The practice drive: a small exFAT drive with deleted files, a Recycle Bin that was emptied, and one overwritten file.
import os, sys, subprocess, shutil
R = os.path.dirname(os.path.dirname(os.path.abspath(__file__))); sys.path.insert(0, R + "/tests")
import t_fs
from common import *
t_fs.MNT = WORK + "/mnt_practice"; S = R + "/tests/samples"; P = WORK + "/pr_set"; clean(P); shutil.copytree(S, P)
b = P + "/$RECYCLE.BIN/S-1-5-21-1000"; os.makedirs(b)
shutil.copy(S + "/Ảnh/Sa Pa/DSC_0106.JPG", b + "/$RK3M9QA.JPG"); open(b + "/$IK3M9QA.JPG", "wb").write(t_fs.bin_info("E:\\Ảnh\\Đà Lạt\\DSC_0090.JPG", 1))
shutil.copy(S + "/Ảnh/Hội An 2026/DSC_0107.JPG", P + "/ảnh cũ.jpg")
fs = t_fs.FS("exfat", WORK + "/practice drive.img", size_mb=8); fs.mkfs(); fs.put_tree(P)
fs.delete(["ảnh cũ.jpg"]); 
open(WORK + "/filler.bin", "wb").write(os.urandom(60_000)); fs.mount(); fs.put_file(WORK + "/filler.bin", "new file.bin"); fs.umount()
fs.delete(["Video/biển đêm.mp4", "Giấy tờ/Ghi chú.docx", "Giấy tờ/Kế hoạch chuyến đi.pdf"], ["Ảnh", "Music", "$RECYCLE.BIN"])
z = R + "/tests/practice-drive.zip"
if os.path.exists(z): os.remove(z)
subprocess.run(["zip", "-q", "-9", "-j", z, fs.img], check=True); print(os.path.getsize(z))
