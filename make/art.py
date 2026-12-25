# Draws the app icon and the sample photos. Everything here is made by code; no outside pictures.
import math, os, random, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

def icon(n=1024):
    S = n * 2; im = Image.new("RGBA", (S, S)); d = ImageDraw.Draw(im); u = S / 100
    d.rounded_rectangle([4*u, 4*u, 96*u, 96*u], 21*u, fill=(15, 76, 92, 255))
    # a sheet of paper inside a life ring
    d.ellipse([15*u, 15*u, 85*u, 85*u], fill=(247, 243, 233, 255))
    for a in (45, 135, 225, 315): d.pieslice([15*u, 15*u, 85*u, 85*u], a - 19, a + 19, fill=(226, 98, 61, 255))
    d.ellipse([30*u, 30*u, 70*u, 70*u], fill=(15, 76, 92, 255))
    x0, y0, x1, y1, f = 39*u, 34.5*u, 61*u, 65.5*u, 8*u
    d.polygon([(x0, y0), (x1 - f, y0), (x1, y0 + f), (x1, y1), (x0, y1)], fill=(255, 255, 255, 255))
    d.polygon([(x1 - f, y0), (x1 - f, y0 + f), (x1, y0 + f)], fill=(190, 208, 212, 255))
    for i, w in enumerate((13, 13, 8)): d.rounded_rectangle([43*u, (47 + i*5.2)*u, (43 + w)*u, (49 + i*5.2)*u], u, fill=(15, 76, 92, 255))
    return im.resize((n, n), Image.LANCZOS)

def ridge(rng, w, base, amp, rough):
    y = np.zeros(w); x = np.arange(w) / w
    for k in range(1, 9): y += amp / k ** rough * np.sin(2 * math.pi * (k * x * rng.uniform(.7, 1.5) + rng.random()))
    return base + y

def landscape(seed, w=1200, h=800):
    rng = random.Random(seed)
    skies = [((38, 54, 92), (244, 158, 96)), ((86, 140, 190), (232, 238, 236)), ((60, 40, 80), (246, 120, 98)), ((120, 170, 200), (250, 226, 180)), ((20, 34, 60), (120, 140, 170)), ((150, 190, 210), (250, 244, 226))]
    top, low = skies[seed % len(skies)]
    t = np.linspace(0, 1, h)[:, None, None] ** .9
    a = np.repeat((np.array(top) * (1 - t) + np.array(low) * t), w, 1).astype(np.float32)
    sx, sy, r = rng.uniform(.2, .8) * w, rng.uniform(.3, .5) * h, rng.uniform(26, 46)
    yy, xx = np.mgrid[0:h, 0:w]; dist = np.hypot(xx - sx, yy - sy)
    a += (np.exp(-(dist / (r * 5)) ** 1.2) * 70)[..., None] * np.array([1, .85, .6]); a[dist < r] = (255, 244, 214)
    layers = 5
    for i in range(layers):
        f = i / (layers - 1); y = ridge(rng, w, h * (.52 + .1 * i), h * (.10 - .012 * i), 1.1)
        dark = np.array([22, 44, 50]) * (.6 + .4 * rng.random()); c = np.array(low) * (1 - f) * .75 + dark * f + np.array(top) * .2 * (1 - f)
        m = yy > y[None, :]; a[m] = c
    if seed % 2 == 0:  # water with the light on it
        y0 = int(h * .84); ref = a[2 * y0 - h:y0][::-1] * .72 + np.array([18, 40, 52]) * .28
        sh = (np.sin(np.arange(h - y0) * .55 + seed) * 5).astype(int); a[y0:] = np.stack([np.roll(ref[k], sh[k], 0) for k in range(h - y0)])
    a += np.random.default_rng(seed).normal(0, 2.2, a.shape)
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

if __name__ == "__main__":
    A = ROOT + "/app/assets"; os.makedirs(A, exist_ok=True); os.makedirs(ROOT + "/docs/img", exist_ok=True)
    ic = icon(); ic.save(A + "/icon.png"); ic.resize((256, 256), Image.LANCZOS).save(ROOT + "/docs/img/icon.png"); ic.save(A + "/icon.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
    sheet = Image.new("RGB", (1200, 540)); 
    for i in range(6): sheet.paste(landscape(i, 600, 400).resize((400, 270)), ((i % 3) * 400, (i // 3) * 270))
    sheet.paste(ic.resize((160, 160)), (20, 20), ic.resize((160, 160))); sheet.save("/tmp/sheet.png")
