# Qué gastan las pestañas y las extensiones que nadie usa

Medidas del 27-12-2026 con WebKit 7624.5.1.11.3. Las ventanas quedan ocultas, y ninguna usa el perfil de la persona. Los datos crudos están en `results/`.

Antes, desde la raíz: `bench/setup.sh`, `./bundle.sh` y, para comparar con WebKit solo, `swiftc -O -o build/webkit-tabs research/shells/webkit-tabs.swift`. `$E` es una carpeta con `ubol.zip`, `darkreader.zip`, `sponsorblock.zip` y `bitwarden.zip`.

| Pregunta | Comando, desde la raíz | Resultado |
|---|---|---|
| Qué hace cada proceso en cada segundo | `node research/lifecycle/trace.mjs ten salida.jsonl`, también `news` y, con `PACKAGES=$E` delante, `packages` | `burst-20`, `burst-480`, `news-wiki`, `news-cnn`, `packages` |
| Cuándo se junta el gasto, y cuánto cuesta cada tramo | `python3 research/lifecycle/bursts.py <archivo>`, `python3 research/lifecycle/phases.py 40-60 <archivo>` | |
| Con qué pilas | `node research/lifecycle/stacks.mjs <carpeta>` | |
| Qué ahorra cada ajuste de `malloc`, y el ruido | `node research/lifecycle/turns.mjs $E salida.jsonl 6`, luego `python3 research/lifecycle/turns.py salida.jsonl` | `malloc` |
| Si cambia el primer dibujo al abrir | `REPS=20 node research/lifecycle/start.mjs $E - MallocSpaceEfficient=1 -`, y con `-` en vez de `$E` sin extensiones | `start-malloc` |
| Si cambia la vuelta a una pestaña | `node bench/frames.mjs <binario> <binario>` | `frames` |
| Cuánto tarda en volver una portada, y qué libera descartarla | `node research/lifecycle/back.mjs salida.jsonl 3` | `back` |
| Si el peso del proceso de una pestaña dice lo que libera dormirla, y en cuánto tiempo | `node research/lifecycle/weight.mjs salida.jsonl 2` | `weight` |
| Qué libera cada segundo dormir de a una con poca memoria, contra una versión anterior | `node research/lifecycle/relief.mjs <binario anterior> salida.jsonl 3` | `relief` |
| Qué cuestan cuatro alarmas por minuto, separadas o juntas | `node research/lifecycle/alarms.mjs salida.jsonl` | `alarms` |
| Qué cuesta el cursor de un campo de texto | `node research/lifecycle/caret.mjs salida.jsonl 3` | `caret` |
| Qué guarda el proceso de gráficos de las portadas congeladas | `node research/lifecycle/gpu.mjs <carpeta>` | |

## Cómo no engañarse

- **Compara dos ajustes con el mismo binario.** Una copia recién hecha de la misma app abre 40 ms más lento que la original. `BRUMA` elige el binario, y `malloc` se cambia con variables.
- **Con extensiones, mide minutos enteros.** Vuelven cada minuto durante unos 30 s, y una ventana de 20 s dice más de cuándo miraste que de lo que cuestan.
- **Con diez pestañas, espera 35 s antes de medir el reposo.** WebKit congela cada una a los 20 s y antes libera su memoria, lo que gasta una vez medio segundo de procesador.
- **Mira todos los despertares, no solo los que sacan al procesador del reposo.** Esos dependen de qué más hace el equipo.
- **No abras The Verge en una medición.** Usa WebCrypto, y macOS pide permiso para que esa copia de Bruma lea su clave del llavero. La página queda detenida hasta que alguien responde, y el aviso le aparece a la persona. Los resultados de las seis portadas la incluyen, y desde `weight` son cinco.
- `video-frozen-stopped` y `media-media` son de un cambio descartado: parar los videos de las pestañas congeladas.
