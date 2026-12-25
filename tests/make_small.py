# Small practice drives for the damage test
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
import t_fs
from common import *
src = WORK + "/smallset"; clean(src); os.makedirs(src + "/Photos/2026/Hội An"); os.makedirs(src + "/Docs"); b = src + "/$RECYCLE.BIN/S-1-5-21-1-2-3-1001"; os.makedirs(b)
def cp(a, d): shutil.copy(SET + "/" + a, src + "/" + d)
run("convert", "-size", "900x600", "plasma:fractal", "-quality", "88", src + "/Photos/DSC_0001.JPG"); run("convert", "-size", "700x500", "plasma:fractal", "-quality", "85", src + "/Photos/2026/Hội An/ảnh.jpg")
for f in ("Videos/web.webm", "Videos/old.avi", "Archives/normal.zip", "Archives/book.epub", "Archives/data.sqlite", "Music/Album One/05 opus.opus", "Music/Album One/04 vorbis.ogg", "Music/Album One/06 aac.m4a", "Music/Album One/08 wma.wma", "Archives/pack.7z", "Archives/pack.rar", "DCIM/101NIKON/anim.gif", "DCIM/101NIKON/IMG_2001.HEIC", "DCIM/101NIKON/pic.webp"): cp(f, "Docs/" + os.path.basename(f))
for f in ("báo cáo.doc", "sheet.xls", "slides.ppt", "budget.xlsx", "paper.pdf", "notes.txt"): cp("Documents/Công việc 2026/" + f, "Docs/" + f)
run("convert", "-size", "300x200", "plasma:fractal", "-compress", "lzw", src + "/Docs/s.tif"); run("convert", "-size", "300x200", "plasma:fractal", src + "/Docs/s.png"); run("convert", "-size", "300x200", "plasma:fractal", src + "/Docs/s.psd")
run("ffmpeg", "-loglevel", "error", "-y", "-i", SET + "/Music/Album One/03 lossless.flac", "-t", "2", src + "/Docs/s.flac"); run("ffmpeg", "-loglevel", "error", "-y", "-i", SET + "/Music/Album One/01 song.mp3", "-t", "3", "-c", "copy", src + "/Docs/s.mp3")
shutil.copy(src + "/Photos/DSC_0001.JPG", b + "/$RAB12C3.JPG"); open(b + "/$IAB12C3.JPG", "wb").write(t_fs.bin_info("E:\\Cũ\\DSC_0009.JPG", 1))
for kind, mb in (("exfat", 36), ("ntfs", 40), ("fat32", 48), ("fat16", 36)):
    fs = t_fs.FS(kind, WORK + f"/small_{kind}.img", size_mb=mb); fs.mkfs(); fs.put_tree(src)
    fs.delete(["Photos/DSC_0001.JPG", "Docs/paper.pdf", "Docs/s.flac"], ["Photos/2026"])
    # an old format under the new one gives lost folders to rebuild
    if kind != "ntfs": shutil.copy(fs.img, WORK + f"/small_{kind}_fmt.img"); f2 = t_fs.FS(kind, WORK + f"/small_{kind}_fmt.img", size_mb=mb); f2.mkfs(fresh=False)
print("ok")
