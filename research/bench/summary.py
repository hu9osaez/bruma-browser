"""summary.py <tabs.jsonl>: median and range per browser and tab count, plus the cost of each extra tab."""
import collections, json, statistics as st, sys
d = collections.defaultdict(list); ver = {}
for l in open(sys.argv[1]):
    r = json.loads(l); d[r["browser"], r["tabs"]].append(r); ver[r["browser"]] = r.get("version", "system WebKit / Servo 0.9.0")
B = list(dict.fromkeys(b for b, _ in d)); T = sorted({t for _, t in d})
missing = [f"{b} with {t} tabs" for b in B for t in sorted({10, *T}) if not d[b, t]]
if missing or len(T) < 2: sys.exit("the table needs every browser with 10 tabs and another count. Missing: " + (", ".join(missing) or "a second count"))
f = lambda b, t, k: [r[k] for r in d[b, t]]
print("| browser | " + " | ".join(f"{t} tabs, MB" for t in T) + " | MB per extra tab | CPU % idle, 10 tabs | runs |"); print("|" + "---|" * (len(T) + 4))
for b in sorted(B, key=lambda b: st.median(f(b, T[-1], "mb"))):
    c = [f"{st.median(f(b,t,'mb')):.0f} ({min(f(b,t,'mb')):.0f}-{max(f(b,t,'mb')):.0f})" for t in T]
    per = (st.median(f(b, T[-1], "mb")) - st.median(f(b, T[0], "mb"))) / (T[-1] - T[0])
    print(f"| {b} | " + " | ".join(c) + f" | {per:.0f} | {st.median(f(b,10,'cpu_pct')):.2f} | {min(len(d[b,t]) for t in T)} |")
print("\n", ver)
