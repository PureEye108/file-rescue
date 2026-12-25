# The tests t_*.py need Linux with FUSE and a folder of real files (SET); tests/real_os.py needs nothing but the samples here.
import hashlib, os, subprocess, sys, shutil, random
CLI = "/home/claude/file-rescue/target/release/file-rescue-cli"
SET = "/home/claude/samples/set"
WORK = "/home/claude/work"

def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""): h.update(b)
    return h.hexdigest()

def tree(root):
    out = {}
    for d, _, fs in os.walk(root):
        for f in fs:
            p = os.path.join(d, f)
            out[os.path.relpath(p, root)] = (os.path.getsize(p), sha(p))
    return out

def run(*a, check=True, quiet=True):
    r = subprocess.run(list(a), capture_output=True, text=True)
    if check and r.returncode != 0:
        print("FAILED:", a, r.stdout[-2000:], r.stderr[-2000:]); sys.exit(1)
    return r

def clean(p):
    assert p.startswith(WORK + "/") and len(p) > len(WORK) + 2
    if os.path.isdir(p): shutil.rmtree(p)
    elif os.path.exists(p): os.remove(p)

def compare(orig, got, by_path=True, label="", first_letter_lost=False):
    lost_letter = []
    """orig: {rel: (size, sha)} of files that should come back. got: tree of recovered folder."""
    got_hashes = {}
    for k, v in got.items(): got_hashes.setdefault(v[1], []).append(k)
    ok, bad = [], []
    for rel, (size, h) in sorted(orig.items()):
        if by_path:
            g = got.get(rel)
            if not g and first_letter_lost:
                d, b = os.path.split(rel); g = got.get(os.path.join(d, "_" + b[1:]))
                if g and g[1] == h: lost_letter.append(rel)
            if g and g[1] == h: ok.append(rel)
            else: bad.append((rel, size, g[0] if g else None))
        else:
            if h in got_hashes: ok.append(rel)
            else:
                # same extension candidates and their sizes, to see how far off we are
                ext = rel.rsplit(".", 1)[-1].lower()
                cands = sorted(v[0] for k, v in got.items() if k.lower().endswith("." + ext))
                bad.append((rel, size, cands[:6]))
    print(f"  {label}: {len(ok)}/{len(orig)} identical" + (f" ({len(lost_letter)} with the first letter of the name lost, normal for FAT)" if lost_letter else ""))
    for b in bad: print("     MISSING/DIFFERENT:", b)
    return len(bad) == 0
