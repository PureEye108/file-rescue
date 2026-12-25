# Test: files laid end to end with no file system at all. The search by content must give back each file bit for bit.
import os, random, sys
sys.path.insert(0, os.path.dirname(__file__))
from common import *
random.seed(7)
blob = WORK + "/blob.img"; out = WORK + "/blob_out"
clean(blob); clean(out)
orig = tree(SET)
skip = {"txt", "bin"}  # no signature exists for these
with open(blob, "wb") as f:
    f.write(os.urandom(4096))
    for rel in sorted(orig, key=lambda r: sha(os.path.join(SET, r))):
        data = open(os.path.join(SET, rel), "rb").read()
        f.write(data)
        pad = (-len(data)) % 512
        f.write(b"\0" * pad)
        # old data between files, as on a used drive
        if random.random() < 0.5: f.write(os.urandom(512 * random.randint(1, 40)))
    f.write(os.urandom(8192))
r = run(CLI, "recover", blob, out, "--deep", "--flat", "--quiet")
print(r.stdout.strip())
want = {k: v for k, v in orig.items() if k.rsplit(".", 1)[-1].lower() not in skip}
got = tree(out)
okk = compare(want, got, by_path=False, label="content search on bare data")
extra = len([k for k in got if not k.endswith(".csv")]) - len(want)
print("  extra files produced:", extra)
for k, v in sorted(got.items()):
    if v[1] not in {x[1] for x in orig.values()} and not k.endswith(".csv"): print("     extra:", k, v[0])
sys.exit(0 if okk else 1)
