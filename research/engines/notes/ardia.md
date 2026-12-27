# Ardia: qué es su motor y qué le sirve a Bruma

Rutas relativas a [`ardia@e27096c`](https://github.com/ardia-browser/ardia/tree/e27096cf818d5be2509959b5876049cc6dcf2076). Las de Bruma empiezan con `bruma:`. No ejecuté ni compilé nada. Origen: [L] código, [C] documentación o web, [I] inferido.

## Veredicto

- **No es un motor nuevo.** ArdiaCore es Chromium 159.0.8154.112 con los parches de Helium 0.23.4 y 212 parches propios [L `engine/patches/build/env.sh`, `engine/patches/series`].
- **No conviene como motor de Bruma si la meta es gastar menos.** Con sus propias mediciones queda cerca de Chrome: gana con 1 pestaña y pierde con 10 y 20 [C].
- **Ardia también trae WebKit.** `crates/ardia-webkit` maneja `WKWebView` desde Rust con objc2, como Bruma, y es Apache-2.0. Esa parte y su política de sueño son lo más útil.

## 1. Procesos

- En macOS Chromium manda: `+[ArdiaCoreEngine runWithArgc:argv:delegate:]` llama a `ChromeMain`, y la app vive en ese mismo proceso [L `engine/ardiacore/src/ardia/core/ardiacore_engine.mm:271-293`].
- Usa un proceso de contenido por pestaña: 25 procesos con 20 pestañas [C `scripts/benchmarks/perf/vs-browsers.md:149-150`]. No vi parches que toquen el sandbox o el aislamiento de sitios de Chromium [I].
- **Ellos ven un problema en este diseño:** si el motor se cuelga o cae, cae la app. Un RFC lo separa en dos procesos, y solo la fase 1 está hecha [C `spec/engine/out-of-process-architecture.md:3-18`].

## 2. Memoria

Medido por ellos, 16-10-2026, versión 0.2.37 [C `vs-browsers.md:22-29`]:

| | Ardia | Helium | Chrome 155 |
|---|---|---|---|
| 1 pestaña | 290 MB | 375 MB | 370 MB |
| 10 pestañas | 763 MB | 776 MB | 692 MB |
| 20 pestañas | 1183 MB | 1125 MB | 919 MB |
| CPU en reposo, 20 pestañas | 1,42% | 1,43% | 0,62% |

La 0.2.51 bajó a 238, 517 y 752 MB en otra prueba suya [C `scripts/benchmarks/perf/0.2.50-to-0.2.51.md:52-54`]. uBlock Origin clásico cuesta un proceso de 71 MB [C `vs-browsers.md:163`].

**Qué hace cada grupo de parches** (`engine/patches/chromium-*.patch`) [L]:

| Grupo | Qué hace |
|---|---|
| `blink-memory-monitor-off` | Cada proceso de contenido leía su memoria una vez por segundo para una métrica que nadie envía. Lo quita. Ahorra despertares, no memoria |
| `freeze-spares-live-connections` | Helium congela pestañas de fondo. Exceptúa las que tienen WebSocket, WebTransport o WebRTC |
| `memory-saver-pinned-tabs` | Las pestañas fijas también se descartan |
| `embedder-discard-veto` | La app puede impedir un descarte: formulario enviado, aviso al salir o descarga activa. Reintenta en 10 minutos como máximo |
| `mac-discard-keeps-pagehide` | La página alcanza a ejecutar `pagehide` antes de descartarse |
| `idle-timers-off` | Quita sondeos de 15 s y de 2 min de funciones que Ardia no muestra |
| `blink-page-snapshot`, `agent-tab-interceptors`, `lean-mode-loader-hook` | Son para agentes de IA. **`page-snapshot` no guarda una foto ni ahorra memoria**: entrega el DOM y el árbol de accesibilidad |

**Fuera de los parches** [L]:
- V8 limpia memoria a los 4 s de reposo (`crates/ardia-engine/src/launch/js_flags.rs:38-40`).
- **Presupuesto de pestañas despiertas.** El modo Equilibrado permite media pestaña por GB de RAM, entre 6 y 14, y duerme las que llevan 20 minutos ocultas (`crates/ardia-app/src/tab_lifecycle.rs:131-172`). La documentación da otros números.
- **Presión por consumo propio.** Avisa cuando Ardia usa el 25% de la RAM y pasa a crítico con el 35%, sin esperar a macOS (`tab_lifecycle/memory_pressure.rs:18-24,108-134`).
- **Perfiles sin ventana.** Los descarga a los 15 minutos. Con 4 perfiles bajó de 653 a 311 MB [C `scripts/benchmarks/perf/README.md:747-778`].

## 3. CPU y energía

- Alinea despertares con `AlignWakeUps` y `TimerSlackMac` [L `launch/macos.rs:4`].
- Congela pestañas de fondo por defecto [L `crates/ardia-app/src/boot.rs:734`].
- Avisa si una pestaña oculta usa 0,7 núcleos durante 2 minutos [L `busy_tabs.rs:18-21`].
- Ahorra más con batería baja o modo de bajo consumo [L `tab_lifecycle.rs:309-323`].

## 4. Extensiones

- **MV3 completo**, porque es Chromium. Instala directo desde Chrome Web Store [L `chromium-webstore-direct.patch`].
- **MV2 sigue activo**, por un [parche de ungoogled-chromium](https://github.com/imputnet/helium-chromium/blob/e90dedf85ec38c4fdf6baf7374faedf627c8c736/patches/ungoogled-chromium/extensions-manifestv2.patch) que Helium incluye [C]. El uBlock Origin clásico viene de fábrica: es el fork de Helium, 1.77.4, con `webRequest` [L `packages/ardiacore/scripts/ubo.sh`].
- Al importar desde Chrome salta las MV2 [L `crates/ardia-import-readers/src/extensions.rs:92-96`]. Habría que cargarlas como carpeta [I].
- **Sus páginas WebKit no usan `WKWebExtension`**: no aparece en `crates/` [L]. Ahí Bruma va más adelante.

## 5. ¿Puede Bruma cargar ArdiaCore desde Rust?

**Se puede cargar en macOS, pero no hay una API hecha para terceros.**

- **`ARDIA_ENGINE_SURFACE_*` no sirve en Mac.** Los valores son WIN32, X11 y WAYLAND. La tabla C `ArdiaEngineApi` es solo para Linux y Windows [C `spec/engine/api.md:3-13,168-170`]. En esas plataformas el motor carga la app, no al revés [C `api.md:15-28`].
- **En Mac el contrato es otro.** Es Objective-C privado (`engine/ardiacore/src/ardia/core/public/ArdiaCore.h`, 448 líneas) más las funciones C `ac_engine_set_event_sink` y `ac_engine_call`. Ardia lo envuelve con un puente de 5.093 líneas [L `crates/ardia-engine/src/macos/bridge.mm`]. No vi número de versión en ese contrato, y el motor se fija por hash.
- **Bruma tendría que:** abrir el framework, entregarle el hilo principal y `argc/argv` al arrancar, volver a firmar los procesos ayudantes y rehacer pestañas, permisos, descargas y contraseñas [I]. No se puede encender a media sesión sin un proceso aparte [I].
- **Hay binario arm64.** [`ArdiaCore-b28f0fb45919.tar.xz`](https://github.com/ardia-browser/ardia/releases/tag/engine-b28f0fb45919) pesa 106 MB comprimido [C]. El DMG de Ardia pesa 209 MB [C README], y la app 0.2.37 ocupaba 446 MB en disco [C `vs-browsers.md:40`].

**Licencias** [L `NOTICE`]:

| Pieza | Licencia | Efecto para Bruma |
|---|---|---|
| Binario ArdiaCore | GPL-3.0, por los parches de Helium | Distribuirlo cargado dentro de Bruma obligaría a publicar Bruma como GPL-3.0 [I]. |
| `crates/*` y fuentes propias | Apache-2.0 | Se puede copiar, con licencia y avisos |
| Parches con cabecera `GPL-3.0-only` | GPL-3.0 | Solo la idea |

## 6. Seguridad y mantenimiento

- Repo creado en junio de 2026. Dos personas suman la mayoría de los commits y hay 3.643 issues y PR abiertos [C API de GitHub].
- Hubo 14 versiones estables entre el 24-10 y el 24-12-2026 [C].
- Tomó Chromium 159.0.8154.112 un día después de que saliera [C `spec/engine/build.md:987`, chromiumdash].
- Publicó un aviso crítico: [XSS universal](https://github.com/ardia-browser/ardia/security/advisories/GHSA-86mr-pfmw-8vw3) desde «Hide Element» [C]. Vino de una función propia, no de Chromium.
- **Compila sin Safe Browsing** (`safe_browsing_mode=0`) [C `build.md:949`].
- Se declaran un equipo pequeño y apuntan a corregir fallas graves en 30 días [C `SECURITY.md`].

## 7. Qué le falta

- **Widevine en Mac.** Los sitios con DRM se abren en su WebKit [C `spec/dia-parity.md:94`].
- **Passkeys de iCloud.** Apple no le ha dado el permiso, igual que a Bruma [C `dia-parity.md:95`].
- **Push web**, apagado [L `chromium-helium-web-push-off.patch`].
- Contraseñas, descargas, cámara, WebRTC, inspector, impresión, IME y accesibilidad vienen de Chromium, pero la app debe conectar buena parte de su interfaz [I].

## 8. Qué puede tomar Bruma sin cambiar de motor

Orden por valor/esfuerzo. Los archivos citados son Apache-2.0, así que el código se puede copiar con aviso. Ningún ahorro está medido en Bruma.

**1. Medir despertares por segundo en el control de publicación.**
- *Ardia:* compara versiones por despertares. Así vio subir la 0.2.51 de 7,35 a 8,40 por segundo [C `0.2.50-to-0.2.51.md:43`].
- *Bruma:* `bruma:bench/gate.mjs` mide memoria, CPU e inicio. `memtree.c:30` ya llama a `proc_pid_rusage`, que también entrega los despertares.
- *Ahorro:* ninguno directo. Permite probar las ideas 2, 3 y 4.

**2. Agrupar las alarmas de las extensiones.**
- *Ardia:* elimina timers en reposo (`idle-timers-off`). Aplicarlo a las alarmas es idea mía.
- *Bruma:* envolver `chrome.alarms.create` en `compat.js`, que hoy no lo toca. Subir el período mínimo a unos 5 minutos cuando nadie usa el equipo o hay batería.
- *Ahorro:* Bruma midió que Dark Reader y Bitwarden despiertan cada minuto por 30 s, con 35 y 127 MB. Espaciarlas evitaría buena parte [I].
- *Riesgo:* Bitwarden usa esa alarma para bloquearse. Necesita una excepción o seguirá abierto más tiempo.

**3. Ahorro según batería.**
- *Ardia:* `battery_saver_wanted`, `tab_lifecycle.rs:309`.
- *Bruma:* no lee la batería ni el modo de bajo consumo. Con `NSProcessInfo.isLowPowerModeEnabled` y su notificación, bajar el sueño de 5 minutos a 1.
- *Ahorro:* conjetura.

**4. Avisar de una pestaña oculta que gasta CPU.**
- *Ardia:* `busy_tabs.rs` y `child_cpu/macos.rs`. Mira cada 20 o 60 s, y ofrece Dormir o Mantener.
- *Bruma:* ya calcula la CPU de cada pestaña en `usage/mod.rs`. Falta revisarla sin la ventana Consumo, solo si hay pestañas de fondo despiertas.
- *Ahorro:* conjetura. Sirve para las que no duermen: con texto, audio o marcadas «siempre despierta».

**5. Límite por consumo propio, no solo por tiempo.**
- *Ardia:* `memory_pressure.rs:108`. Con 40 páginas bajó de 2931 a 1847 MB, forzando una espera de 2 minutos [C `dia-parity.md:237`].
- *Bruma:* hoy solo usa el tiempo y la señal de macOS (`bruma-core/src/tabs/memory.rs:3`). Sumar los procesos y, al pasar el 25% de la RAM, dormir primero las menos recientes.
- *Ahorro:* menor que en Ardia, porque Bruma ya duerme a los 5 minutos [I]. Ayuda al abrir muchas pestañas seguidas.

**6. Dormir por tandas cuando falta memoria.**
- *Ardia:* 4 pestañas por vuelta. Distingue aviso (5 min ocultas) de crítico (2 min).
- *Bruma:* `memory_is_low` (`page/sleep.rs`) intenta dormir todo al primer aviso, incluso lo que dejaste hace un segundo.
- *Ahorro:* evita recargas de red y CPU [I]. A cambio libera memoria más lento.

**7. No dormir enseguida lo que siempre vuelves a abrir.**
- *Ardia:* protege las pestañas con 15 o más visitas y las reabiertas antes de 30 minutos (`tab_lifecycle.rs:56,65,205-215`).
- *Bruma:* duplicar la espera de una pestaña que despertó hace poco, y contar cuántas se reabren pronto.
- *Ahorro:* menos recargas, más memoria [I].

**8. Arrancar primero solo las extensiones que tocan la página.**
- *Ardia:* deja salir la petición y espera los scripts recién en la respuesta (`build.md:373`). La espera de uBlock tiene un tope de 10 s [C `dia-parity.md:598`].
- *Bruma:* `start_extensions` espera a todas antes de abrir la primera página, y no vi un tope. Dejar para después las que no tienen `content_scripts` ni reglas de red.
- *Ahorro:* baja el pico de 493 MB al abrir [I]. Puede ser poco: casi todas las probadas tocan páginas.

**9. Modo «sin imágenes, fuentes ni video» por sitio.**
- *Ardia:* su «lean mode» lo hace para agentes [C `spec/cli.md:177`].
- *Bruma:* una lista de reglas aparte con `resource-type`, y un interruptor junto a `ShowsAds` en `sites/mod.rs`.
- *Ahorro:* conjetura, probablemente grande en portadas de noticias. Rompe el aspecto, así que va apagado.

### Descartadas

- **Reemplazar WebKit por ArdiaCore.** Más peso, GPL y una API privada. Solo tendría sentido si uBlock clásico fuera intocable.
- **ArdiaCore como segundo motor opcional.** Ardia prueba que ambos conviven en una app, pero en Mac necesitaría el modo de dos procesos, que no está terminado.
- **Congelar pestañas y devolver memoria libre del proceso propio.** Bruma ya midió que no ayudan.
- **Opciones de V8 y PartitionAlloc.** WebKit no las tiene, y no conozco una API pública equivalente [I].
- **Compilar reglas en otro proceso y proteger formularios, llamadas y audio.** Bruma ya lo hace.
- **Descargar perfiles.** Bruma no tiene.
- **Proteger toda página con WebSocket.** Mantendría despiertos muchos sitios. Basta la lista «siempre despierta» [I].

## Límites

Las cifras de Ardia son suyas, con sus páginas y en otra máquina. No verifiqué la firma ni los símbolos dentro del binario publicado: leí la lista de exportación y el cargador.
