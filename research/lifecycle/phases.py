"""phases.py <from-to,...> <file.jsonl>...: what each kind of process costs between those seconds, for each run.
cpu in % of a core, idle wakeups and all wakeups per second, power in mW, and the memory at the end."""
import collections, json, sys
spans = [tuple(map(float, s.split('-'))) for s in sys.argv[1].split(',')]
for f in sys.argv[2:]:
    runs = collections.defaultdict(list)
    for l in open(f):
        r = json.loads(l); runs[r['run']].append(r)
    for run, rows in runs.items():
        print('##', f.split('/')[-1], run)
        for a, b in spans:
            part = [r for r in rows if a <= r['t'] <= b + .5]
            if len(part) < 2: continue
            by = collections.defaultdict(lambda: [0.0] * 5); s = part[-1]['t'] - part[0]['t']
            for x, y in zip(part, part[1:]):
                old = {p[0]: p for p in x['procs']}
                for p in y['procs']:
                    for i in range(3, 7): by[p[1]][i - 3] += p[i] - (old[p[0]][i] if p[0] in old else 0)
            for p in part[-1]['procs']: by[p[1]][4] += p[2]
            by['ALL'] = [sum(v[i] for v in by.values()) for i in range(5)]
            for n, v in sorted(by.items(), key=lambda x: -x[1][4]):
                if n == 'ALL' or v[4] >= 5: print('  %3.0f-%-3.0f %-20s cpu %6.2f%%  idle wk %6.1f/s  wk %7.1f/s  %7.2f mW  %7.1f MB' % (a, b, n, 100 * v[0] / s, v[1] / s, v[2] / s, 1000 * v[3] / s, v[4]))
