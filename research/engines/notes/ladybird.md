# Ladybird: qué puede sacar Bruma

Leído el 26-12-2026 en el commit `3369c5b`, versión 2026.52.0. No compilé ni ejecuté nada.
**[L]** leído en código, **[C]** citado, **[I]** inferido. Las rutas se abren con `https://github.com/LadybirdBrowser/ladybird/blob/3369c5b06b79fa6811819602395ca9fa041cd990/<ruta>#L<línea>`. `#N` es un PR o issue de ese repo.
Abrevio `Libraries/LibWebView` como `LWV` y `LWV/Rust/src` como `LWR`.

## Veredicto

**No conviene como motor hoy.** Es alfa, no ofrece una API para embeber y le faltan impresión, contraseñas y Widevine. **Sí conviene como cantera:** su código es BSD-2 y mucho está en Rust, así que Bruma puede copiar piezas completas. Lo más útil son extensiones y passkeys. En memoria, casi todo su ahorro ocurre dentro del motor, donde Bruma no llega.

## 1. Procesos

- **Un proceso `Hub` lanza y conecta a los demás.** Hay UI, Compositor, WebContent, RequestServer, ImageDecoder y ayudantes de medios [C, `Documentation/ProcessArchitecture.md:5-46`].
- **Aislamiento de sitios activo**, también para marcos de otro sitio [C, `:119`]. Todos van en sandbox, con Seatbelt en macOS, salvo UI y Hub [C, `:145`].
- **Las pestañas del mismo origen comparten proceso por defecto.** Se puede elegir nunca, por origen o por sitio [L, `LWR/settings/mod.rs:119-124,177`].
- **La red y el decodificador de imágenes se separan por sitio.** Es más seguro, pero suma procesos [C e I].

## 2. Memoria

| Mecanismo | Valor por defecto | Fuente |
|---|---|---|
| Descarta pestañas ocultas | 120 min | [L] `LWR/settings/mod.rs:176` |
| Descarta por falta de memoria | Solo en nivel crítico, de a una cada 5 s, ocultas hace 10 min o más | [L] `LWV/TabDiscarder.cpp:15-18,72-93` |
| Vacía caches y recolecta en procesos ocultos | A los 10 s, si no suenan | [L] `LWV/WebContentClient.cpp:382`, `Services/WebContent/ConnectionFromClient.cpp:186-215` |
| Suelta las superficies de una pestaña oculta | 10 s | [L] `Services/Compositor/Rust/src/core/presenting.rs:37` |
| Descarta imágenes decodificadas | Presupuesto de 16 MB, tras 5 s sin uso | [L] `Libraries/LibWeb/Rust/src/html/bitmap_image.rs:51-52` |
| Cache HTTP en memoria | 16 MB | [L] `Libraries/LibFetch/Rust/src/memory_cache.rs:458` |
| Comprime el texto de los scripts sin uso | 20 s | [L] `Libraries/LibJS/Rust/src/source_text.rs:32` |
| Recolecta en reposo | Desde 2 MB de basura | [L] `Libraries/LibGC/IdleCollectionPolicy.h:96` |
| Tope por proceso | La mitad de la RAM, máximo 8 o 16 GB | [L] `LWV/ProcessManager.cpp:305-317` |

