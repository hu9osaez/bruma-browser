"""Compare engines on the same Web Platform Tests revision, using per-file results from wpt.fyi.

usage: compare.py <dir with {chrome,safari,servo,ladybird,firefox}.json.gz>
A file "passes" when its harness is OK and every subtest passes.
"""
import collections, gzip, json, sys
D = sys.argv[1]
E = ["chrome", "safari", "firefox", "ladybird", "servo"]
def load(path):
    b = open(path, "rb").read()          # curl may already have undone the gzip
    return json.loads(gzip.decompress(b) if b[:2] == b"\x1f\x8b" else b)
R = {e: load(f"{D}/{e}.json.gz") for e in E}
def full(r):
    if r is None: return None
    p, t = r["c"]
    return r["s"] in ("O", "P") and p == t
F = {e: {k: full(v) for k, v in R[e].items() if not k.startswith("/infrastructure/")} for e in E}
common = set.intersection(*(set(F[e]) for e in E))
print("files run by all engines:", len(common))
print("\nengine     all files passed    subtests passed")
for e in E:
    ok = sum(F[e][k] for k in common)
    p = sum(R[e][k]["c"][0] for k in common); t = sum(R[e][k]["c"][1] for k in common)
    print(f"{e:9} {ok:6} {100*ok/len(common):5.1f}%   {p}/{t} {100*p/t:.1f}%")
core = [k for k in common if F["chrome"][k] and F["safari"][k]]
print(f"\nshared core (Chrome AND Safari pass): {len(core)} files")
for e in ("firefox", "ladybird", "servo"):
    n = sum(F[e][k] for k in core); print(f"{e:9} {100*n/len(core):.1f}%")
c = {k for k in common if F["chrome"][k]}; s = {k for k in common if F["safari"][k]}
print(f"\nChrome-only passes: {len(c-s)}   Safari-only passes: {len(s-c)}   Safari covers {100*len(c&s)/len(c):.1f}% of what Chrome passes")
def area(ks):
    return collections.Counter(k.split("/")[1] if k.split("/")[1] != "css" else "css/" + k.split("/")[2] for k in ks)
print("\nlargest areas Chrome passes and Safari does not:")
tot = area(c)
for a, n in area(c - s).most_common(14): print(f"  {a:34} {n:5} of {tot[a]}")
print("\nlargest areas of the shared core Servo fails:")
tc = area(core)
for a, n in area(k for k in core if not F["servo"][k]).most_common(8): print(f"  {a:34} {n:5} of {tc[a]}")
