# Comparación de motores

Código desechable para decidir, no es producto. Las conclusiones están en [`docs/motores.md`](../../docs/motores.md).

## Qué se midió

| Motor | Versión | De dónde |
|---|---|---|
| WebKit | 26.6, el de macOS | `research/shells/webkit-tabs.swift` |
| Bruma | `f96af3c`, y `527a244` en `web-shipped.jsonl`, con `bruma-at.patch` | compilada aquí |
| Chromium | 159.0.8154.112 | [Chrome for Testing](https://googlechromelabs.github.io/chrome-for-testing/), estable |
| Ardia | 0.2.53, con Chromium 159.0.8154.112 | [release](https://github.com/ardia-browser/ardia/releases/tag/v0.2.53) |
| Servo | 0.9.0 | [release](https://github.com/servo/servo/releases/tag/v0.9.0) |
| Ladybird | 2026.52.0 | [ladybird.org](https://ladybird.org/download/) |
| Hemoglobin, macOS | `61199f0`, rama `mac` | [su CI](https://github.com/G-man3207/Hemoglobin/actions/runs/51972555223), artefacto `hemo` |
| Hemoglobin, Linux | rama `main` | su CI, artefacto `aarch64` del 26-12-2026 |

Los snapshots públicos de Chromium no sirven para comparar velocidad: no traen las optimizaciones de la versión oficial.

## Preparar

Todo va en `~/.cache/bruma-engines`, o donde diga `ENGINES`: `apps/{cft,ardia,servo,ladybird,hemo-linux}`, `dl/hemo-mac/x/hemo`, `bruma/Bruma.app` y `src/{speedometer,jetstream,bcd}`.

```sh
B=~/.cache/bruma-engines/bin; mkdir -p $B
cc -O2 -o $B/memtree ../../bench/memtree.c; cc -O2 -o $B/disclaim ../../bench/disclaim.c
swiftc -O -o $B/webkit-tabs ../shells/webkit-tabs.swift; swiftc -O -o $B/seen seen.swift
python3 -I packages.py ~/.cache/bruma-engines/packages     # las 16 extensiones
LISTS=<carpeta con las tres listas> node site.mjs <speedometer a9ba16a> <JetStream 3ed0ccc> &
```

- **Bruma:** `git apply bruma-at.patch`, compilar, y cambiar el nombre del paquete a `app.bruma.bench` para no tocar las preferencias de la tuya.
- **API web:** en `mdn-bcd-collector` `a15c9b8`, `git apply bcd-auto.patch`, `npm run build` y `PORT=8080 node app.js`.
- **Ventanas:** `AT="x,y"` dice dónde van, y `MAIN_HEIGHT` el alto de la pantalla principal. Se abren sin quitarte el teclado. No las tapes: un browser tapado trabaja menos, y `seen` queda en 0.

## Correr

| Pregunta | Comando |
|---|---|
| Memoria y CPU con 1, 10 y 30 pestañas | `tabs.sh 3 results/tabs.jsonl 1,10,30` |
| Speedometer y JetStream | `fill.sh speedometer <salida> 5` y `fill.sh jetstream <salida> 3` |
| API web | `node api.mjs <motor> <carpeta>`, luego `python3 bcd.py <carpeta>` |
| Sitios reales | `node web.mjs <motor> news` o `apps`. `SHOTS=<carpeta>` guarda capturas, y `sheet.py` las junta |
| Bruma contra Ardia, con bloqueo | `blocking.sh 6 results/web-blocking.jsonl` |
| Extensiones | `node extensions.mjs <chromium, ardia o ladybird> <paquetes>` |
| Suspender antes | `node suspend.mjs <default, soon o slow> <timers, apps o news>` |
| Lo mismo dentro de Bruma | `node suspend-bruma.mjs 3` |
| Linux | la imagen de `linux/Dockerfile`, con el repo en `/bruma` y las dos suites en `/suites`, y dentro `bash /bruma/research/engines/linux/run.sh 3 <salida> 1,10,30` |
| Las tablas del informe | `python3 summary.py` |

## Resultados

`results/summary.md` sale de los otros archivos con `summary.py`. `results/bcd.md` es la tabla de API web. `web-blocking-first.jsonl` es una primera tanda que el informe no usa. `web-shipped.jsonl` es la versión que quedó en Bruma, con 480 y con 20 segundos de espera.

`notes/` tiene la lectura del código de cada motor, hecha por agentes antes de medir. Donde una nota y el informe no coinciden, vale el informe:

- `hemoglobin.md` y `servo.md` usan cifras de la fase 1 o de cada proyecto.
- `hemoglobin.md` propone `_suspendPage:` y `webkit.md` la descarta. Lo que se midió fue `DebugWebProcessSuspensionDelay`.
- `webkit.md` dice que nadie midió la suspensión. Se midió después.
