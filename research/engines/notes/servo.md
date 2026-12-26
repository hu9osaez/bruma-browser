# Servo para Bruma

Código leído: `cd0fd94c96f4` (26-12-2026), versión 0.9.0. Las rutas son relativas a [ese commit](https://github.com/servo/servo/tree/cd0fd94c96f47876479f0d97f6f9237990d0791c). No compilé ni ejecuté nada.
**[L]** leído en código, **[C]** citado, **[I]** inferido. **[M-Bruma]** es una medida del informe de la fase 1.

## Veredicto

**No conviene cambiar a Servo hoy.** Tres razones, cada una suficiente:

1. **Gasta más.** 448 MB contra 101 con 1 pestaña, y 1303 contra 875 con 30 [M-Bruma].
2. **No tiene extensiones**, ni un plan público para tenerlas [C].
3. **En un Mac con Apple Silicon no tiene sandbox.** Activarlo cierra el proceso con un `panic` [L].

Se embebe bien desde Rust y mejora rápido. Vale la pena volver a medirlo, no migrar.

## 1. Procesos

- **Un solo proceso por defecto.** `multiprocess: false` y `sandbox: false` en `components/config/opts.rs:256,261` [L]. Un fallo de memoria en una página puede cerrar el browser entero [I].
- **Sin sandbox en arm64.** `create_sandbox` hace `panic!` en `aarch64`, sin excepción para macOS (`components/servo/servo.rs:1633-1645`) [L]. El perfil para Mac sí existe (`components/constellation/sandboxing.rs:58`). Issue abierto desde mayo de 2025: [#36907](https://github.com/servo/servo/issues/36907) [C].
- **Separa por sitio, pero en hilos.** Cada dominio registrado tiene su hilo de scripts dentro de un grupo de pestañas relacionadas (`components/constellation/constellation.rs:909-1000`) [L]. Dos pestañas independientes del mismo sitio no lo comparten [L]. Con `multiprocess`, cada hilo es un proceso.
- **Comparte entre pestañas** la red, el cache HTTP, las fuentes del sistema y el pintor [L]. Las imágenes decodificadas no: cada página tiene su cache y solo comparten los hilos (`components/net/image_cache.rs:890-900`) [L].

## 2. Memoria

| Mecanismo | Valor | Dónde |
|---|---|---|
| Cache HTTP en memoria | 5000 entradas, contadas y **no pesadas** | `components/config/prefs.rs:640`, `components/net/http_cache.rs:338` |
| Cache HTTP en disco | Apagado, 100 MB | `prefs.rs:636` |
| Páginas anteriores vivas | Hasta 20 por pestaña | `prefs.rs:645`, `constellation.rs:6187` |
| GC incremental | Apagado: su comentario avisa que puede corromper memoria | `prefs.rs:595` |
| GC que compacta | Apagado: no funciona con el layout | `prefs.rs:588` |
| Hojas de estilo iguales | Una copia por hilo de scripts, copia al modificar | `components/script/dom/css/stylesheetcontentscache.rs` |
| Informe `about:memory` | Por componente y por página | `components/profile/mem.rs` |

Todo [L].

**Lo que falta:**
- **No reacciona a la falta de memoria del sistema.** No encontré ningún código que la escuche [L].
- **No descarta pestañas.** Queda en manos de quien embebe [L].
- **Cerrar una pestaña no devuelve sus imágenes.** Otro browser sobre Servo 0.6.0 cerró una de 529 MB y recuperó unos 6. Issue abierto [#48613](https://github.com/servo/servo/issues/48613) [C]. Choca con dormir pestañas, el núcleo de Bruma.

**Avance real.** Entre 0.6.0 y 0.9.0, en Speedometer 3.1, la memoria promedio bajó de 2833 a 1063 MB y la máxima de 4883 a 1255 MB, medido por ellos ([0.9.0](https://servo.org/blog/2026/12/11/servo-0.9.0-release/)) [C].

## 3. CPU y energía

- **Una pestaña oculta se frena sola.** Detiene animaciones y `requestAnimationFrame`, y sus timers esperan al menos 1 s (`constellation.rs:5855`, `components/script/dom/window/window.rs:3929`, `prefs.rs:606`) [L].
- **Pinta bajo demanda.** Sin cambios ni animaciones no programa nada. Si el script anima sin cambiar el DOM, baja a 33 cuadros por segundo (`components/script/event_loop/script_thread.rs:1318-1373`) [L].
- **JavaScript:** SpiderMonkey, con intérprete y dos JIT activos (`prefs.rs`) [L].
- **GPU o CPU:** WebRender pinta la página con OpenGL. El canvas 2D usa la CPU, con 3 hilos [L]. Ellos midieron hasta 42% menos energía por cuadro al repartirlo ([julio](https://servo.org/blog/2026/08/31/july-in-servo/)) [C].

## 4. Extensiones

**No soporta WebExtensions, ni MV2 ni MV3.** No hay código de la API en `components`, `ports` ni `ffi` [L].

- El pedido [#49799](https://github.com/servo/servo/issues/49799) se cerró en noviembre de 2026. Una de las personas que más aportan objetó el cierre: lo ve valioso, pero faltan requisitos previos [C].
- Uno es ejecutar scripts aislados de la página, abierto desde 2016: [#13263](https://github.com/servo/servo/issues/13263) [C]. Service workers está apagado por defecto (`prefs.rs:516`) [L].
- El bloqueo de anuncios tampoco está integrado: [#45934](https://github.com/servo/servo/issues/45934) y [#48884](https://github.com/servo/servo/issues/48884), abiertos [C]. Hoy se puede cancelar cada petición con `load_web_resource` (`components/servo/webview_delegate.rs:1084`) [L].

Bruma tendría que escribir toda esa API [I].

## 5. Embeber en Rust sobre macOS arm64

**Sí se puede, y es su punto fuerte.**

- **Crate:** [`servo` 0.9.0](https://crates.io/crates/servo) en crates.io [C]. La API gira en torno a `Servo`, `WebView` y `WebViewDelegate` [L]. No es estable: su libro dice que «sigue evolucionando» [C].
- **C:** `ffi/capi` genera una librería dinámica con cabeceras. La ABI estable figura como meta futura en `ffi/capi/README.md` [L].
- **Ventana:** la pone la app, que entrega un `RenderingContext`, reenvía teclado y mouse, y llama a `paint()` [L].
- **Licencia:** MPL-2.0. Permite una app cerrada. Obliga a publicar los archivos MPL que modifiques, no el resto [I].
- **Binario:** `servoshell` para arm64, un `.dmg` de 106 MB [C]. Es una demo.
- **Video:** el crate no trae GStreamer activo por defecto. En macOS hay que instalarlo y distribuirlo [C, [libro](https://book.servo.org/embedding/overview.html)] [I].

## 6. Seguridad y mantenimiento

- **Ritmo:** una versión casi cada mes. Hubo unos 612 commits en 30 días [C, API de GitHub].
- **LTS:** una rama cada 6 meses, con unos 9 meses de parches de seguridad, «en la medida de lo posible» y sin garantías [C, [libro](https://book.servo.org/print.html)].
- **Avisos:** 5 de gravedad alta publicados el 4-11-2026. Uno exponía preferencias internas a páginas web: [GHSA-g642-f7qj-wgxp](https://github.com/servo/servo/security/advisories/GHSA-g642-f7qj-wgxp) [C].
- **Madurez:** su README lo llama «prototype web browser engine» [L].
- **Quién parchea:** la comunidad, parte de ella financiada con [donaciones](https://servo.org/blog/2026/09/15/one-year-of-sponsorship/) [C]. Bruma tendría que publicar cada arreglo; hoy lo hace Apple [I].
- **No acepta aportes hechos con IA:** [política](https://book.servo.org/policy/ai-usage.html) [C].

## 7. Qué le falta a Bruma si cambia

| Función | Estado en Servo |
|---|---|
| Descargas | No hay API para quien embebe [L] |
| Contraseñas y autollenado | No hay. Solo autenticación HTTP [L] |
| Cámara y micrófono | Apagados. `getUserMedia` abre el dispositivo **sin pedir permiso** (`components/script/dom/media/mediadevices.rs:49`) [L] |
| WebRTC | Experimental, apagado (`prefs.rs:544`) [L] |
| Passkeys | No encontré código [L] |
| EME | No hay. [#27623](https://github.com/servo/servo/issues/27623) abierto [C] |
| IME | Existe, pero los eventos de composición están apagados (`prefs.rs:486`) [L] |
| Accesibilidad | Con AccessKit, apagada (`prefs.rs:564`) [L] |
| Imprimir y buscar en la página | No encontré API [L] |
| Inspector | Servidor para las herramientas de Firefox, sin interfaz propia [L] |
| IndexedDB, IntersectionObserver, notificaciones, container queries | Apagados por defecto (`prefs.rs:504,505,508,617`) [L] |

## 8. Qué puede sacar Bruma sin cambiar de motor

**Servo aporta poco aquí.** Son siete ideas, por valor/esfuerzo. Solo 1, 2, 3 y 7 ahorran memoria. La MPL permite copiar archivos si publicas sus cambios, pero en 1 a 6 basta la idea.

**1. Un reloj propio para las páginas anteriores.**
- *Servo:* el historial tiene su propio límite, separado de la pestaña (`constellation.rs:6183-6215`).
- *Bruma hoy:* `watch_unused` usa el mismo plazo, 5 minutos, para pestañas y páginas anteriores (`crates/bruma/src/page/sleep.rs`).
- *Cómo:* pasar a `forget_left` un plazo menor, por ejemplo 60-90 s.
- *Ahorro:* las mismas páginas sumaban 429 de 583 MB [M-Bruma, 1 corrida]. Se liberarían unos 4 minutos antes.
- *Costo:* volver atrás después de ese plazo recarga.

**2. Dormir también la pestaña del frente cuando nadie ve la ventana.**
- *Servo:* «oculta» se aplica a cualquier vista que no se ve, sin excepción para la activa (`constellation.rs:5855`).
- *Bruma hoy:* `behind()` excluye siempre la activa. Solo la ventana Consumo mira si está tapada (`crates/bruma/src/usage/window.rs:412`).
- *Cómo:* `windowDidChangeOcclusionState:` en la ventana principal. Si sigue tapada o minimizada tras el plazo, la pestaña activa pasa por las mismas comprobaciones que las demás.
- *Ahorro:* una pestaña completa. Unos 128 MB en portadas reales con bloqueo [I, 768 MB entre 6].
- *Costo:* al volver hay que esperar la recarga. Conviene un plazo largo, como 15-30 minutos.

**3. Espaciar las alarmas de las extensiones cuando nadie mira.**
- *Servo:* `slow_down()` impone un mínimo a los timers de lo oculto (`components/script/event_loop/timers.rs:600`).
- *Bruma hoy:* **ya lo probaste.** El commit `ed41e91` agrupa las alarmas y quedó fuera de `main`, porque Bitwarden podría bloquearse hasta un minuto tarde (`docs/bitacora.tsv:13`).
- *Lo nuevo:* aplicarlo solo con Bruma en segundo plano, y dejar fuera a las extensiones que bloquean una bóveda.
- *Ahorro:* 319 contra 204 MB con tres extensiones [M-Bruma, 1 corrida]. Sin Bitwarden será bastante menos [I]. Sigue siendo decisión tuya.

**4. Detectar una página colgada.**
- *Servo:* un vigilante avisa a los 1 y 5 s (`script_thread.rs:920`). Aún no ofrece cerrarla (`constellation.rs:1331`).
- *Cómo:* implementar `_webViewWebProcessDidBecomeUnresponsive:`, [nombre privado de WebKit](https://github.com/WebKit/WebKit/blob/3b1ef66b3b91aeb2c52d1d8f64609279418a6d73/Source/WebKit/UIProcess/API/Cocoa/WKNavigationDelegatePrivate.h#L79). De fondo, ofrecer dormirla. Al frente, ofrecer recargar.
- *Ahorro:* CPU y batería solo en ese caso [conjetura]. Bruma hoy maneja el cierre del proceso, no el cuelgue.

**5. Una prueba automática de fugas.**
- *Servo:* `about:memory` señala páginas que ya debían haberse soltado ([septiembre](https://servo.org/blog/2026/11/05/september-in-servo/)).
- *Bruma hoy:* tuvo dos fugas. La de la barra de marcadores se confirmó con un script suelto que contaba objetos con `heap`. `tests/memory.test.mjs` cuenta procesos web, no objetos.
- *Cómo:* abrir y cerrar pestañas, paneles y ventanas 40 veces, y exigir con `heap` que cada clase propia vuelva a su número inicial.
- *Ahorro:* nada hoy. Evita pérdidas en sesiones largas [I].

**6. Medir también el máximo, no solo el reposo.**
- *Servo:* publica promedio y máximo durante Speedometer.
- *Bruma hoy:* `bench/gate.mjs` mide después de unos 14 s de calma.
- *Cómo:* leer `ri_lifetime_max_phys_footprint`, en la misma estructura que `bench/memtree.c:29` ya pide.
- *Ahorro:* ninguno directo. Muestra picos que hoy no se ven.

**7. Modo lectura sin proceso web.**
- *Servo:* su [`html5ever`](https://github.com/servo/html5ever) lee HTML en Rust. Es MIT o Apache-2.0, así que se puede usar tal cual. Bruma no lo tiene.
- *Cómo:* Readability sigue en la página. Bruma convierte su resultado en texto de AppKit.
- *Ahorro:* los 30 a 65 MB del proceso de lectura [M-Bruma], menos lo que gaste el texto nativo.
- *Costo:* alto. Tablas, videos y fórmulas se verían peor.

### Descartadas

| Idea de Servo | Por qué no |
|---|---|
| Un solo proceso para todas las pestañas | Pierde aislamiento y ni siquiera ahorra: cada pestaña extra cuesta 29 MB en Servo y 27 en WebKit [M-Bruma] |
| Preparar un proceso para clonar ([#48185](https://github.com/servo/servo/issues/48185)) | Aún no existe en Servo, y no controlas cómo WebKit crea los suyos |
| Compartir hojas de estilo, afinar el GC, limitar hilos | Ocurre dentro del motor. `WKWebView` no da acceso |
| Frenar timers de fondo | WebKit ya lo hace, y congelar no ahorró en tu prueba |
| Pintar solo si hay cambios | Bruma ya pausa su reloj de pintado (`crates/bruma-paint/src/gpui_port.rs:52-62`) |
| Un gancho para bloquear anuncios | `WKContentRuleList` es mejor. El propio #48884 lo pone de modelo |

## Cuándo volver a mirarlo

Cuando se cumplan las cuatro: sandbox en Mac arm64, #48613 cerrado, menos de 150 MB con una pestaña, y un plan público de extensiones. Una medición por cada LTS alcanza [I].
