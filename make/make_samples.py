# Sample files (all made by code) for the tests on real systems, and the practice drive.
import os, sys, subprocess, shutil
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from art import landscape, ROOT
from PIL import Image
import docx
S = ROOT + "/tests/samples"
shutil.rmtree(S, ignore_errors=True)
for d in ("Ảnh/Hội An 2026", "Ảnh/Sa Pa", "Video", "Giấy tờ", "Music"): os.makedirs(f"{S}/{d}")
def exif(im, i):
    e = Image.Exif(); e[0x0110] = "Practice Camera"; e[0x0132] = f"2026:11:{10+i:02} 17:2{i}:05"; e.get_ifd(0x8769)[0x9003] = e[0x0132]; return e
for i in range(8):
    im = landscape(i); im.save(f"{S}/Ảnh/{'Hội An 2026' if i % 2 == 0 else 'Sa Pa'}/DSC_{101+i:04}.JPG", quality=86, exif=exif(im, i))
landscape(9, 500, 330).save(f"{S}/Ảnh/bìa sách.png"); landscape(11, 700, 460).save(f"{S}/Ảnh/bưu thiếp.webp", quality=80)
pages = [landscape(12 + k, 620, 877) for k in range(3)]; pages[0].save(f"{S}/Giấy tờ/Kế hoạch chuyến đi.pdf", save_all=True, append_images=pages[1:])
d = docx.Document(); d.add_heading("Ghi chú chuyến đi", 0)
for k in range(30): d.add_paragraph(f"Ngày {k + 1}: đi dạo, chụp ảnh lúc mặt trời lặn, viết nhật ký.")
d.add_picture(f"{S}/Ảnh/bìa sách.png", width=docx.shared.Inches(4)); d.save(f"{S}/Giấy tờ/Ghi chú.docx")
open(f"{S}/Giấy tờ/danh sách.txt", "w", encoding="utf-8").write("Danh sách đồ cần mang: máy ảnh, thẻ nhớ, chân máy\n" * 300)
t = "/tmp/fr_pan"; shutil.rmtree(t, ignore_errors=True); os.makedirs(t); w = landscape(4, 1600, 540)
for k in range(72): w.crop((k * 8, 0, k * 8 + 960, 540)).save(f"{t}/{k:03}.png")
ff = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
subprocess.run(ff + ["-framerate", "24", "-i", f"{t}/%03d.png", "-f", "lavfi", "-i", "sine=frequency=330:duration=3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "24", "-c:a", "aac", "-shortest", f"{S}/Video/biển đêm.mp4"], check=True)
subprocess.run(ff + ["-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*262*t)+0.2*sin(2*PI*330*t)+0.2*sin(2*PI*392*t):d=12", "-c:a", "libmp3lame", "-b:a", "128k", f"{S}/Music/hợp âm.mp3"], check=True)
