"""bursts.py <file.jsonl>...: the seconds in which a process worked, and what the 5 s that bench/gate.mjs reads would give."""
import json, sys, collections
runs = collections.defaultdict(list)
for f in sys.argv[1:]:
    for l in open(f):
        r = json.loads(l); runs[(f.split('/')[-1], r['run'], r['suspends'])].append(r)
for key, rows in runs.items():
    print('##', *key, 'load', rows[0]['load'], 'mb', round(sum(p[2] for p in rows[-1]['procs']), 1))
    total = [sum(p[3] for p in r['procs']) for r in rows]
    # Every window of 5 s after second 14, as a percentage of a core.
    w = [(rows[i]['t'], 100 * (total[i + 5] - total[i]) / (rows[i + 5]['t'] - rows[i]['t'])) for i in range(14, len(rows) - 5)]
    if w: print('   5 s windows: worst %.2f%% from t=%.0f, median %.2f%%' % (*max(w, key=lambda x: x[1])[::-1], sorted(x[1] for x in w)[len(w) // 2]))
    for a, b in zip(rows, rows[1:]):
        if a['t'] < 3: continue
        old = {p[0]: p for p in a['procs']}
        busy = [(p[1], p[0], round(1000 * (p[3] - old[p[0]][3])), p[5] - old[p[0]][5], round(p[2] - old[p[0]][2], 1)) for p in b['procs'] if p[0] in old]
        for n, pid, ms, wake, mb in busy:
            if ms >= 30: print('   t=%4.1f %-22s %6d  %4d ms  %5d interrupts  %+6.1f MB' % (b['t'], n, pid, ms, wake, mb))
