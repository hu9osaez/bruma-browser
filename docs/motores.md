# Bruma: qué motor conviene

26 de diciembre de 2026. Apple M5, 32 GB, macOS 26.6.2, pantalla Retina.

La meta es el browser con menos consumo que además acepte extensiones. Comparé Servo, Chromium, Ardia, Ladybird y Hemoglobin contra WebKit.

Cada afirmación lleva su origen: **[M]** medido aquí, **[L]** leído en código, **[C]** citado, **[I]** inferido. Los scripts y los datos están en [`research/engines`](../research/engines/README.md).

## 1. Veredicto

**Conviene seguir con el WebKit de macOS.** Ningún otro motor gasta menos en este equipo [M]. Los que aceptan más extensiones gastan el doble.

**La mejora grande está en usar mejor WebKit.** WebKit sabe detener una pestaña oculta sin perder su estado, pero espera 8 minutos [L]. Bruma la duerme a los 5, así que casi nunca llega. Con esa espera en 20 segundos:

| Seis portadas de noticias, con bloqueo | Memoria | CPU en reposo |
|---|---|---|
| Bruma hoy | 1297 MB (1256-1370) | 1,9% (1,6-3,8) |
| Ardia, el mejor de los otros | 1171 MB (1084-1511) | 9,4% (1,4-58,5) |
| **Bruma, con la espera en 20 s** | **985 MB (931-1074)** | **0,4% (0,4-2,0)** |

Son 5 rondas por turnos [M]. Esto corrige a la fase 1, que había descartado congelar pestañas: su prueba leyó a los 14 segundos, antes de que WebKit actuara.

## 2. Los motores contra WebKit

| | Memoria, 10 pestañas | Velocidad, Speedometer | API web | Extensiones | ¿Entra en Bruma? |
|---|---|---|---|---|---|
| **WebKit** | **355 MB** | 52,2 | 11.016 | 9 de 16 bien, 3 a medias | Ya está |
| Chromium | 935 MB, empeora 2,6 veces | 64,8, mejora 24% | 13.535, mejora | 15 de 16 se instalan | Con CEF, y pierde parte de las extensiones |
| Ardia | 727 MB, empeora 2 veces | 63,7, mejora 22% | 13.439, mejora | 15 de 16, y trae el que falta | No en macOS. Es GPL-3 |
| Ladybird | 789 MB, empeora 2,2 veces | 41,7, empeora 20% | 11.116, parecido | 13 de 13 de Firefox, 2 de 16 de Chrome | No tiene API para eso |
| Servo | 793 MB, empeora 2,2 veces | 22,2, empeora 57% | 7.271, empeora | Ninguna | Sí, es una librería de Rust |
| Hemoglobin | 821 MB sin ventana, empeora 2,3 veces | Se cae en macOS | 10.687, parecido | Ninguna | No. Es GPL-3 y no tiene ventana en macOS |

- **API web** cuenta cuáles existen, de 17.560 pruebas. No dice si funcionan bien.
- **Hemoglobin merece una segunda lectura.** En Linux, su sistema, gasta la mitad que Chromium. Está en la sección 3.2.

## 3. Consumo

### 3.1 Memoria y CPU en macOS [M]

Diez apps web fijas, cada una en su propio sitio, y 3 rondas por turnos. Todas cargaron completas en los siete, con la misma cantidad de elementos.

| Motor | 1 pestaña | 10 pestañas | 30 pestañas | Cada pestaña extra | CPU en reposo, 10 |
|---|---|---|---|---|---|
| **WebKit** (shell mínimo) | 152 MB (151-152) | 355 MB (355-355) | 915 MB (913-915) | 28 MB | 0,05% |
| Bruma | 162 MB (161-165) | 373 MB (370-374) | 936 MB (933-939) | 28 MB | 0,07% |
| Ladybird 2026.52.0 | 231 MB (231-248) | 789 MB (788-802) | 1884 MB (1881-1923) | 55 MB | 0,67% |
| Ardia 0.2.53 | 385 MB (348-389) | 727 MB (666-728) | 1400 MB (1399-1433) | 34 MB | 3,06% |
| Chromium 159 | 456 MB (455-462) | 935 MB (934-937) | 1674 MB (1657-1721) | 37 MB | 3,51% |
| Servo 0.9.0 | 518 MB (516-527) | 793 MB (788-796) | 1367 MB (1357-1372) | 29 MB | 0,17% |
| Hemoglobin, sin ventana | 365 MB (363-365) | 821 MB (673-824) | 2167 MB (2064-2167) | 67 MB | 0,02% |

