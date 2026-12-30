"""summary.py: the tables of docs/motores.md, from results/. Median, and lowest and highest in brackets."""
import collections
import json
import math
import pathlib
import statistics
import sys

HERE = pathlib.Path(__file__).parent / 'results'
ORDER = ['webkit', 'bruma', 'bruma-blocking', 'bruma-soon', 'ardia', 'chromium', 'servo', 'ladybird', 'hemoglobin', 'webkitgtk']
SKIPPED = 'transformersjs-bert-wasm'  # Servo does not end it, so no engine counts it.


def rows(name):
    return [json.loads(line) for line in (HERE / f'{name}.jsonl').read_text().splitlines()]


def span(values, digits=0):
    values = sorted(values)
    show = lambda value: f'{value:.{digits}f}'.replace('.', ',')  # noqa: E731
    return f'{show(statistics.median(values))} ({show(values[0])}-{show(values[-1])})'


def group(records, *keys):
    groups = collections.defaultdict(list)
    for record in records:
        groups[tuple(record[key] for key in keys)].append(record)
    return dict(sorted(groups.items(), key=lambda item: (ORDER.index(item[0][0]) if item[0][0] in ORDER else 99, *map(str, item[0][1:]))))


def table(title, head, lines):
    print(f'\n### {title}\n\n| ' + ' | '.join(head) + ' |\n' + '|---' * len(head) + '|')
    for line in lines:
        print('| ' + ' | '.join(map(str, line)) + ' |')


def keep(name, records, stands):
    """The runs that stand. The others are named, so that nobody misses them in silence."""
    records = list(records)
    kept = [run for run in records if stands(run)]
    if len(kept) < len(records):
        print(f'{name}: {len(records) - len(kept)} of {len(records)} runs do not count', file=sys.stderr)
    return kept


def in_sight(run):
    """Hemoglobin has no window on macOS, and Linux does not say."""
    return all(run['pages']) and (run.get('seen') != 0 or run['engine'] == 'hemoglobin')


def tabs(name, title):
    by = group(keep(name, rows(name), in_sight), 'engine', 'tabs')
    lines = []
    for engine in dict.fromkeys(key[0] for key in by):
        if any((engine, count) not in by for count in (1, 10, 30)):
            print(f'{name}: {engine} has no good run for some count of tabs', file=sys.stderr)
            continue
        runs = {count: by[engine, count] for count in (1, 10, 30)}
        middle = {count: statistics.median(run['mb'] for run in found) for count, found in runs.items()}
        lines.append([engine, *(span([run['mb'] for run in found]) for found in runs.values()), f'{(middle[30] - middle[10]) / 20:.0f}',
                      span([max(0, run['idle_cpu']) for run in runs[10]], 2), statistics.median(run['procs'] for run in runs[10]), len(runs[1])])
    table(title, ['motor', '1 pestaña, MB', '10, MB', '30, MB', 'MB por pestaña extra', 'CPU en reposo con 10, %', 'procesos con 10', 'rondas'], lines)


def good(records):
    return [run for run in records if run.get('finished') and run['seen'] != 0]


def speed():
    lines = []
    for (engine,), runs in group(good(rows('speedometer')), 'engine').items():
        lines.append([engine, span([run['score'] for run in runs], 1), span([run['cpu_s'] for run in runs], 1), span([run['peak_mb'] for run in runs]), len(runs)])
    table('Speedometer 3.1', ['motor', 'puntaje', 'CPU, s', 'memoria máxima, MB', 'rondas'], lines)
    lines = []
    for (engine,), runs in group(keep('jetstream', good(rows('jetstream')), lambda run: 'tests' in run), 'engine').items():
        scores = [math.exp(statistics.fmean(math.log(value) for key, value in run['tests'].items() if key != SKIPPED)) for run in runs]
        lines.append([engine, span(scores), span([run['cpu_s'] for run in runs]), span([run['peak_mb'] for run in runs]), len(runs)])
    table('JetStream 3, las 76 pruebas que terminan todos', ['motor', 'puntaje', 'CPU, s', 'memoria máxima, MB', 'rondas'], lines)
    lines = [[engine, span([run['score'] for run in runs], 1), len(runs)] for (engine,), runs in group(keep('speedometer1', rows('speedometer1'), lambda run: run.get('score')), 'engine').items()]
    table('Speedometer con una sola vuelta', ['motor', 'puntaje', 'rondas'], lines)
    lines = [[engine, span([run['score'] for run in runs], 1), len(runs)] for (engine,), runs in group(keep('linux-speed', rows('linux-speed'), lambda run: run.get('score')), 'engine').items()]
    table('Speedometer en Linux, sin GPU', ['motor', 'puntaje', 'rondas'], lines)


def web():
    for name, title in (('web', 'Seis portadas de noticias, sin bloqueo salvo el que trae Ardia'), ('web-blocking', 'Seis portadas de noticias, cada uno con su bloqueo')):
        # The rounds of `web` only looked at the window at the end, so all of them count there.
        runs = [run for run in rows(name) if run['list'] == 'news' and (name == 'web' or run['seen'] == 1)]
        runs = keep(name, runs, lambda run: len(run['sites']) == 6 and run.get('still') in (None, 6))
        lines = [[engine, span([run['mb'] for run in found]), span([run['idle_cpu'] for run in found], 1), len(found)] for (engine,), found in group(runs, 'engine').items()]
        table(title, ['motor', 'memoria, MB', 'CPU en reposo, %', 'rondas'], lines)


def suspend():
    lines = []
    for (pages, mode), runs in sorted(group(rows('suspend'), 'pages', 'mode').items()):
        last = [run['at'][-1] for run in runs]
        lines.append([pages, mode, span([at['mb'] for at in last]), span([at['cpu'] for at in last], 2), span([run['back_ms'] for run in runs]), len(runs)])
    table('Suspender antes, a los 90 s', ['páginas', 'modo', 'memoria, MB', 'CPU, %', 'volver, ms', 'rondas'], lines)
    lines = [[engine, span([run['mb'] for run in runs]), span([run['cpu'] for run in runs], 2), len(runs)] for (engine,), runs in group(rows('suspend-bruma'), 'engine').items()]
    table('Lo mismo dentro de Bruma, a los 45 s', ['', 'memoria, MB', 'CPU, %', 'rondas'], lines)


tabs('tabs', 'macOS: diez apps web')
tabs('linux', 'Linux en un contenedor, sin GPU, en PSS')
speed()
web()
suspend()
