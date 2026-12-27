# Bruma: informe de la fase 1

24 de diciembre de 2026, con lo agregado el 25. Equipo de prueba: Apple M5, 32 GB, macOS 26.6.2.

Cada afirmación lleva su origen: **[M]** medido aquí, **[C]** citado de una fuente, **[I]** inferido por mí.
Los scripts y resultados están en [`research/`](../research/README.md).

## 1. Veredicto

**La idea es viable sobre el WebKit que ya trae macOS.** Un shell mínimo con 10 pestañas usa 317 MB. Chrome usa 769 MB con las mismas páginas [M].

| Decisión | Recomendación | Qué me haría cambiarla |
|---|---|---|
| Motor | WebKit del sistema (`WKWebView`). Confirmado contra cinco motores en [`motores.md`](motores.md) | Que un sitio intocable falle en WebKit sin arreglo, o que Linux o Windows pasen a ser requisito |
| Lenguaje | Rust | Que Blood permita crear objetos de macOS de forma segura y salga de pre-alpha |
| Anuncios | Listas convertidas a reglas de WebKit con `adblock-rust` | Que las reglas de WebKit dejen de alcanzar. Para YouTube ya no alcanzan, y Bruma agrega un script propio, sección 2.14 |
| Extensiones | `WKWebExtension`, con una lista de extensiones probadas | Que una extensión intocable dependa de una API que WebKit no tiene |
| Pestañas inactivas | Descartarlas, no solo congelarlas | Que perder el estado de JavaScript moleste en el uso diario |

El lenguaje no decide el consumo: Swift, Rust y Blood empatan [M]. Lo deciden el motor, las extensiones y cuántas pestañas siguen vivas.

## 2. Evidencia

### 2.1 Memoria por motor [M]