- **Bruma agrega 18 MB a WebKit con 10 pestañas.** El motor pesa mucho más que el resto de la app.
- **Ladybird es el más liviano de los otros con una pestaña**, y de los peores con muchas.
- **Ardia y Chromium usan el mismo Chromium, 159.0.8154.112.** Ardia gasta 22% menos con 10 pestañas.
- **El shell y Ladybird no son productos completos.** Chromium y Ardia sí, y eso los perjudica un poco.

### 3.2 Hemoglobin en Linux [M]

En un contenedor sin GPU, con ventana, 3 rondas. Cuenta la memoria de otra forma, así que **no se compara con la tabla anterior**.

| Motor | 1 pestaña | 10 pestañas | 30 pestañas | Speedometer |
|---|---|---|---|---|
| Hemoglobin | 109 MB (90-113) | 373 MB (367-373) | 929 MB (907-943) | 18,8 (17,0-19,2) |
| Chromium 156 | 501 MB (501-502) | 760 MB (758-760) | 1194 MB (1194-1196) | 37,8 (31,4-38,8) |
| WebKitGTK 2.54 | 713 MB (672-713) | 2054 MB (1449-2096) | 3905 MB (3508-4184) | |

- **Hemoglobin gasta la mitad que Chromium y es la mitad de rápido.** No compila JavaScript a código nativo ni usa la GPU [L].
- **Su problema en macOS parece del port.** Su propia prueba automática usa 191 MB en macOS 15 y 1007 en macOS 26 [C].
- **WebKitGTK sale muy mal sin GPU.** La ventaja de WebKit que medí es la de macOS. No vale para Linux.

### 3.3 Sitios reales [M]

Seis portadas: The Guardian, CNN, Emol, La Tercera, The Verge y Wikipedia. Tres rondas, sin bloqueo salvo el que cada uno trae.

| Motor | Memoria | CPU en reposo |
|---|---|---|
| Ardia, con uBlock Origin de fábrica | 1177 MB (1149-1199) | 9,4% |
| WebKit | 1480 MB (1418-1554) | 2,5% |
| Bruma, con su bloqueo apagado | 1628 MB (1566-1694) | 8,4% |
| Chromium | 1694 MB (1665-1726) | 6,4% |
| Ladybird | 1852 MB (1810-1906) | 14,5% |
| Hemoglobin, sin ventana | 2384 MB (2331-2697) | 34,6% |
| Servo | 3705 MB (3644-3755) | 127,4% |

La comparación justa con Ardia es Bruma con su bloqueo encendido, en la sección 1.

- **El proceso gráfico de WebKit es el siguiente objetivo.** Con esas seis pestañas usa 336 MB, un cuarto del total. Con la suspensión baja a 231.
- **Chromium recibió una página de error en Wikipedia**, así que su cifra queda algo baja.

## 4. Velocidad [M]

| Motor | Speedometer 3.1 | CPU gastada | JetStream 3 | CPU gastada |
|---|---|---|---|---|
| Chromium | 64,8 (64,4-65,8) | 18,9 s | 485 (467-492) | 75 s |
| Ardia | 63,7 (63,3-64,8) | 26,4 s | 472 (466-475) | 77 s |
| **WebKit** | 52,2 (50,9-54,6) | 23,7 s | 400 (385-405) | 87 s |
| Bruma | 52,9 (51,2-53,8) | 24,0 s | 402 (380-409) | 86 s |
| Ladybird | 41,7 (40,6-42,5) | 28,2 s | 204 (197-206) | 187 s |
| Servo | 22,2 (22,1-22,7) | 33,9 s | 241 (235-242) | 112 s |

Speedometer tiene 5 rondas, 6 en WebKit. JetStream tiene 3 y cuenta las 76 pruebas que terminan todos.

- **Chromium es más rápido y gasta menos CPU por el mismo trabajo.** Es su ventaja real sobre WebKit. A cambio usa 1388 MB de máximo en Speedometer, contra 818.
- **Bruma no frena a WebKit.** Las diferencias caben en el ruido.
- **Servo no termina** la prueba `transformersjs-bert-wasm` de JetStream.
- **Hemoglobin se cae en macOS** desde la segunda vuelta de Speedometer. Con una sola vuelta da 19,7, y WebKit 41,6. En Linux las termina todas.

## 5. Compatibilidad con la web

### 5.1 Qué API existe [M]

