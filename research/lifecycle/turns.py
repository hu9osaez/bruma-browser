"""turns.py <file.jsonl>: median, range and samples of each kind, and the difference with `off` round by round."""
import collections, json, statistics as st, sys
rows = [json.loads(l) for l in open(sys.argv[1])]; by = collections.defaultdict(dict)
for r in rows: by[r['scene'], r['kind']][r['round']] = r
for (scene, kind), runs in sorted(by.items()):
    for what in ('mean', 'mb', 'least', 'own', 'wakeups', 'interrupts', 'mw'):
        if what not in next(iter(runs.values())): continue
        v = [r[what] for r in runs.values()]; off = by[scene, 'off']; d = [r[what] - off[i][what] for i, r in runs.items() if i in off]
        print(f"{scene:5}{kind:6}{what:11}{st.median(v):8.2f} ({min(v):.2f} a {max(v):.2f}) n={len(v)}" + ('' if kind == 'off' else '   sin off en la misma ronda' if not d else f"   contra off {st.median(d):+8.2f} ({min(d):+.2f} a {max(d):+.2f})"))