**Lo que midieron ellos, casi todo en Linux:** compactar bajó el heap de JavaScript de 23 sitios de 1671 a 1371 MB, pero la memoria total de esos procesos solo de 9884 a 9642 [C, #15296]. Una página de YouTube quedó con 26 MB menos de heap [C, #15578].

## 3. CPU y energía

- **LibJS sí tiene JIT.** Es un intérprete más un JIT optimizador, activo en macOS arm64 [C, `Libraries/LibJS/JIT/ARCHITECTURE.md:13-27,711`]. Su FAQ todavía dice «JIT-less» y está desactualizada.
- **Los timers de una pestaña oculta corren cada 1 s.** Los encadenados pasan a 60 s después de un minuto. Si suena audio no se frenan [L, `Libraries/LibWeb/Bindings/Rust/src/html/timers.rs:94-100,275-277`].
- **Un video lejos de la vista no se decodifica** [L, `Libraries/LibWeb/HTML/HTMLMediaElement.cpp:920`]. En una página de Vimeo la memoria tras cargar bajó de casi 9 GB a unos 500 MB [C, #15342, Linux].
- **La GPU vive en el Compositor**, que dibuja por baldosas [C, #15285].

**Rust:** cerca del 78% de las líneas de `AK`, `Libraries`, `Services` y `UI` son `.rs`, unos 2,0 de 2,6 millones contando pruebas [L, conteo propio]. Ya están en Rust el JIT, los parsers de HTML y CSS, buena parte de LibWeb y del GC, la red y el motor de extensiones. La interfaz sigue en C++ con Qt.

## 4. Extensiones

**Sí, WebExtensions con MV2 y MV3, desde la 2026.51.0 del 16-12-2026** [C, notas de esa versión]. El modelo es el de Firefox, con paquetes `.xpi` y `.zip`.

- **Límite grande:** rechaza las extensiones MV3 cuyo fondo es solo un service worker [L, `LWR/web_extensions/manifest.rs:1093`]. Es la forma normal de un paquete de Chrome MV3 [I].
- **API presentes:** `webRequest`, `declarativeNetRequest`, `userScripts`, `scripting`, `nativeMessaging`, `cookies`, `downloads`, `history`, `sidePanel`, `commands` y más [L, `Libraries/LibWeb/WebExtensions/ExtensionAPI.js`, `LWR/web_extensions/`]. No encontré `offscreen` ni `proxy`.
- **El fondo no descansa.** Corre mientras la extensión está cargada [L, `LWV/ExtensionBackgroundPage.cpp:118`]. WebKit gasta menos en esto.
- Sus notas mencionan uBlock Origin, Bitwarden, Vimium y Proton Pass. No los probé.

**Bloqueo propio:** usa el mismo crate `adblock` 0.14 que Bruma [L, `Libraries/LibFetch/Rust/Cargo.toml:12`]. Trae 27 listas, todas apagadas [L, `LWR/settings/content_blocker_lists.rs:32-83`].

## 5. ¿Se puede embeber?

- **No de forma estable.** No encontré API pública, C ABI documentada ni crate. `LibWebView` es C++ interno y la única interfaz es Qt [L, `UI/Qt/WebContentView.h:107`].
- **Habría que escribir una vista AppKit**, llevar todos los procesos ayudantes y seguir un repo con 9.577 commits en 30 días [C, API de GitHub; I].
- **Licencia BSD-2:** se puede copiar conservando el aviso. Sus binarios incluyen bibliotecas LGPL [C, [descargas](https://ladybird.org/download/)].
- **Hay `.dmg` para macOS arm64, de 84 MB** [C, [releases.json](https://download.ladybird.org/releases.json)].

## 6. Seguridad y mantenimiento

- **15 versiones públicas entre el 23-11 y el 22-12-2026** [C, API de GitHub]. Los arreglos llegan solo a la última [C, `SECURITY.md:18-21`].
- **52 avisos publicados desde abril: 4 críticos y 29 altos** [C, [avisos](https://github.com/LadybirdBrowser/ladybird/security/advisories)]. Muestra transparencia y también inmadurez [I].
- **Se declara alfa.** Beta en 2027 y estable en 2028. Advierte del riesgo de usarlo con el banco [C, `Documentation/FAQ.md`].

## 7. Lo que Bruma necesita

| Función | Estado |
|---|---|
| Contraseñas | Falta [C, #15541] |
| Impresión | Falta [C, #17313] |
| EME | Solo ClearKey [L, `Libraries/LibWeb/Bindings/Rust/src/encrypted_media_extensions/algorithms.rs:479`]. Sin Widevine [C, #11390] |
| Descargas, cámara, WebRTC, passkeys | Están [L, C] |
| IME, VoiceOver | Están [L, `UI/Qt/WebContentView.cpp:1034`; C, `Documentation/ScreenReaderSupport.md`] |
| Inspector | A través de un cliente externo [C, `Documentation/DevTools.md`] |

Tener la función no dice qué tan bien anda.

## 8. Ideas para Bruma, por valor y esfuerzo

Ninguna está hoy en `crates/` (commit `f96af3c`). Los ahorros en Bruma son conjetura hasta medirlos.

**1. Limitar la reproducción automática. Esfuerzo: horas.**
Ladybird bloquea por defecto la que tiene sonido [L, `LWR/settings/mod.rs:355`]. En macOS, `WKWebView` permite toda ([código de WebKit](https://github.com/WebKit/WebKit/blob/55c85b6b4c38d3efaafd44f5920abad5a3044f7b/Source/WebKit/UIProcess/API/APIPageConfiguration.cpp#L51-L62)) y Bruma no lo cambia (`browser/setup.rs:57`).
*Cómo:* `setMediaTypesRequiringUserActionForPlayback(Audio)`, que es público. Para los videos mudos fuera de la vista, probar `_setInvisibleAutoplayNotPermitted:`, que es privado.
*Ahorro:* CPU y memoria en portadas con video. Solo la idea, no hace falta copiar.

**2. `chrome.userScripts`. Esfuerzo: días.**
El informe la señala como la API que más extensiones abriría. Ladybird valida, guarda y asocia los scripts en `LWR/web_extensions/registered_content_scripts/user_scripts.rs` (271 líneas), con sus patrones en `Libraries/LibWebCommon/Rust/src/web_extensions/`.
*Cómo:* recibir las llamadas por el puente actual e inyectar con `WKUserScript` en un `WKContentWorld` por extensión. No admite `worldId`, así que habría que agregarlo si una extensión lo exige.
*Ahorro:* ninguno. Apunta a Tampermonkey y Violentmonkey, que pueden fallar por otras API. Se puede copiar, adaptando sus dependencias internas.

**3. Mensajes con apps del equipo (`nativeMessaging`). Esfuerzo: días.**
Bruma rechaza toda conexión (`page/web_tab.rs:173`). Ladybird busca y valida el manifiesto de la app en `LWR/web_extensions/native_messaging.rs` (242 líneas).
*Cómo:* WebKit ya entrega el puerto en `connectUsingMessagePort`. Falta lanzar el proceso y pasar mensajes. Ladybird lee `allowed_extensions`, de Firefox. Bruma debe leer `allowed_origins`, de Chrome, y comparar con el ID original.
*Ahorro:* ninguno. Serviría a gestores de contraseñas con app propia [I]. Se puede copiar. Es superficie de ataque nueva: pedir permiso por app.

**4. No dormir por tiempo una pestaña que cambia su título o icono. Esfuerzo: horas.**
Ese cambio suele ser un mensaje nuevo [L, `LWV/ViewImplementation.cpp:864-870`]. Bruma duerme a los 5 minutos, así que un chat deja de avisar.
*Cómo:* un caso más en `Stays`. Bruma ya observa `title` (`browser/mod.rs:87`). Ignorar los títulos que parpadean y no aplicarlo cuando falta memoria.
*Ahorro:* negativo, unos 27 MB por pestaña conservada según el informe. Evita perder avisos. Solo la idea.

**5. Responder por grados a la falta de memoria. Esfuerzo: horas.**
Bruma duerme todas las pestañas posibles ya en el nivel de aviso (`page/sleep.rs:111`). Ladybird espera el nivel crítico, descarta la menos vista y vuelve a mirar a los 5 s.
*Cómo:* en aviso, dormir las que llevan más de un minuto sin uso. En crítico, seguir como ahora.
*Ahorro:* menos recargas, no menos memoria. Solo la idea.

**6. Avisar de una pestaña desbocada. Esfuerzo: 1 o 2 días.**
Ladybird le pide soltar memoria cerca del tope y la cierra si lo pasa [L, `LWV/ProcessManager.h:67-80`].
*Cómo:* Bruma ya lee el consumo por pestaña (`usage/mod.rs:99`). Bastaría revisar cada minuto las que no pueden dormir y avisar con el motivo. No cerrarlas: podrían tener texto sin enviar.
*Ahorro:* solo en casos extremos. Solo la idea.

**7. Passkeys propias, sin el permiso de Apple. Esfuerzo: semanas.**
Hoy Bruma dice a los sitios que no las tiene (`page/passkeys.rs`). Ladybird trae su propio autenticador: guarda claves en el llavero y verifica con Touch ID o la clave del Mac [L, `LWV/PlatformAuthenticatorBackendMacOS.mm`]. También habla con llaves USB [L, `LWV/FidoHIDDeviceMacOS.cpp`] y con el teléfono por QR y Bluetooth [L, `LWR/hybrid/mod.rs`]. Son unas 12.000 líneas de Rust con pruebas.
*Cómo:* un script reemplaza `navigator.credentials` y Rust hace la ceremonia. El origen debe salir de `WKFrameInfo`, nunca de la página.
*Límites:* no usa las passkeys de iCloud. La clave privada se puede exportar, según su propio `FIXME`. Empezaría por llaves USB, donde Bruma no guarda secretos.
*Ahorro:* ninguno. Se puede copiar, pero pide revisión de seguridad.

**8. Lista contra avisos de cookies, opcional. Esfuerzo: horas.**
Ladybird ofrece EasyList Cookie y listas por idioma. Bruma bloquea con tres fijas, ninguna de cookies (`sites/blocker.rs:43-45`).
*Cómo:* agregarla apagada y medir con `bench/blocking.mjs`. Ocultar un aviso no equivale a rechazarlo.
*Ahorro:* conjetura, a cambio de más disco. La lista tiene su propia licencia: descargarla, no incluirla.

**Orden sugerido:** 1, 4 y 5 primero. Luego 2 y 3. La 7 merece decisión aparte.

### Descartadas

- **Compartir proceso entre pestañas del mismo origen.** Con cuatro Wikipedias, ellos pasan de 4 procesos a 3, o a 1 por sitio [C, #15212]. En WebKit pide `_relatedWebView`, [obsoleta desde macOS 15.2](https://github.com/WebKit/WebKit/blob/55c85b6b4c38d3efaafd44f5920abad5a3044f7b/Source/WebKit/UIProcess/API/Cocoa/WKWebViewConfigurationPrivate.h#L58). Una caída cerraría varias pestañas y dormir una liberaría menos. Con el sueño a 5 minutos gana poco.
- **Quitar el proceso de repuesto.** Ellos ahorran unos 15 MB [C, #18450]. Bruma ya lo midió: 7 MB, a cambio de más del doble de espera.
- **Vaciar caches a los 10 s de ocultar.** No encontré cómo pedirlo para una sola página. El aviso `org.WebKit.lowMemory` [llega a todo proceso WebKit que lo escucha](https://github.com/WebKit/WebKit/blob/55c85b6b4c38d3efaafd44f5920abad5a3044f7b/Source/WTF/wtf/cocoa/MemoryPressureHandlerCocoa.mm#L153-L154), también fuera de Bruma [I]. Sirve solo para medir el techo en el banco de pruebas.
- **Compactar el heap, comprimir scripts, soltar baldosas o imágenes.** Es trabajo interno del motor.
- **Cola para cargar pestañas de fondo** (4 a la vez, `UI/Qt/BackgroundTabLoader.cpp:17`). Bruma ya abre dormidas las restauradas y las carpetas de marcadores.
- **Descarte a los 120 minutos, su motor de bloqueo y su lista de ajustes por sitio.** Bruma ya tiene algo igual o más económico.