Las 17.560 pruebas de [`mdn-bcd-collector`](https://github.com/openwebdocs/mdn-bcd-collector), que buscan cada función que MDN documenta.

| Motor | Tiene | De lo que WebKit y Chromium comparten |
|---|---|---|
| Chromium 159 | 13.535 | 100% |
| Ardia | 13.439 | 99,8% |
| Ladybird | 11.116 | 91,3% |
| **WebKit de macOS 26.6** | 11.016 | 100% |
| Hemoglobin | 10.687 | 88,9% |
| Servo | 7.271 | 60,7% |

| Función | WebKit | Chromium | Ardia | Ladybird | Servo | Hemoglobin |
|---|---|---|---|---|---|---|
| IndexedDB, service workers | Sí | Sí | Sí | Sí | No | Sí |
| WebRTC, cámara y micrófono | Sí, en Bruma | Sí | Sí | Sí | No | No |
| Compartir pantalla | Sí, en Bruma | Sí | Sí | No | No | No |
| Video protegido (EME) | Sí | Sí | Sí | No | No | No |
| WebGPU, WebCodecs | Sí | Sí | Sí | No | No | No |
| Passkeys | Sí, falta el permiso de Apple | Sí | Sí | Sí | No | No |
| Notificaciones push | No | Sí | Sí | No | No | No |
| Temporal | No | Sí | Sí | Sí | Sí | Sí |

Que exista no asegura que funcione. A Servo le faltan funciones que trae apagadas de fábrica [L].

### 5.2 Qué tan bien funciona [M]

Resultados de [Web Platform Tests](https://web-platform-tests.org/) de la fase 1, revisión `378208ebc4`. Sigue siendo la última que corrieron los cinco.

| Chrome | Firefox | Safari | Ladybird | Servo |
|---|---|---|---|---|
| 93,5% | 85,7% | 84,8% | 82,7% | 72,2% |

Ardia debería dar lo mismo que Chrome [I]. Hemoglobin no publica resultados ahí.

### 5.3 Sitios reales, sin cuenta [M]

Además de las seis portadas, probé GitHub, YouTube, Google Maps, Excalidraw, DuckDuckGo, MDN, Reddit y Mercado Libre.

| Motor | Resultado |
|---|---|
| WebKit, Bruma | Los 14 cargan. YouTube reproduce |
| Chromium | 12 de 14. Reddit pidió probar que hay una persona y Wikipedia dio error |
| Ardia | 13 de 14 leídos. No pude leer Reddit, y The Guardian falló al leerlo en algunas rondas |
| Ladybird | 13 de 14, casi iguales a Chromium. Dejó de responder al abrir Excalidraw, una vez |
| Hemoglobin | 13 de 14, y reproduce YouTube. Mercado Libre le dio una página corta |
| Servo | **No reproduce YouTube.** The Guardian y Emol salieron en blanco en la captura |

Es una visita de cada app web. Reddit, Wikipedia y Mercado Libre pueden responder distinto a un browser automatizado.

## 6. Extensiones

### 6.1 Qué API ofrece cada uno [M]

Una extensión propia con todos los permisos cuenta lo que recibe.

| Motor | API de extensiones | De las 487 de Chromium |
|---|---|---|
| Chromium, Ardia | 487 | 100% |
| Ladybird | 263 | 47% |
| **Bruma** | 193 | 37% |
| WebKit solo | 165 | 31% |
| Servo, Hemoglobin | 0 | No aceptan extensiones |

Bruma ya suma 28 a las de WebKit, casi todas de `notifications` y `offscreen`. Ladybird no tiene `declarativeNetRequest` en esta versión, y WebKit sí. `userScripts` no aparece en ninguno porque pide un permiso aparte.

### 6.2 Dieciséis extensiones reales

| Motor | Resultado |
|---|---|
| **WebKit con Bruma** [M, fase 1] | 9 funcionan, 3 a medias y 4 no: Stylus, Violentmonkey, Tampermonkey y uBlock Origin clásico |
| **Chromium** [M] | 15 se instalan sin errores. uBlock Origin clásico no, porque Chromium quitó Manifest V2 |
| **Ardia** [M] | 15 se instalan sin errores, y trae uBlock Origin clásico funcionando |
| **Ladybird** [M] | Los 13 paquetes de Firefox se instalan. De los 16 de Chrome acepta 2: rechaza los que solo tienen un service worker |

En Chromium, Ardia y Ladybird comprobé el efecto de un bloqueador y de Dark Reader. De las demás solo sé que se instalan. uBlock Origin subió los rastreadores bloqueados de 2 a 5 de 6 en Ladybird.

**Cambiar a Chromium no devuelve uBlock Origin clásico.** Hace falta mantener un fork, como Ardia.

## 7. Compatibilidad con Bruma

40 de los 108 archivos del paquete `bruma` nombran clases de WebKit. Los otros paquetes casi no dependen de él: `bruma-core`, `bruma-extensions` y `bruma-paint` no lo nombran, y `bruma-blocking` lo hace en dos archivos [L]. **Cambiar de motor es rehacer buena parte del paquete principal, no toda la app.**

| Motor | Cómo entraría | Qué se perdería |
|---|---|---|
| Chromium | [CEF](https://github.com/chromiumembedded/cef) con `cef-rs`. BSD | Dentro de una ventana propia en Mac faltan `chrome.tabs`, los menús de extensiones y la Web Store [C]. Suma 105 MB de descarga y parches casi semanales |
| Ardia | Su contrato en macOS es Objective-C privado [L] | La licencia: GPL-3 probablemente obligaría a Bruma a serlo [I] |
| Servo | Librería de Rust, MPL-2.0. Es el más fácil de embeber [L] | Extensiones, descargas, impresión, passkeys. En Apple Silicon corre sin sandbox [L] |
| Ladybird | No ofrece API, ni en C ni en Rust [L] | Casi todo. Se declara alfa y prevé una versión estable en 2028 [C] |
| Hemoglobin | No ofrece API. GPL-3 [L] | Casi todo. Tiene tres días de vida |
| WebKit propio | Posible, LGPL y BSD | La suspensión de pestañas, que depende de permisos de Apple [L]. Y Bruma quedaría a cargo de los parches de seguridad |

## 8. Qué sacar de cada uno

### 8.1 Primero, lo que ya está medido

**1. Suspender las pestañas ocultas a los 20 segundos.** Chromium congela, Hemoglobin detiene, y WebKit ya sabe hacerlo.

| WebKit, a los 90 s | Hoy | Con la espera en 20 s | Rondas |
|---|---|---|---|
| 6 portadas de noticias, sin bloqueo | 1464 MB, 7,5% de CPU | 1196 MB, 0,35% | 3 |
| 10 apps web | 356 MB, 0% | 318 MB, 0,01% | 3 |
| 10 páginas con timers | 175 MB, 9,7% | 176 MB, 0% | 3 |

- **Conserva el estado de JavaScript.** Una página volvió con su variable intacta en las 9 rondas.
- **Volver tarda poco:** 97 ms con noticias, 13 con timers.
- **Funciona dentro de Bruma.** Con 6 pestañas ocupadas, la CPU bajó de 5,7% (5,0-5,9) a 0,01%. Ahí la memoria no bajó: 155 MB (146-156) y 166 (149-170).
- **Cómo:** la preferencia `DebugWebProcessSuspensionDelay`, antes de crear la primera página. Es de depuración y Apple puede quitarla.
- **Sirve sobre todo antes de los 5 minutos** y en las pestañas que Bruma no puede dormir, como las que tienen texto sin enviar.
- **Falta probar antes de publicarlo:** audio, llamadas, descargas, un chat que avisa por su título y las extensiones que le hablan a una pestaña oculta.

**2. Espaciar los timers de las pestañas ocultas.** Con `_setHiddenPageDOMTimerThrottlingAutoIncreases:` la CPU de 10 páginas ocupadas bajó de 9,7% a 0,54%, en 3 rondas. Es una línea y sirve de respaldo a la anterior.

### 8.2 Después, lo que abre más extensiones

| Idea | De quién | Licencia | Esfuerzo |
|---|---|---|---|
| **`chrome.userScripts`**, para Violentmonkey y Tampermonkey | Ladybird lo tiene en Rust, Chromium define el contrato | BSD, se puede copiar con aviso | Días |
| **`nativeMessaging`**, para hablar con apps como la de 1Password | Ladybird, en Rust | BSD | Días |
| `downloads`, `history`, `bookmarks`, `idle` y `storage.managed` | La lista de la sección 6.1 | | Días cada una |
| Passkeys propias, sin el permiso de Apple | Ladybird, en Rust | BSD | Semanas, y pide revisión de seguridad |

Ninguna se probó. `userScripts` no garantiza que esas dos extensiones arranquen, porque puede faltarles algo más.

### 8.3 Ideas sin medir

| Idea | De quién | Qué daría [I] |
|---|---|---|
| Dormir antes una pestaña oculta que gasta más de 5% de CPU | Chromium | CPU. La idea 1 cubre casi todos los casos |
| Con aviso leve de poca memoria, dormir de a una y no todas | Chromium, Ladybird | Menos recargas |
| Medir despertares por segundo en `bench/gate.mjs` | Ardia | Atrapar un gasto de batería que hoy no se ve |
| Esperar menos con batería baja | Chromium, Ardia | Batería |
| Soltar antes las páginas anteriores que pesan mucho | Servo, Hemoglobin | Hasta 429 MB por unos minutos |
| No dejar que un video parta solo | Ladybird | CPU y datos |
| No dormir una pestaña con WebRTC abierto o un Web Lock tomado | Chromium | Evita cortar una transferencia |
| Correr el presupuesto en más de un macOS | Hemoglobin | Atrapar un salto como el suyo, de 191 a 1007 MB |

### 8.4 Lo que descarté

- **Un proceso para varias pestañas,** como Servo. No ahorra: cada pestaña extra cuesta 29 MB en Servo y 28 en WebKit. Además una falla cerraría todas.
- **Consultar cada petición a un proceso bloqueador,** como Hemoglobin. Las reglas de WebKit hacen lo mismo sin esa espera.
- **La interfaz hecha en HTML,** como Hemoglobin. Bruma estima 27 MB más.
- **Un WebKit propio** para tener `webRequest` bloqueante. Perdería la suspensión, que es la mejor idea de este informe.

El detalle de cada motor, con ruta y línea, está en [`research/engines/notes`](../research/engines/notes).

## 9. ¿C++, Blood u otro lenguaje?

**El lenguaje no cambia el consumo.** La fase 1 midió la misma ventana en 21,8 MB con Swift, 21,2 con Rust y 21,3 con Blood [M]. Aquí Bruma agrega 18 MB a los 355 de WebKit.

- **Rust sigue siendo la mejor opción.** Tiene `objc2` para macOS, `adblock-rust`, y Ladybird publica en Rust las piezas que más sirven.
- **C++ solo haría falta para tocar un motor por dentro.** Este informe no lo recomienda.
- **Blood todavía no.** La 0.0.23 es pre-alpha y su verificador rechaza proyectos que usan Objective-C [C]. Hemoglobin demuestra que sirve para un motor completo, así que vale mirarlo de nuevo cuando sea estable.

## 10. Qué me haría cambiar de motor

| Si pasa esto | Miraría |
|---|---|
| uBlock Origin clásico o `webRequest` bloqueante son intocables | Un fork de Chromium, aceptando el doble de memoria |
| Linux o Windows pasan a ser requisito | Chromium. Ahí WebKit no tuvo esta ventaja |
| Ladybird publica una API para embeber y acepta extensiones MV3 de Chrome | Ladybird. Ya dibuja casi como Chromium |
| Hemoglobin termina su versión de macOS y suma extensiones | Medirlo otra vez |
| Apple quita la suspensión o rompe `WKWebExtension` | Volver a hacer esta comparación |

Repetir la comparación toma una tarde de máquina, con los scripts de `research/engines`.

## 11. Límites

- **Una sola máquina, y con otras apps abiertas.** Las rondas fueron por turnos y con la ventana a la vista. Las corridas de velocidad en que algo la tapó no cuentan. En las de noticias, dos de las 5 de Ardia terminaron tapadas.
- **Hemoglobin en macOS se midió sin ventana.** No dibuja en pantalla, así que su cifra real sería mayor.
- **La CPU en reposo de Chromium salió alta.** Dio 3,5% con 10 pestañas, y Chrome 150 daba 0,15% en la fase 1. No busqué por qué.
- **Bruma sin bloqueo gastó más CPU que el shell en noticias:** 8,4% contra 2,5%. En otra corrida fueron 4,0 y 2,7, y casi todo estaba en las páginas. Con bloqueo es 1,9%. No encontré la causa.
- **Las portadas cambian en cada visita.** Sirven para el orden de magnitud.
- **Ardia mostró páginas más angostas,** de 1081 puntos contra 1280, porque su barra va al costado. Eso la favorece un poco.
- **No probé** cuentas, bancos, videollamadas, video protegido ni batería real. Tampoco Safari ni Orion.
- **El motor de cada proyecto se probó dentro de su propia app.** Servo y Chromium embebidos en Bruma darían otra cifra. La fase 1 midió CEF con 10 pestañas en 925 MB.
