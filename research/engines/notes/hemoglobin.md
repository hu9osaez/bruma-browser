# Hemoglobin y Blood

Leído el 26-12-2026, sin compilar ni ejecutar el browser. Las rutas son de [`b216da6`](https://github.com/G-man3207/Hemoglobin/tree/b216da6bb78281429bf9d2bad4661cbb2fc4172c). Las que dicen `mac:` son de la rama [`mac`, `61199f0`](https://github.com/G-man3207/Hemoglobin/tree/61199f0f0d9fbdc9ffc72be7f08f1255b51d71f5). **[L]** leído en código, **[C]** citado, **[I]** inferido.

## Veredicto

**No sirve como motor para Bruma.** No tiene extensiones, su licencia es GPL-3, no tiene ventana en macOS y gasta más que Chrome con muchos sitios grandes. **Blood tampoco conviene hoy.**

**El port a macOS ya empezó.** La rama `mac` compila, encierra las páginas con Seatbelt y abre Wikipedia en macOS 15, en macOS 26 y en la imagen `xcode-27` de GitHub ([corrida](https://github.com/G-man3207/Hemoglobin/actions/runs/51972555223)) [C]. Funciona por comandos, sin ventana: `mac:ui/shell.blood:179` [L].

## 1. Procesos

- **Un proceso por documento.** Los marcos y workers de otros orígenes tienen el suyo. Los marcos del mismo origen dentro de una pestaña comparten uno, y también las pestañas que esa página abrió: `near.blood:22`, `near.blood:46` [L].
- **La página no toca el sistema.** Pide todo por mensajes, y el proceso principal aplica cookies, CORS y permisos [C, README]. El compilador le niega capacidades al motor: `engine/package.blood`, `caps: []` [L].
- **Sandbox en Linux:** 29 llamadas permitidas sin condiciones y ninguna memoria ejecutable, `sandbox.blood:24` y `:103` [L].
- **Casi nada se comparte entre pestañas.** Cada página recibe su copia de las fuentes, hasta 256 MB: `system_fonts.blood:63` [L].

## 2. Memoria

| Mecanismo | Valor por defecto | Dónde |
|---|---|---|
| Páginas anteriores en reposo | 3 por pestaña, 6 en total, 10 min | `resting.blood:6-8` |
| Las que piden `no-store` | 3 min, y mueren si cambia la sesión | `resting.blood:10`, `:74` |
| Límite por página | 8 GB de direcciones | `sandbox.blood:75` |
| Orden tras trabajar | Tras 100 ms de trabajo, cada 10 s como mínimo | `engine/page/near.blood:48-50`, `:500` |
| Código sin usar | Comprimido con zstd hasta la primera llamada | `engine/js/run.blood:254`, `:272` |
| Imágenes decodificadas | Sobre 64 MB suelta las lejanas a la vista | `engine/page/resources.blood:482-487` |
| Caché HTTP | 64 MB en memoria, 256 MB en disco | `net/cache.blood:32-35` |
| Caché de scripts (`caches`) | 512 MB por origen, 1 GB en memoria, 4 GB en disco | `caches.blood:38-40` |

Todo [L].

**«Reposo» no significa dormir pestañas de fondo.** Solo guarda la página que dejaste, para volver atrás. Las pestañas de fondo siguen vivas. Las únicas dormidas son las restauradas de la sesión anterior: `past.blood:115` [L].

**Lo que miden ellos en Linux** [C, [README](https://github.com/G-man3207/Hemoglobin/blob/b216da6bb78281429bf9d2bad4661cbb2fc4172c/README.md)]: una página usa 40 MB contra 335 de Chrome. Doce sitios de noticias usan **2,0 GB contra 1,5 de Chrome**.

**En macOS, según su propia CI** [C]. La misma sesión abre cinco direcciones en una pestaña:

| Sistema | Principal | Páginas | Total |
|---|---|---|---|
| macOS 15 | 13 MB | 166 + 11 MB | 191 MB |
| macOS 26 | 571 MB | 396 + 40 MB | 1.007 MB |
| Imagen `xcode-27` | 570 MB | 399 + 40 MB | 1.009 MB |

Es una corrida por sistema. En macOS 26, 539 MB del proceso principal son bloques grandes ya liberados que siguen ocupados (`MALLOC_LARGE (empty)`), aunque su código pide devolverlos.

## 3. CPU y energía

- **Sin JIT.** Interpreta el código con cachés de búsqueda. Speedometer 3.1 da 11,6 contra 23,8 de Chrome [C, README].
- **Sin GPU.** Dibuja todo en el procesador, incluido WebGL [C, README].
- **No dibuja pestañas ocultas:** `engine/page/frame.blood:134` [L].
- **Un service worker se cierra tras 30 s sin trabajo**, o a los 5 min si se pega: `service.blood:108-109` [L].

## 4. Extensiones

**No soporta WebExtensions, ni MV2 ni MV3** [C, README]. No encontré un plan público: el repo solo tiene tres pull requests, y ninguno trata de eso.

Tiene plugins propios: una carpeta con `page.js` y `main.js`, `plugin/plugins.blood:1-10`. El bloqueador de ejemplo trae 43 dominios. Para cada petición envía un mensaje a otro proceso y espera hasta 5 s: `plugin/plugins.blood:40`, `:111` [L]. No oculta espacios vacíos, y en privado no carga los plugins de la carpeta del usuario: `:49`.

## 5. ¿Se puede embeber?

- **No hay C ABI, crate ni API estable.** No hay ninguna función exportada a C [L].
- **GPL-3.** Si Bruma enlaza o copia su código, lo que distribuya debe ir bajo GPL-3.
- **No hay binario para macOS.** Tampoco había releases publicados al leerlo, así que su línea de instalación fallaba.

**Qué falta para macOS:**

| Parte | Estado |
|---|---|
| `sandbox.blood` | Hecho en la rama: Seatbelt niega todo, y un hilo cierra la página si muere el browser, `mac:seatbelt.blood:39`, `:87` |
| `net/` | Funciona. No necesitó cambios propios y carga sitios HTTPS |
| Fuentes, emoji, memoria compartida | Hecho en la rama |
| `window/` | Falta entero. Son 7.024 líneas de X11 y Wayland, con sus pruebas. Hay que hacer ventana, teclado, IME, portapapeles y arrastre en AppKit |
| `sound/` | Falta. 456 líneas que hablan con PulseAudio |
| `access/` | Falta. 1.923 líneas para AT-SPI; en macOS es otra API |
| Avisos, app firmada, actualizaciones | Falta. `release.yml` solo arma Linux |

**¿Es realista?** Técnicamente sí: lo difícil de portar, el sandbox y la red, ya anda. La librería `ui` de Blood resuelve la suya con unos 600 KB de Objective-C (`shell_mac.m`, `metal_mac.m`) [C]. Aun terminado, le faltaría lo que Bruma más necesita: extensiones y bajo consumo con muchos sitios.

## 6. Seguridad y mantenimiento

- **Tres días de vida:** 2.583 commits del 24 al 26-12-2026, casi todos de una persona, y unas 323.000 líneas [L].
- **Ellos mismos avisan:** nadie auditó su seguridad y piden no usarlo para el banco [C, README].
- **Una persona responde** los reportes y solo corrige `main` [C, `SECURITY.md`]. No hay avisos publicados.

## 7. Qué le falta de lo que Bruma necesita

- **No tiene, según su README** [C]: contraseñas, autollenado, corrector, WebRTC, cámara, micrófono, EME, segunda ventana, HTTP/3.
- **No encontré** passkeys ni inspector [L].
- **Tiene:** descargas, impresión y PDF. Ventana, IME y accesibilidad, solo en Linux.

## 8. Qué puede extraer Bruma

La GPL-3 permite tomar **la idea, no el código**. Busqué cada una en `crates/` y no está. Consulté en este Mac (26.6.2) si existen los métodos de WebKit, sin abrir páginas.

1. **Soltar antes las páginas anteriores pesadas.** *Esfuerzo bajo.*
   - Hemoglobin pone topes por cantidad y por tiempo. Bruma solo usa el reloj de 5 min: `bruma-core/src/tabs/memory.rs:3`.
   - Cómo: `usage::engine()` ya lista los procesos sin pestaña. Si suman más de unos 200 MB, llamar a `_clearBackForwardCache` a los 30 s. Respetar `Left::since`, que protege texto y formularios.
   - Ahorro inferido: hasta 429 MB durante esos minutos, el caso que Bruma midió. El costo es que «Atrás» recarga.

2. **Suspender las pestañas que no se pueden dormir.** *Esfuerzo medio, requiere prototipo.*
   - Es su `.Sleep`: el proceso queda, nada corre y vuelve al instante. `engine/page/near.blood:449`.
   - Cómo: `_suspendPage:` y `_resumePage:`, que existen en este Mac. Suspende la página [como en el historial](https://github.com/WebKit/WebKit/blob/55c85b6b4c38d3efaafd44f5920abad5a3044f7b/Source/WebKit/WebProcess/WebPage/WebPage.cpp#L5481) [L]. No es la política `suspend` que Bruma probó sin éxito.
   - Sirve para las que quedan despiertas por texto sin enviar o por no poder volver. Nunca para llamadas, audio, descargas ni ventanas de inicio de sesión.
   - Ahorro: CPU, no memoria. Es conjetura. Riesgos: corta los guardados automáticos y conexiones, y es API privada.

3. **Dormir según el peso.** *Esfuerzo bajo.*
   - Adaptación mía: Hemoglobin limita por bytes sus imágenes, no sus pestañas.
   - Cómo: una pestaña de fondo sobre unos 500 MB duerme al minuto y no a los 5. Bruma ya sabe leer esa memoria.
   - Ahorro: conjetura, depende de los sitios.

4. **Probar el presupuesto en más de un macOS.** *Esfuerzo bajo.*
   - Su CI usa tres sistemas y mostró 191 contra 1.007 MB. La de Bruma usa solo `macos-26`.
   - Cómo: agregar la imagen `xcode-27` a `bench/gate.mjs`.
   - Ahorro: ninguno directo. Evita una regresión que hoy no verías.

5. **Medir los bloques grandes vacíos.** *Esfuerzo bajo.*
   - Cómo: `vmmap -summary` tras instalar una extensión o importar marcadores. Si aparece `MALLOC_LARGE (empty)`, usar `mmap` o un proceso aparte.
   - Ahorro: conjetura, con techo bajo, porque Bruma ocupa cerca de 30 MB.

6. **Encerrar el proceso que lee listas ajenas.** *Esfuerzo medio.*
   - `bruma --update-lists` baja y procesa texto de terceros sin sandbox: `bruma/src/sites/blocker.rs:207`.
   - Cómo: un perfil Seatbelt propio con red y escritura solo en su carpeta.
   - Ahorro: ninguno. Mejora la seguridad.

7. **Compartir una pestaña con un agente.** *Esfuerzo alto.*
   - Tú autorizas una pestaña en un sitio, el agente recibe texto corto y solo los cambios, y un botón lo echa: `agent/joins.blood`.
   - Cómo: Bruma ya tiene `automation`, pero solo para pruebas. Faltarían el permiso y MCP.
   - Ahorro: ninguno. Es una función.

**Descartadas:**
- **Bloquear con un proceso por petición:** más lento que las reglas de WebKit.
- **Interfaz hecha en HTML:** Bruma estima 27 MB extra.
- **Proceso de repuesto:** WebKit ya lo hace y Bruma ya lo midió.
- **Soltar imágenes, comprimir código:** viven dentro del motor.
- **Expulsar páginas `no-store` al cerrar sesión:** WebKit no guarda esas páginas en HTTPS.

**Corrección para el informe de la fase 1:** dice que WebKit guarda dos páginas anteriores *por pestaña*. En su código el tope es [por grupo de procesos](https://github.com/WebKit/WebKit/blob/55c85b6b4c38d3efaafd44f5920abad5a3044f7b/Source/WebKit/UIProcess/WebBackForwardCache.cpp#L89) [L], y en este Mac vale 2.

## 9. Blood como lenguaje para Bruma

**Sigue siendo no.** El informe midió 0.0.22, y 0.0.23 salió el 25-12-2026.

| Tema | Hoy |
|---|---|
| Madurez | «Early pre-alpha», sin compatibilidad antes de 1.0 [[C](https://github.com/anomalyco/blood/blob/f3fc22cb0beab5bef698feaf274a7d472deb61af/README.md)]. Cinco versiones en tres días |
| Errores abiertos | 2.142 issues; 10 son de código mal compilado y 11 de máxima prioridad |
| Garantías | El verificador de memoria [aún acepta programas inseguros](https://github.com/anomalyco/blood/blob/f3fc22cb0beab5bef698feaf274a7d472deb61af/.github/SECURITY.md). Hay al menos tres avisos de gravedad alta |
| Objective-C | Tiene paquete `objc`, con bloques y referencias seguras. No vi un camino seguro para `alloc` + `init`, la falla que encontró la fase 1. No repetí la prueba |
| Proyectos que usan `objc` | `blood check` los rechaza, [#417](https://github.com/anomalyco/blood/issues/417) abierto |
| C y Rust | Exporta funciones C y librerías. Falta la guía para Rust, [#4567](https://github.com/anomalyco/blood/issues/4567), y la librería estática falla si una dependencia usa frameworks de macOS, [#6737](https://github.com/anomalyco/blood/issues/6737) |

**Lo nuevo a favor:** Hemoglobin prueba que Blood aguanta un proyecto grande y que compila para macOS.

**Lo que no cambia:** la fase 1 midió 21,3 MB en Blood y 21,2 en Rust. Cambiar de lenguaje no ahorra memoria, obliga a reescribir unas 50.000 líneas y deja fuera `adblock-rust` y `objc2`.

## Límites

- No ejecuté nada de Hemoglobin. Sus cifras son suyas, y las de macOS salen de una corrida por sistema.
- Las ideas no están probadas en Bruma. Los umbrales de 200 MB, 30 s y 500 MB son puntos de partida míos.
