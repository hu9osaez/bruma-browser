# Pruebas de la fase 1

Código desechable para decidir, no es producto. Los resultados del 24-12-2026 están en `results/`.
Equipo: Apple M5, 32 GB, macOS 26.6.2.

## Preparar

```sh
export BIN=$PWD/bin; mkdir -p $BIN
cc -O2 -o $BIN/memtree ../bench/memtree.c
cc -O2 -o $BIN/disclaim ../bench/disclaim.c
swiftc -O -o $BIN/webkit-tabs shells/webkit-tabs.swift
swiftc -O -o $BIN/window-tabs shells/window-tabs.swift
swiftc -O -o $BIN/extprobe extensions/probe.swift
export SHELL_BIN=$BIN/webkit-tabs
git clone --depth 1 https://github.com/WebKit/Speedometer speedometer   # a9ba16a
node ../bench/server.mjs speedometer &                                   # puerto 8765
```

`SERVO` apunta a `servoshell` 0.9.0 y `CEF` a `cefclient` 156.0.35, los dos binarios oficiales.

## Correr

| Pregunta | Comando |
|---|---|
| Memoria y CPU con 1, 10 y 30 pestañas | `bench/run.sh 3 results/tabs.jsonl`, luego `python3 bench/summary.py results/tabs.jsonl` |
| Interop | `python3 wpt/compare.py <carpeta>` con los `results_url` de wpt.fyi, revisión `378208ebc4` |
| Swift, Rust o Blood | `node shells/compare.mjs 7 swift=... rust=... blood=...` |
| Extensiones | `UA="Version/26.6 Safari/605.1.15" extensions/run.sh <carpeta> <salida> http://s01.localhost:8765/probe/index.html` |
| Extensiones desde Rust | `extension <carpeta-extensión> http://s01.localhost:8765/probe/index.html`, en `shells/rust` |
| Memoria por extensión | `extensions/memory.sh <carpeta> [segundos]` |
| APIs que faltan | `python3 extensions/coverage.py <carpeta> <salida>` |
| Convertir listas | `adblock-bench convert <prefijo> easylist.txt easyprivacy.txt` |
| WebKit contra el motor de Brave | `adblock-bench judge requests.json 120 <listas> > judge.jsonl`, luego `node adblock/judge.mjs judge.jsonl <reglas>...` |
| Pestañas inactivas | `node bench/idle.mjs discard`, `mixed`, `timers` o `rules <reglas>...` |
| Pestañas nativas de macOS o tira propia | `SHELL_BIN=<window-tabs> [NATIVE=1] node bench/tabs.mjs webkit 1,10,30 5 3` |
| Sitios reales | `node bench/web.mjs webkit`, `webkit <reglas>...` o `chrome` |
| Kits de interfaz para Rust | `cargo build --release` en cada carpeta de `ui`, `clang -fobjc-arc -framework Cocoa -framework WebKit ui/appkit-page.m -o <salida>`, luego `node ui/measure.mjs 5 <nombre>=<binario>...` |
| Memoria del proceso de Bruma, dos versiones por turnos | `[IDLE=1500] node memory/appmem.mjs <repeticiones> <pestañas> <row\|column> <nombre>=<binario>...` |
| Inicio a primera petición, 6 veces | `BRUMA=<binario> node memory/start.mjs`, por turnos entre versiones |
| Páginas anteriores de una pestaña, con sitios reales | `IDLE=9000 node memory/back.mjs [binario]` |
| CPU de Bruma con 12 pestañas cargando detrás | `node memory/behind.mjs <repeticiones> <nombre>=<binario>...` |
| Modo lectura contra 33 artículos | `node reader/snapshot.mjs <carpeta>`, luego `node reader/compare.mjs <carpeta>` |
| Qué distingue a Bruma, con FingerprintJS 5.3.0 | `swiftc -O -o <salida> fingerprint/plain.swift`, luego `node fingerprint/compare.mjs <paquete de npm abierto> <salida>` |

En `ui`, la ventana de GPUI con una página es su ejemplo [`native_view`](https://github.com/zed-industries/gpui). Las otras son nuestras.

`requests.json` es el corpus público de [adblock-rust](https://github.com/brave/adblock-rust/tree/master/data).
No tapes las ventanas mientras mide: un browser oculto trabaja menos.