Diez aplicaciones web fijas de [Speedometer](https://github.com/WebKit/Speedometer), cada pestaña en su propio sitio local. Se suman todos los procesos con el contador del kernel (`phys_footprint`). Mediana y rango de 3 rondas.

| Browser | 1 pestaña | 10 pestañas | 30 pestañas | Cada pestaña extra |
|---|---|---|---|---|
| **WebKit** (shell mínimo) | 101 MB (101-102) | 317 MB (310-334) | 875 MB (815-926) | 27 MB |
| Servo 0.9.0 (`servoshell`) | 448 MB (444-452) | 730 MB (727-753) | 1303 MB (1298-1316) | 29 MB |
| Brave (Chromium 159) | 318 MB (317-320) | 692 MB (671-719) | 1364 MB (1355-1392) | 36 MB |
| Chrome 150 | 421 MB (420-428) | 769 MB (761-776) | 1698 MB (1692-1820) | 44 MB |
| CEF 156 (`cefclient`) | 496 MB (470-506) | 925 MB (904-955) | 1937 MB (1882-1937) | 50 MB |

- La comparación más justa es WebKit contra CEF, porque ambos son shells sin funciones de browser: **317 contra 925 MB**.
- Chrome y Brave son productos completos. Bruma va a pesar más que este shell cuando tenga interfaz.

**Sitios reales [M].** Seis portadas públicas, sin sesión: The Guardian, CNN, Emol, La Tercera, The Verge y Wikipedia. Cambian en cada carga, así que sirven como control y no como benchmark.

| | Memoria | CPU en reposo |
|---|---|---|
| **WebKit con bloqueo de anuncios** | 768 MB (750-813) | 1,5% |
| WebKit sin bloqueo | 978 MB (943-1010) | 1,9% |
| Chrome, sin bloqueo | 1853 MB (1782-1978) | 6,1% |

La ventaja se mantiene con sitios reales, y bloquear anuncios ahorra otro 21%.

### 2.2 Interop: ¿los sitios se ven como en Chrome y Safari? [M]

Resultados por archivo de [Web Platform Tests](https://web-platform-tests.org/), todos en la misma revisión (`378208ebc4`, 18-12-2026). Son 128.920 archivos que corrieron los cinco motores.

| Motor | Archivos que pasan completos | Del núcleo que Chrome y Safari pasan ambos |
|---|---|---|
| Chrome 162 | 93,5% | 100% |
| Firefox 164 | 85,7% | 96,5% |
| Safari 259 preview | 84,8% | 100% |
| Ladybird | 82,7% | 94,0% |
| Servo 0.9.0 | 72,2% | 83,6% |

- Con WebKit, **Bruma se comporta como Safari por definición** y pasa el 88,6% de lo que pasa Chrome.
- Lo que Chrome pasa y Safari no se concentra en `css-gaps`, WebNN, saltos de página en CSS, CSS Grid y partes de HTML.
- Servo falla 1 de cada 6 archivos del núcleo común. No sirve todavía para uso diario [I].

### 2.3 Lenguaje [M]

La misma ventana con un `WKWebView`, 7 repeticiones.

| | Memoria del shell | Inicio a primera petición | Binario | Resultado |
|---|---|---|---|---|
| Swift | 21,8 MB | 222 ms | 53 KB | Sin problemas |
| Rust | 21,2 MB | 214 ms | 296 KB | Sin problemas |
| Blood 0.0.22 | 21,3 MB | 216 ms | 165 KB | Funciona, con una salida insegura |

**Dónde se queda corto Blood:**
- Sus tipos seguros no permiten crear una ventana o un `WKWebView`. `blood check` aprueba el programa y `blood build` lo rechaza (`LinearAtExit`). Tuve que usar referencias sin control de memoria, justo lo que el lenguaje promete evitar.
- Su README lo declara pre-alpha y sin compatibilidad antes de la 1.0 [[C](https://github.com/anomalyco/blood)]. Publicó 4 versiones en 3 días.
- Su verificador de memoria [aún acepta algunos programas inseguros](https://github.com/anomalyco/blood/blob/HEAD/.github/SECURITY.md) [C].

**Por qué Rust:** desde Rust cargué uBlock Origin Lite y Dark Reader, y ambas actuaron sobre la página [M]. Además, `adblock-rust` ya es una librería de Rust. Swift rinde igual, pero sumaría un segundo lenguaje para el bloqueo.

### 2.4 Extensiones de Chrome sobre WebKit [M]

**En Bruma, las cuatro de la alfa funcionan en uso real** (etapa 4, paquetes oficiales para Chrome):

| Extensión | Versión | Qué se comprobó |
|---|---|---|
| uBlock Origin Lite | 2026.1223.54 | Bloquea clarity.ms y cambia `analytics.js` por una copia inofensiva, como en Chrome |
| Dark Reader | 4.9.138 | Oscurece example.com |
| SponsorBlock | 6.1.7 | En un video real de YouTube salta del segundo 37,8 al 61,6 |
| Bitwarden | 2026.11.2 | Inicia sesión, se bloquea, se desbloquea en 264-277 ms y llena un formulario |

Comando: `node bench/extensions.mjs <paquetes> <cuenta de prueba>`, dos corridas completas seguidas. La cuenta es inventada y su servidor es un Vaultwarden local. No probé una cuenta real de bitwarden.com.

WebKit difiere de Chrome en puntos que rompían estas extensiones. Bruma los corrige para todas:

- **Un WebSocket en un service worker deja pegado a WebKit.** Bruma lo hace fallar de inmediato. Bitwarden sigue sincronizando, pero sin avisos al instante.
- **WebKit ignora `requestDomains` junto a `regexFilter`.** Una regla para un solo sitio actuaría en todos. Bruma la adapta o la descarta.
- **Los desvíos de red piden un permiso que Chrome no exige.** Sin él, uBlock Origin Lite no puede poner sus copias inofensivas.
- **WebKit avisa «recién instalada» en cada reinicio de la extensión.** Bitwarden abriría su página de bienvenida cada vez que se bloquea.
- **Consultar un permiso desconocido lanza un error.** Chrome responde que no.
- **Faltan `Symbol.dispose` y `chrome.scripting.ExecutionWorld`**, y leer `getViews` en un worker cierra WebKit.

**Memoria: gastan mucho mientras las usas y poco después.** Con las cuatro recién usadas, Bruma completo ocupa 656 MB (654-660). Cuando todas descansan baja a 127 MB (126-128). Sin extensiones son 81 MB (77-82).

| Extensión | Recién usada | Descansa a los |
|---|---|---|
| uBlock Origin Lite | 25 MB (24-25) | 24 s |
| Dark Reader | 50 MB (50-56) | 27 s |
| SponsorBlock | 58 MB (58-59) | 149 s |
| Bitwarden, sin cuenta | 283 MB (280-283) | 29 s |

Comando: `node bench/extensions-memory.mjs <paquetes>`, 3 repeticiones, mediana y rango, con example.com abierta. Con la sesión iniciada, Bitwarden llegó a 396-419 MB en 2 corridas de `extensions.mjs`.

- **Al descansar, WebKit cierra el proceso de la extensión.** Lo hace tras unos 30 s sin uso. Si queda una conexión abierta o una respuesta pendiente, espera hasta 2 minutos [C, código de WebKit]. Eso explica el tiempo de SponsorBlock [I].
- **Dark Reader y Bitwarden despiertan cada minuto, por unos 30 s.** Lo medí en 160 s, juntas y por separado, y vuelven con unos 35 y 127 MB. Lo piden ellas: Dark Reader crea una alarma de 1 minuto y Bitwarden revisa cada minuto si debe bloquearse [C, código de sus paquetes].
- **Abrir Bruma con las cuatro instaladas cuesta por un momento.** Usó 493 MB a los 10 s y 167 MB cuando descansaron, en una sola corrida.

**Límites conocidos.** Faltan los atajos de teclado de las extensiones y sus opciones en el menú del botón. uBlock Origin Lite no muestra su página de aviso en sitios peligrosos, y su versión para Safari también la trae apagada [C]. Una extensión de un `.zip` o de una carpeta no lleva firma, así que nadie comprueba quién la hizo.

**Doce extensiones más, probadas el 25-12-2026** con sus paquetes oficiales:

| Extensión | Versión | Resultado |
|---|---|---|
| Vimium | 2.4.2 | Sí |
| Refined GitHub | 26.12.12 | Sí |
| OneTab | 2.24 | Sí, sin los grupos |
| JSONVue | 0.2.3 | Sí |
| I still don't care about cookies | 1.1.9 | Sí |
| Google Translate | 2.0.18 | En parte |
| Proton Pass | 1.46.0 | Llega al inicio de sesión. No probé una cuenta |
| Return YouTube Dislike | 4.1.7 | No muestra el número |
| Stylus | 2.4.18 | No |
| Violentmonkey | 2.50.0 | Abre, pero no ejecuta scripts |
| Tampermonkey | 5.5.1 | No arranca |
| uBlock Origin clásico | 1.78.2 | No bloquea |

Bruma agrega `chrome.notifications` y `chrome.offscreen`, que WebKit no tiene. Las notificaciones se probaron hasta el pedido a macOS. Nadie vio una en la pantalla todavía. La API que más extensiones abriría ahora es `chrome.userScripts`.

La tabla que sigue es la exploración de la fase 1, con un prototipo. Usó paquetes oficiales sin modificar, con todos los permisos concedidos. Una extensión de control propia confirmó que la prueba detecta inyección y bloqueo.

| Extensión | ¿Funciona? | Comprobado | API de Chrome presentes | Memoria extra a los 9 s / 75 s |
|---|---|---|---|---|
| uBlock Origin Lite | Sí | Bloqueó Google Analytics | 27 de 34 | +114 / +22 MB |
| Dark Reader | Sí | Oscureció la página | 40 de 41 | +23 / +33 MB |
| Bitwarden | Abre | Llega a la pantalla de inicio de sesión | 67 de 82 | +200 / +223 MB |
| SponsorBlock | Abre | Solo su ventana, no probada en YouTube | 23 de 27 | +6 / +1 MB |
| Violentmonkey | **No** | Su proceso de fondo no arranca: falta `notifications` | 22 de 31 | |
| uBlock Origin (MV2) | **No** | Carga, pero no bloqueó | 32 de 38 | |

- **Bitwarden necesita un ajuste nuestro:** sin `Version/26.6 Safari/605.1.15` en el user agent, no reconoce el browser y se cae.
- **Las API que más faltaban:** `notifications`, `offscreen`, `sidePanel`, `userScripts`, `downloads` y `storage.managed`. Las dos primeras ya están en Bruma.
- **Poner sustitutos vacíos no alcanzó** para Violentmonkey: falló después, al consultar el permiso `downloads`.
- **Una extensión puede pesar más que muchas pestañas.** Bitwarden equivale a unas 8.

Las cifras a 9 s son la mediana de 3 rondas; las de 75 s, una sola.

### 2.5 Bloqueo de anuncios [M]

**Corregido en la etapa 2.** La primera versión de este informe daba 99,0% de coincidencia y 3 MB de memoria. Las dos cifras describían un prototipo con defectos que ya no están.

| Medida | Resultado |
|---|---|
| Filtros convertidos | 141.380 de 142.069 (99,5%) |
| Coincidencia con el motor de Brave | **100%** de 3.497 peticiones reales, en 119 páginas grabadas |
| La misma prueba sin EasyPrivacy, como control | 83,1% |
| Memoria que agrega a una página abierta | 0,9 MB de mediana (0,5-1,4), 5 pares de apps con y sin listas |
| Motor de Brave dentro de la app, como alternativa | 40 MB |
| Espacio en disco de las reglas compiladas, con dos listas | 53 MB |

Comando: `node bench/blocking.mjs`. Visita cada página dentro de Bruma, con y sin listas. Da lo mismo con las listas del 10-11-2026 y con las del 24-12-2026.

**Qué estaba mal:**
- **Excepciones perdidas.** WebKit aplica una excepción solo dentro de su propia lista. Al partir las reglas en tres listas, las excepciones quedaban en la última. Ahora van en todas. La coincidencia subió de 99,03% a 99,40%.
- **Separadores mal convertidos.** `adblock-rust` 0.14 trata como texto el `^` que va en medio de un filtro, y unos 390 filtros no servían. Bruma lo corrige al convertir. La coincidencia subió a 100%.
- **Memoria mal medida.** Convertir las listas dentro de la app deja hasta 140 MB ocupados, y compilarlas otros 27 MB. Bruma lo hace en un proceso aparte que termina.

La prueba compara peticiones de red. No mide si quedan espacios vacíos en la página ni los anuncios dentro de videos. Los de YouTube están en la sección 2.14.

**Se sumó EasyList Spanish el 24-12-2026.** Con las dos listas originales quedaba en `emol.com` un anuncio que sirve el propio sitio, y con la tercera desaparece. La coincidencia sigue en 100% de 3.497 peticiones. En disco ocupa 55 MB.

### 2.6 Pestañas inactivas [M]

- **30 pestañas con 20 descartadas usan 307 MB** (dos rondas: 305 y 308). Todas vivas usan 875 MB.
- **Descartar 11 pestañas bajó de 367 a 64 MB.**
- **Volver tardó 86 ms** de mediana (58-140), con páginas locales. En internet será más.
- **Se conservó:** el texto escrito en un campo simple, el scroll y la dirección.
- **Se perdió:** todo el estado de JavaScript. Un editor o un chat vuelve a cargar.
- **Que congelar no aporta quedó sin probar.** La política `suspend` de WebKit gastó lo mismo que la normal, cerca de 10% de CPU con 10 pestañas ocupadas. Pero se leyó a los 14 segundos y WebKit espera 8 minutos antes de detener una pestaña, así que quizá no había actuado [I]. Con otra palanca, que baja esa espera a 20 segundos, la CPU llega a 0% [M]. Está en [`motores.md`](motores.md).

**Etapa 3, ya en la app:**
- **Un formulario enviado se podía enviar dos veces.** WebKit lo repite al recuperar o recargar esa página, y Bruma lo permitía. Ahora esa pestaña no se duerme, y Bruma pregunta antes de reenviar.
- **El texto sin enviar mantiene despierta la pestaña**, también dentro de marcos de otro sitio y en editores. Las búsquedas no cuentan.
- **Un editor con contenido queda despierto después de cualquier cambio**, aunque el sitio ya lo haya guardado, porque Bruma no puede saberlo.

**Corregido en la etapa 5.** Una pestaña con un video que nadie había puesto a andar no se dormía nunca, porque WebKit responde que ese video está sonando. También respondía que no sonaba nada cuando el audio no estaba dentro del documento. Ahora Bruma pregunta de otra forma, que acertó en los dos casos.

**Desde el 25-12-2026 solo queda despierta la pestaña que estás viendo.** Antes quedaban 10. Las demás duermen tras 5 minutos sin uso.

| Medida | Antes | Después | Comando |
|---|---|---|---|
| 15 pestañas, 14 dormidas, todos los procesos | 340 MB (332-340) | 95 MB (92-95) | `TABS=15 IDLE=3000 node bench/pairs.mjs`, 2 pares |
| Páginas anteriores de una pestaña que pasó por 5 sitios reales, todos los procesos | 583 MB, 1 corrida | 119 y 132 MB, 2 corridas | `IDLE=9000 node research/memory/back.mjs` |
| Proceso de Bruma, 1 pestaña | 29,0 MB (29,0-29,0) | 26,0 MB (26,0-26,0) | `node research/memory/appmem.mjs 5 1 row`, por turnos |

- **WebKit conserva páginas anteriores con sus procesos.** Son hasta dos por grupo de procesos, no por pestaña como decía aquí [L]. De esos 583 MB, 429 eran de páginas que ya no se veían. Bruma las suelta con el mismo tiempo con que duerme pestañas. Se quedan las que tienen texto escrito o responden a un formulario.
- **El buscador y tres paneles se crean cuando los usas.** Eso explica los 3 MB de la última fila.
- **Una pestaña en llamada no se duerme.** Se comprobó con la cámara y el micrófono simulados de WebKit. La pantalla completa también la mantiene despierta, visto una vez a mano. La señal real de poca memoria de macOS sigue sin probarse, porque pide permisos de administrador.

**Lo que probé y descarté:**

| Idea | Resultado |
|---|---|
| Devolver a macOS la memoria libre con `malloc_zone_pressure_relief` | 30,0 MB con y sin ella, 15 pestañas, 3 repeticiones |
| Quitar el proceso que WebKit deja listo para el sitio siguiente | Ahorra 7 MB y cada sitio nuevo tarda 79 ms (37-87) en vez de 31 (18-81), 20 repeticiones |
| Soltar las ventanas de configuración, historial y otras al cerrarlas | 42 MB soltándolas y 39,7 conservándolas, 2 corridas |
| Refrescar menos la ventana por las pestañas de fondo | El techo de la ganancia son 50 ms de procesador (50-90) al cargar 12 páginas, 3 repeticiones |

### 2.7 Video protegido y plataforma [M]

Un `WKWebView` ofrece FairPlay, H.264, VP9, AV1, WebGPU y service workers. **No ofrece Widevine ni notificaciones push.** No probé reproducción real en Netflix u otros.

### 2.8 Uso diario, etapa 5 [M]

| Medida | Resultado |
|---|---|
| Buscar en un historial de 100.000 páginas | 9 a 15 ms según la búsqueda, 21 repeticiones de cada una |
| Sugerir mientras escribes, mismo historial | 11 a 16 ms |
| Anotar una visita | 0,02 ms (0,02-2,83) |
| Borrar las 100.000 | 432 ms, una vez |
| Memoria de Bruma al bajar un archivo de 500 MB | De 27,9 a 28,6 MB, una vez |

Comando del historial: `cargo run --release --example history -- <carpeta nueva> 100000`.

**Dos fallas de WebKit con las extensiones, sin corregir:**
- **Las reglas de red llegan tarde.** En 1 de 8 inicios normales, la primera página cargó sin las reglas de red de la extensión. El bloqueo propio de Bruma no tiene ese retraso.
- **Un mensaje se puede perder.** Si abres el menú de una extensión en el instante en que arranca, su primer mensaje puede quedar sin respuesta. Pasó en 2 de 72 intentos, con el equipo cargado. Bruma no lo repite, porque la extensión podría hacer dos veces lo mismo.

### 2.9 Ajustes por sitio [M]

Los comandos son `node --test tests/sites.test.mjs` y una visita a cada sitio con la app, el 25-12-2026, en macOS 26.6.2.

- **Ningún sitio rechazó a Bruma.** De 39 sitios probados, en 41 direcciones, ninguno mostró un rechazo ni un aviso por el browser. Son 28 apps web, como WhatsApp Web, Slack, Teams, Meet, Figma y Netflix, y 11 sitios de uso en Chile, como los bancos y el SII. Se juzgó por el texto de cada página, y por una captura en algunas. Solo se probaron páginas públicas, así que lo que aparece después de iniciar sesión no está probado. Por eso el registro de quirks va vacío.
- **WebKit ya trae ajustes propios.** A `teams.live.com` le dice que es Chrome sin que Bruma haga nada.
- **Presentarse como Chrome puede empeorar un sitio.** Mercado Libre pidió verificar la cuenta cuando Bruma dijo ser Chrome, y no la pidió como Bruma. Por eso es un ajuste por sitio y no uno general.
- **El cambio vale desde la primera petición.** WebKit toma el user agent mientras se decide la navegación. En una redirección entre sitios conserva el anterior, así que Bruma la empieza de nuevo, hasta 20 veces.
- **Dos casos no se pueden corregir.** Un formulario que otro sitio redirige, y una redirección al recargar o al volver atrás, mandan el user agent anterior en su primera petición.

### 2.10 Consumo por pestaña [M]

- **El total coincide con el medidor externo.** La diferencia con `build/memtree` tiene una mediana de 0,12% (0,09 a 0,14%) en 5 lecturas.
- **Mirar cuesta poco.** El proceso de Bruma usa entre 0,13 y 0,41% de un núcleo con la ventana a la vista, y entre 0,03 y 0,25% con ella cerrada.
- **Apareció una fuga y se corrigió.** Las pestañas que se abrían junto con Bruma conservaban su proceso hasta salir, aunque se durmieran o se cerraran.

### 2.11 Modo lectura [M]

Usa [Readability](https://github.com/mozilla/readability) 0.6.0 de Mozilla. En 33 artículos reales le falta el 2,2% del texto y le sobra el 5,7%. El extractor de Emblem, con los mismos artículos, deja fuera el 19,4% y le sobra el 12,5%. El detalle está en [`research/results/reader.md`](../research/results/reader.md).

Mostrar el artículo suma un proceso de 30 a 65 MB mientras lees. El total depende del sitio, con una corrida en cada uno: The Guardian bajó de 236 a 191 MB, Wikipedia pasó de 196 a 209 y Xataka de 575 a 610.

### 2.12 Reconocer a Bruma, con FingerprintJS 5.3.0 [M]

- **Una pestaña normal se ve igual que un `WKWebView` sin nada.** Las 42 señales dan el mismo identificador, y no hay nombres de más en `window`, `navigator` ni `document`. No comparé con Safari, para no usar tu perfil.
- **Una pestaña privada daba el mismo identificador que una normal.** Ahora cambian audio, canvas, tamaño y marco de la pantalla, y dos privadas del mismo sitio difieren entre sí. Es el ruido que WebKit ya trae para las ventanas privadas de Safari.

Comando: `node research/fingerprint/compare.mjs <paquete de npm> <plain>`.

### 2.13 La tira de pestañas con GPUI [M]

| Cómo se dibuja | Memoria del proceso |
|---|---|
| Sin GPUI | 20 MB (20-21) |
| GPUI con Metal, su forma normal | 31 MB (30-32) |
| GPUI con el pintor propio en la CPU | 23 MB (22-23) |
| GPUI con Metal, animando | 69 MB (68-70) |
| GPUI con el pintor propio, animando | 22 MB (22-24) |

Son prototipos con la misma tira, 5 repeticiones. **Bruma usa GPUI solo para la tira de pestañas y con un pintor propio en la CPU.** AppKit conserva la ventana, los menús, el teclado y VoiceOver. Pasar toda la ventana a GPUI costaba más: 53 MB (52-54) contra 29 (28-29) de AppKit, con una página abierta.

### 2.14 Páginas propias, YouTube y revisión, 25-12-2026 [M]

**El consumo casi no cambió con las funciones nuevas.** Una pestaña mide 2,3 MB más, menos que la diferencia que da el estado del equipo. Comando: `node bench/gate.mjs`, versión final, macOS 26.6.2. Mediana y rango.

| Medida | Antes, `6c65534` | Ahora | Repeticiones | Límite |
|---|---|---|---|---|
| Inicio | 231 ms | 236,8 ms (228,7-240,0) | 10 | 400 |
| Una pestaña | 142,3 MB | 144,6 MB (143,7-145,6) | 5 | 150 |
| Lo que agrega el bloqueo | sin comparar | 2,5 MB (0,6-2,8) | 5 | 10 |
| 10 pestañas | 353,8 MB | 355,4 MB (354,2-372,6) | 5 | 400 |
| Procesador en reposo | 0,02% | 0,02% (0-0,02) | 5 | 1% |
| 15 pestañas dormidas | sin comparar | 102,8 MB (102,4-121,1) | 3 | 200 |
| 30 pestañas | sin comparar | 124,4 MB (124,2-144,6) | 3 | 200 |
| Volver a una dormida | sin comparar | 126 ms (59,5-203,6) | 15 | 300 |

La pestaña del límite es una página web. La pestaña nueva, el historial, las descargas y las extensiones son vistas nativas, sin HTML.

**Los anuncios de YouTube**, sin cuenta y con la red real:

| Medida | Antes | Después |
|---|---|---|
| Cargas con anuncio | 6 de 6 | 0 de 30 |
| El video empieza | A los 16 s o después de 22 s | Entre 2,2 y 6,8 s |

Con una versión casi final repetí 4 videos: ninguno mostró anuncios y empezaron entre 1,3 y 1,7 s.

**Las imágenes de Google no cargaban por un error del bloqueo.** `adblock-rust` borra el separador final de una regla, así que la que bloquea `google.com/log` también bloqueaba `google.com/logos/`. Bruma ahora lo conserva. En una búsqueda se vieron las 13 que estaban en pantalla. En Google Imágenes el script contó 1 vacía de 22, y en la captura no se ve ninguna. Una corrida de cada una.

**Tres revisiones independientes** leyeron los cambios y encontraron 18 fallas. Corregí 14, con una prueba o repitiendo el script de quien la encontró. Dos que se midieron:

| Falla | Antes | Después |
|---|---|---|
| Borrar los datos de un sitio recién cargado dejaba algo | 270 de 300 | 0 de 300 |
| Una dirección se perdía si la anterior fallaba en ese momento | 10 de 1000 | 0 de 1500 |

**Lo que quedó pendiente ya está corregido.** Cada falla se provocó primero en la versión anterior:

| Falla | Antes | Después |
|---|---|---|
| YouTube se detenía si el video sin anuncios tardaba | 10,8 s | La página sigue y el video cambia cuando llega |
| Una lista maliciosa ponía lento YouTube | Más de 40 s | 0,7 s, con las mismas 27 reglas de uBlock Origin |
| Traer marcadores dos veces mezclaba carpetas con el mismo nombre | Se mezclaban | Quedan separadas |
| Carpetas de marcadores muy profundas | Fallaban desde unos 60 niveles | Se leen hasta unos 500 |
| Iconos fijos de Arc | No venían | Van a la barra de marcadores |
| Un archivo de marcadores de Chrome roto junto a uno bueno | Sin aviso | Bruma dice que falta una parte |
| Datos de una extensión quitada dentro de los archivos de WebKit | Quedaban, también al abrir otra vez | Nada, a los 0,3 s |
| Panel de extensiones pedido justo al instalar una | No se abría en 30 de 30 | Se abre en 30 de 30 |
| Primer mensaje de una extensión recién instalada a su proceso de fondo | Se perdía en 4 de 4 | Llega en 4 de 4 |

**Quedan estos límites:**
- Una regla futura de uBlock Origin con una forma muy distinta a las de hoy quedaría fuera.
- Si Bruma se cierra en los 0,3 s después de quitar una extensión, sus datos pueden quedar en el disco.
- Un mensaje que una extensión recién instalada manda desde una página en su primer momento todavía puede perderse. Es de WebKit.
- El formato de los iconos fijos de Arc se leyó en el código de otros programas. No se probó con un archivo real de Arc.

## 3. Arquitectura propuesta

```
┌──────────────── Bruma (Rust) ────────────────┐
│ Ventana y barra (AppKit), pestañas (GPUI)    │
│ Gestor de memoria: qué descartar y cuándo    │
│ Bloqueo: adblock-rust convierte las listas   │
│ Extensiones: permisos, catálogo, API extra   │
│ Quirks: user agent y ajustes por dominio     │
└───────────────────┬──────────────────────────┘
                    │ API pública de WebKit
┌───────────────────┴──────────────────────────┐
│ WebKit de macOS: red, GPU y un proceso       │
│ de contenido por pestaña                     │
└──────────────────────────────────────────────┘
```

- **Casi solo API pública.** WebKit se actualiza con macOS, así que los parches de seguridad del motor no dependen de Bruma [I]. Las excepciones están en la tabla de abajo.
- **La interfaz es nativa, y GPUI dibuja la tira de pestañas.** Una interfaz hecha en HTML sumaría otro proceso de contenido, unos 27 MB [I]. Una ventana entera de GPUI 0.3.0 con una página ocupa 72,5 MB (72,1 a 114,8) y la de AppKit 28,5 MB (28,4 a 29,3), con 5 repeticiones cada una [M]. Por eso GPUI entra solo donde aporta y sin la GPU. Los números están en la sección 2.13 y las pruebas en `research/ui`.
- **El gestor de memoria es el núcleo del producto.** Duerme las pestañas que no usas, y más cuando macOS se queda sin memoria. Nunca toca las que tienen audio, cámara, texto sin enviar, el inspector abierto o la respuesta a un formulario. Una descarga sigue aunque su pestaña se duerma o se cierre.
- **Las extensiones muestran su costo.** El usuario debe ver cuánta memoria usa cada una.

**Nombres privados de WebKit en uso.** Ninguna API pública hace lo mismo. Con ellos la app no puede entrar a la Mac App Store [I].

| Para qué | Nombre | Si Apple lo quita |
|---|---|---|
| Memoria de cada extensión | `_backgroundWebView`, `_webProcessIdentifier` | La ventana Extensiones no muestra ese número |
| Consumo de cada pestaña | `_webProcessIdentifier`, `_webContentProcessInfo`, `_networkingProcessInfo`, `_gpuProcessInfo` | La ventana Consumo pierde esas filas |
| Consumo de los ayudantes de gráficos y sonido | `responsibility_get_pid_responsible_for_pid`, de macOS | El total pierde unos 16 MB y la ventana lo dice |
| Abrir el inspector web | `_setDeveloperExtrasEnabled:`, `_inspector` | Solo se abre desde Safari, y una pestaña inspeccionada puede dormirse |
| Saber si una pestaña suena | `_isPlayingAudio` | Las pestañas dejan de dormirse |
| Botón de imprimir de un sitio | `_webView:printFrame:pdfFirstPageSize:completionHandler:`, `_printOperationWithPrintInfo:forFrame:` | Ese botón no hace nada. ⌘P sigue igual |
| Bajar un enlace o una imagen desde su menú | `_webView:contextMenuDidCreateDownload:` | Esa opción del menú no hace nada |
| Guardar un PDF abierto | `_webView:saveDataToFile:suggestedFilename:mimeType:originatingURL:` | El botón de guardar del visor no hace nada |
| Soltar las páginas anteriores de una pestaña | `_clearBackForwardCache` | Esas páginas siguen en memoria |
| Dirección de lo que está en pantalla | `_committedURL`, `_hasOpener` | La dirección cambia cuando una página pide ir a otro sitio, antes de que llegue |
| Sitios que exigen un certificado bueno | `_WKWebsiteDataTypeHSTSCache` | Solo se reconocen los de la lista que trae macOS |
| Ruido en las pestañas privadas | `_setNetworkConnectionIntegrityPolicy:` | Un sitio puede reconocer este equipo en una privada |
| Icono de cada sitio | `_setIconLoadingDelegate:`, `_decodeImageData:preferredSize:completionHandler:` | Todas las pestañas muestran el globo |
| Video flotante | `_setAllowsPictureInPictureMediaPlayback:`, `_allMediaPresentationsClosed` | ⇧⌘P no hace nada |

## 4. La alfa

**Entra:**
1. Ventana, pestañas, barra de direcciones, historial, descargas y restaurar sesión.
2. Bloqueo de anuncios y rastreadores activo por defecto, con interruptor por sitio y actualización de listas.
3. Descarte automático de pestañas, con lista de excepciones.
4. Cuatro extensiones probadas: uBlock Origin Lite, Dark Reader, SponsorBlock y Bitwarden, instaladas desde archivo.
5. Panel de consumo por pestaña y por extensión.
6. Registro de quirks por dominio, con motivo y fecha de revisión.
7. Inspector web de WebKit.

**La lista está completa desde el 25-12-2026.** Ese día entraron los sitios que nunca duermen (3), el consumo de cada pestaña (5), el registro de quirks (6) y el inspector dentro de Bruma (7), que antes solo se abría desde el menú Desarrollo de Safari.

**También entraron cosas que no estaban en la lista:** las pestañas sobre la dirección, la vista con las pestañas a un costado, los grupos, los marcadores, las pestañas privadas, el modo lectura, la búsqueda de pestañas, el video flotante y los iconos de los sitios.

**Queda fuera:**
- Sincronización, perfiles múltiples y gestor de contraseñas propio.
- Instalar directo desde Chrome Web Store.
- Violentmonkey, Tampermonkey, uBlock Origin clásico y otras extensiones que dependan de API ausentes.
- Anuncios dentro de videos, Widevine y notificaciones push.
- Linux y Windows.

## 5. Presupuesto de rendimiento

Si una versión pasa un límite, no se publica. Los límites parten de lo medido en el prototipo más un margen para la interfaz, y el margen es criterio mío.

| Medida | Medido en la versión final | Límite de la alfa | Referencia |
|---|---|---|---|
| 1 pestaña | 142 MB (142-145) | 150 MB | Chrome: 421 MB |
| 10 pestañas vivas | 354 MB (353-355) | 400 MB | Chrome: 769 MB |
| 15 pestañas, 14 dormidas | 108 MB (101-117) | 200 MB | Bruma antes, con las 10 últimas despiertas: 340 MB |
| 30 pestañas, 29 dormidas | 122 MB (122-141) | 200 MB | Chrome, todas vivas: 1698 MB |
| Bloqueo de anuncios | 1,8 MB (1,2-2,7) | 10 MB | Motor de Brave: 40 MB |
| CPU en reposo, 10 pestañas | 0,02% (0,00-0,02) | 1% | Chrome: 0,15% |
| Inicio a primera petición | 231 ms (221-241) | 400 ms | |
| Despertar una pestaña local | 129 ms (101-209) | 300 ms | |
| WPT | Igual a Safari | Ningún archivo menos que Safari | |

Comando: `node bench/gate.mjs`, 25-12-2026, macOS 26.6.2, Apple M5. Medianas y rango de 5 repeticiones, salvo inicio (10), 15 y 30 pestañas (3) y despertar (15).

**Una pestaña queda a 8 MB de su límite, y lo agregado la noche del 25-12-2026 suma unos 4.** Marcadores, pestañas privadas, lectura, GPUI, iconos y el resto, contra la versión que solo tenía el sueño de pestañas (`a9b2bef`), por turnos [M]:

| Medida | Sin lo agregado | Final | Repeticiones de cada una |
|---|---|---|---|
| 1 pestaña, todos los procesos | 138,2 MB (137,9-153,8) | 142,1 MB (141,9-158,3) | 7 |
| 1 pestaña, solo el proceso de Bruma | 27,6 MB (27,5-27,8) | 31,0 MB (30,7-31,1) | 7 |
| 10 pestañas vivas | 357,9 MB (350,4-359,2) | 358,5 MB (342,4-361,4) | 3 |
| Inicio a primera petición | 235 ms (180-269) | 220 ms (170-231) | 18 |

Comandos: `TABS=1 node bench/pairs.mjs <binario> <binario>` para una pestaña, lo mismo sin `TABS` para 10, y `BRUMA=<binario> node research/memory/start.mjs` para el inicio.

**Los valores altos de una pestaña son dibujos que WebKit suelta tarde.** En 2 de 7 corridas de cada versión, su proceso GPU usaba 26 a 29 MB en vez de 12. Lo seguí en 12 corridas de la final: en 4 los retuvo, y los soltó solo entre los 22 y los 36 segundos de la carga [M]. El control medía antes, y con 3 corridas altas de 5 pasaba de 150 MB por azar. Desde el 25-12-2026 espera hasta 45 segundos a que los suelte.

**Lo que vino después de la etapa 5, como los grupos y la vista vertical, suma poco o nada. La baja no es mérito de Bruma.** El 24-12-2026, 10 pestañas usaban 386 MB. Esa misma versión, medida el 25 por turnos con la que ya los tenía, usa 323 MB (320-327), y la otra 328 MB (318-340), en 4 pares. La diferencia por par va de -7 a +13 MB [M]. Cambió el estado del equipo, y no encontré qué parte. El margen puede volver a ser el de antes. Comando: `node bench/pairs.mjs <binario> <binario>`.

**Corregí la medición en la etapa 5, sin tocar los límites.** Antes leía la memoria unos 5 segundos después de cargar. El proceso gráfico de WebKit guarda hasta 40 MB de dibujos durante 13 segundos más, y a veces los suelta antes. Por eso dos corridas fallaron con 158 MB en una pestaña y con 467 y 497 MB en 30. Ahora lee a los 14 segundos. La CPU en reposo también bajó, porque antes contaba el final de la carga.

**Lo que suma la etapa 5.** Comparé las dos versiones por turnos. En reposo, una pestaña pasó de 113 MB (2 corridas) a 118 (118-123, 3 corridas), y 30 pestañas de 428 (427-428) a 433 (431-438), en 3 pares. Con 10 pestañas suma unos 8 MB en 4 pares, medidos todavía con la lectura anterior. El margen de 10 pestañas era el más estrecho: la mediana quedaba a 14 MB del límite y una repetición lo pasó.

**La carga del equipo cambia el resultado.** Con el equipo muy ocupado (carga 22-25) la misma versión pasó el límite de 10 pestañas, con 405 MB (375-413), y usó 447 MB (392-447) con 30. La versión anterior a la etapa 3 varía igual. En 5 pares medidos al mismo tiempo, la diferencia entre las dos fue de -23 a +4 MB. No encontré qué parte de WebKit retiene esa memoria.

Las extensiones se miden aparte, porque una sola puede superar todo el margen. Los números están en la sección 2.4.

## 6. Riesgos

| Riesgo | Por qué importa | Cómo se prueba pronto |
|---|---|---|
| **Orion ya existe** | Usa WebKit, bloquea anuncios y corre extensiones de Chrome. Declara [cerca del 70% de las API](https://help.kagi.com/orion/browser-extensions/macos-extensions.html) [C] | Medirlo con `research/bench` y definir la diferencia |
| Inicio de sesión de Google | Anunció [bloqueos a browsers embebidos](https://security.googleblog.com/2019/04/better-protection-against-man-in-middle.html) en 2019 [C] | Entrar con una cuenta de prueba en la etapa 1 |
| Passkeys | Un browser necesita un [permiso que Apple aprueba caso a caso](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.web-browser.public-key-credential) y lo pide una cuenta de organización [C] | Sin cuenta de organización no se puede pedir. Sin él falla todo: este Mac, llaves físicas y teléfono. Bruma se lo dice a los sitios (`page/passkeys.rs`). Con Bitwarden sí se crea una passkey y se entra con ella |
| Sitios hechos solo para Chrome | WebKit no pasa el 11,4% de lo que Chrome pasa en WPT | Lista de sitios intocables y quirks |
| Licencias | EasyList es [GPLv3 o CC BY-SA](https://easylist.to/pages/licence.html); Lightpanda es AGPL-3.0 [C] | Descargar listas en vez de incluirlas, y no copiar código AGPL |
| Fingerprinting | Un browser poco común se identifica más fácil [I] | Hecho con FingerprintJS 5.3.0, sección 2.12. Falta comparar con Safari |

## 7. Etapas

Cada etapa termina con una prueba, no con una fecha.

1. **Shell en Rust.** Pestañas, navegación y benchmark en CI. *Listo cuando* cumple los límites de 1 y 10 pestañas, y se puede entrar a Google.
   **Hecha, salvo entrar a Google.** Los límites se cumplen. Google acepta el browser y busca la cuenta, pero nadie ha iniciado sesión todavía.
2. **Bloqueo nativo.** *Listo cuando* coincide 99% o más con el motor de Brave.
   **Hecha.** Coincide 100%, con interruptor por sitio y listas que se renuevan solas.
3. **Gestor de memoria.** *Listo cuando* 30 pestañas quedan bajo 450 MB y no se pierde texto escrito.
   **Hecha.** 382 MB, y volver a una pestaña tarda 114 ms. Cámara, micrófono y pantalla completa se probaron el 25-12-2026. Falta ver la señal real de poca memoria de macOS.
4. **Extensiones.** *Listo cuando* las cuatro funcionan en uso real, incluido desbloquear Bitwarden.
   **Hecha.** Se instalan desde un archivo, dicen antes qué podrán hacer, y se apagan o quitan desde su ventana, que muestra cuánta memoria usan.
5. **Alfa privada.** Suma historial, descargas y restaurar sesión, que ninguna etapa anterior cubre. *Listo cuando* la usas una semana como browser principal sin volver al anterior.
   **Construida, falta tu semana.** También suma lo que esa semana necesita: enlaces desde otras apps, buscar en la página, recuperar pestañas cerradas, sugerencias, imprimir y entrar a sitios que piden contraseña antes de abrir.
6. **Después de la alfa:** `notifications` y `offscreen`, y más extensiones.
   **Hecha.** También entraron marcadores, pestañas privadas, modo lectura, GPUI en la tira de pestañas e iconos de los sitios.
7. **Uso diario, segunda parte:** lo que pediste después de instalarla.
   **Hecha.** Pestaña nueva con clima, bienvenida, página de inicio, Google con sugerencias, YouTube sin anuncios, marcadores de otros navegadores, e historial, descargas y extensiones en pestañas. El código quedó en cinco paquetes.

**Lo que falta te necesita a ti:** la semana de uso, entrar a Google con una cuenta, y la cuenta de organización de Apple para las passkeys.

## 8. Qué tomar de cada referencia

| Proyecto | Qué aporta |
|---|---|
| [Blood](https://github.com/anomalyco/blood) ([sitio](https://blood-lang.org/)) | Repetir la prueba de la ventana cuando madure. Queda en `research/shells/blood` |
| [Ladybird](https://github.com/LadybirdBrowser/ladybird) | Ya [descarga pestañas de fondo](https://github.com/LadybirdBrowser/ladybird/releases/tag/2026.48.0), un buen modelo para el gestor de memoria. Su motor es el que más se acerca a los grandes |
| [Lightpanda](https://github.com/lightpanda-io/browser) | Ahorra porque es headless y solo dibuja texto. Ese ahorro no se traslada a una ventana |
| [Obscura](https://github.com/h4ckf0r0day/obscura) | Headless en Rust con V8. Útil para automatizar pruebas, no como motor |
| [Moli](https://github.com/lexmount/moli) | Calcula layout solo cuando se pide. La idea sirve: no gastar en lo que no se ve |
| [Chromium](https://github.com/chromium/chromium) | Referencia de compatibilidad y de API de extensiones |
| [Brave](https://github.com/brave/brave-core) | `adblock-rust` y su corpus de peticiones, ya usados aquí |
| [FingerprintJS](https://github.com/fingerprintjs/fingerprintjs) | Prueba de privacidad, hecha en la sección 2.12 |
| [Emblem](https://github.com/KJ-AIML/emblem) | Ideas para el sueño, las trampas de las páginas y el uso diario. El detalle sigue abajo |

### Emblem, en detalle

Emblem es un browser hecho con GPUI sobre `WKWebView`, con licencia MIT. Leí su código, commit `5ee9a19` del 25-12-2026, y no lo ejecuté. No copié código.

| Idea | Qué hizo Bruma |
|---|---|
| Solo la pestaña al frente queda despierta | Tomada. Emblem espera 15 minutos y Bruma 5 |
| Un clic real por cada pestaña o app que abre una página | Tomada. Antes un script podía abrir pestañas sin fin |
| Aviso de ventana bloqueada | Tomada, con permiso por sitio |
| Las preguntas de una pestaña de fondo esperan | Tomada. Antes Bruma respondía que no sin preguntarte |
| Entrar a un servidor con certificado propio | Tomada, para ese servidor y hasta cerrar Bruma |
| Buscar pestañas, copiar la dirección limpia, pegar e ir, duplicar, compartir, PDF, tamaño por sitio, video flotante, avance en el Dock | Tomadas |
| Iconos de los sitios | Tomada de otra forma. Emblem baja y descifra el archivo, y Bruma deja eso a WebKit |
| Crear los paneles al usarlos | Tomada. Ahorra 3 MB |
| Toda la ventana en GPUI con Metal | Descartada. Cuesta 24 MB más con una página abierta, sección 2.13 |
| Sus 137 reglas de bloqueo | Descartadas. Bruma usa EasyList, que bloquea mucho más y cuesta 0,8 MB |
| Una foto de cada pestaña dormida | Descartada al principio porque gasta memoria por pestaña. Tomada después de otra forma: comprimida, a 1x y solo en la memoria |
| Rechazar descargas desde marcos | Descartada. Hay sitios que bajan archivos así [I] |
| Espacios con sesiones separadas, dos páginas a la vez, fijar pestañas | Pendientes. Son funciones nuevas y ninguna ahorra memoria |

### Ideas para la pestaña nueva y las páginas propias

Leídas el 25-12-2026 en el código de cada proyecto.

| Idea | De dónde | Qué hizo Bruma |
|---|---|---|
| Dibujar la pestaña nueva, el historial y las demás sin HTML | Emblem | Tomada |
| Contar anuncios bloqueados | Brave | Tomada sin el «tiempo ahorrado», que Brave calcula con un número fijo |
| Buscador, sitios y fondo propio | Emblem, Chromium | Tomada, con hora y clima como en tus capturas |
| Sugerencias del buscador, nunca en privado ni con una dirección | Chromium | Tomada. Brave y Ladybird las traen apagadas y Bruma encendidas, porque lo pediste |
| Botón de inicio y «Al abrir» como ajustes separados | Chromium | Tomada |
| Bienvenida de tres pasos que no aparece a quien ya tiene datos | Emblem | Tomada |
| El botón de descargas se va a los 5 minutos y espera si algo falló | DuckDuckGo, Ladybird | Tomada |
| Clima | Ninguna lo tiene | Propio, con [Open-Meteo](https://open-meteo.com) |

Obscura, Lightpanda y FingerprintJS no tienen ventana, así que no aportan aquí.

## 9. Decisiones que son tuyas

**Resuelta el 24-12-2026:** solo macOS por ahora. Si más adelante quieres Linux o Windows, habrá que rehacer la capa del motor, porque `WKWebView` solo existe en plataformas de Apple.

Quedan abiertas:

1. **¿En qué se diferencia Bruma de Orion?** Mi propuesta: el browser que muestra y limita su propio consumo.
2. **¿Qué sitios y extensiones son intocables?** Reemplazan la lista provisional de la alfa.
3. **¿Cuánta seguridad cambiar por memoria?** Compartir procesos entre pestañas ahorra, pero debilita el aislamiento. Yo partiría sin compartir.

## 10. Límites de este informe

- Una sola máquina y 3 rondas por browser. No medí Safari, para no tocar tu perfil, ni Orion, porque no está instalado.
- Chrome 150 es más antiguo que Brave 159 y CEF 156.
- WPT usa Safari 259 preview y Chrome en Linux, no las versiones de este equipo.
- No probé entrar a una cuenta de Google, Netflix ni uso prolongado. YouTube se probó sin cuenta: falta con sesión, con Premium y al pasar de un Short al siguiente.
- La memoria de las reglas y la de las extensiones del prototipo a los 75 s se midieron una sola vez.
- Las pestañas en llamada se probaron con cámara y micrófono simulados, no con una llamada real.
- El modo lectura, las páginas anteriores y las extensiones nuevas se midieron con sitios reales en una o dos corridas. Sirven como orden de magnitud.
- Etapa 5: no probé Bruma como browser predeterminado, porque cambia un ajuste del sistema, ni imprimir en papel. Los inicios con contraseña se probaron contra servidores locales.
- El texto que escribes en campos comunes queda en el archivo de la sesión, como parte de las páginas anteriores de cada pestaña. Las contraseñas no.
- Las extensiones se probaron con los paquetes del 24-12-2026. Una versión nueva puede pedir algo que WebKit no tiene.
- Etapa 7: no probé el cursor de mano con un mouse real, la pregunta de ubicación de macOS, el clima real desde la app, «Hacer predeterminado», el permiso para leer Safari ni marcadores de un perfil real. La importación se probó con archivos de ejemplo. La carpeta de Opera la escribí de memoria y falta verla en un equipo que lo tenga.
