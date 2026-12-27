# Chromium para Bruma: si conviene como motor y qué copiarle

Código leído por API, sin clonar: [`ebb10807ff09`](https://github.com/chromium/chromium/tree/ebb10807ff096ee7a10251f26ee6d815de5109c5), 26-12-2026, versión 162.0.8242. CEF: [`0b90c4d83ffa`](https://github.com/chromiumembedded/cef/tree/0b90c4d83ffa46c74dade86a4b1c8e89f057978f). No compilé ni abrí browsers.

**[L]** leído en código, **[C]** citado, **[I]** inferido, **[M-Bruma]** medida del informe de la fase 1. Las rutas son relativas a ese commit. `crates/` es de Bruma.

## Veredicto

**No conviene cambiar a Chromium si la meta es gastar menos.**

1. **Gasta más del doble.** Un shell con CEF usa 925 MB con 10 pestañas y uno con WebKit, 317 [M-Bruma].
2. **La forma fácil de embeberlo no trae las extensiones completas.** Dentro de una ventana propia, CEF en Mac usa su modo Alloy, sin pestañas ni botones de extensiones. Para tenerlas hay que usar la ventana de Chrome o mantener un fork.
3. **Actualizarlo es un trabajo permanente.** Sale una versión mayor cada dos semanas y parches cada semana [C].

**Conviene solo si las extensiones de Chrome pesan más que el consumo.** Es lo único en que gana claramente. Sus reglas para congelar y descartar pestañas sí le sirven a Bruma.

## 1. Procesos

- **Aislamiento de sitios en escritorio**, también para iframes de otro sitio (`docs/process_model_and_site_isolation.md:143`) [L]. Es más seguro que WebKit y crea más procesos.
- **Comparte proceso entre pestañas del mismo sitio.** `kProcessPerSiteUpToMainFrameThreshold` está encendido en escritorio, con 2 páginas por proceso y tope de 2 GB (`content/public/common/content_features.cc:1069-1099`) [L].
- **Límite blando de procesos:** la mitad de la RAM dividida por 85 MB, unos 96 con 16 GB. Al pasarlo reutiliza procesos del mismo sitio (`content/browser/renderer_host/render_process_host_impl.cc:1594-1665`) [L].
- **Las extensiones cuentan hasta un tercio de ese límite** (mismo documento, líneas 312-350) [L].
- **Mantiene un proceso listo de repuesto** (`content_features.cc:1262`) [L].

## 2. Memoria

| Mecanismo | Cómo trabaja | Valor por defecto |
|---|---|---|
| Memory Saver | Descarta pestañas ocultas | 2, 4 o 6 horas según el modo. No descarta las que visitaste más de 5 o 15 veces |
| Descarte urgente | Descarta cuando falta memoria | Encendido. Protege las vistas hace menos de 10 minutos. Vuelve a evaluar cada 5 segundos |
| Congelar | Detiene la página sin cerrarla | Con ahorro de batería, si el grupo usa más de 5% de CPU. Protege 5 minutos después de verla o de sonar |
| Descartar una congelada que crece | Si suma 100 MB estando congelada | Encendido |
| Congelar por muchas pestañas | Deja 5 activas y despierta a las demás 5 segundos por minuto | **Apagado** |
| Comprimir textos en memoria | `ParkableString` | **Compresión apagada en Mac** |
| Limpiar al congelar | `kMemoryPurgeOnFreeze` | **Solo Android** |

Fuentes [L]: `chrome/browser/performance_manager/policies/memory_saver_mode_policy.cc:177,247-265`, `urgent_page_discarding_policy.cc:56-62` y `discard_eligibility_policy.h:41-42`; `components/performance_manager/features.cc:217-300` y `freezing/freezing_policy.h:46-52`; `third_party/blink/common/features.cc:340-347,1622-1628`.

- **Bruma ya es más estricta:** duerme a los 5 minutos y Chrome espera horas.
- **Nunca descarta** si hay texto editado, sonido, captura, USB, Bluetooth, inspector, imagen flotante, pestaña fija o permiso de notificaciones (`discard_eligibility_policy.cc`) [L].
- **Nunca congela** si hay WebRTC, un Web Lock o un candado de IndexedDB. Otra pestaña podría quedar esperándolo (`freezing/cannot_freeze_reason.cc:14-58`) [L].
- Google anuncia hasta 40% menos memoria con Memory Saver ([ayuda de Chrome](https://support.google.com/chrome/answer/12929150)) [C]. No lo comprobé.

## 3. CPU y energía

- **Timers ocultos:** 1 vez por segundo desde los 10 segundos, y **1 vez por minuto** desde los 60 segundos si la página ya cargó (`third_party/blink/renderer/platform/scheduler/main_thread/page_scheduler_impl.h:51-56`, `.../scheduler/common/features.h:44-45`) [L]. WebKit se queda en 1 por segundo.
- **Energy Saver:** con 20% de batería o menos baja la pantalla a 30 cuadros por segundo (`chrome/browser/performance_manager/user_tuning/battery_saver_mode_manager.cc:83,522`) [L].
- **Avisa de pestañas pesadas:** mira la CPU durante 60 segundos y marca 50% como regular y 75% como mala (`cpu_health_tracker.h:49-58`) [L].
- V8 compila a código nativo y un proceso aparte dibuja con la GPU [I].

## 4. Extensiones

**Es el soporte más completo.** Las API están en `chrome/common/extensions/api` y `extensions/common/api` [L].

- **Tiene y WebKit no:** `userScripts`, `downloads`, `history`, `bookmarks`, `sidePanel`, `identity`, `idle`, `management`, `privacy`, `fontSettings`, `sessions`, `tabGroups`, `omnibox`, `proxy`, `debugger`, `tts` y `storage.managed`.
- **`userScripts`** exige MV3 (`extensions/common/api/_permission_features.json:783-787`). Su contrato está en `user_scripts.webidl:155-203`: `register`, `getScripts`, `unregister`, `update`, `execute`, `configureWorld` y `getWorldConfigurations`.

**El bloqueo con `webRequest` ya no es una ventaja automática:**

- Solo lo permite en MV2, o en MV3 instalada por política de empresa (`_permission_features.json:872-881`) [L].
- MV2 está bloqueada para extensiones normales (`extensions/browser/manifest_v2_handler.cc:157-169`) [L]. Chrome 149 fue la última versión con soporte completo ([grupo de estándares](https://github.com/w3c/webextensions/issues/1000)) [C].
- Un fork puede reactivarlo con un parche propio, y mantenerlo cuesta cada vez más porque Google está borrando ese código [I].

**Cambiar a Chromium por uBlock Origin clásico no resuelve nada sin un fork.**

## 5. Embeberlo desde Rust en macOS

| Vía | Qué da | Problema |
|---|---|---|
| **CEF modo Alloy**, con `cef-rs` | Vista dentro de la ventana de Bruma. API en C | Extensiones a medias |
| **CEF modo Chrome** | Extensiones y Web Store | En Mac no entra en una vista propia |
| **Fork de Chromium**, como Ardia | Todo | Cientos de parches y compilaciones de horas [I] |
| **`content_shell`** | Prueba mínima del motor | Sin API estable ni extensiones. No es para productos [I] |

- **La limitación clave:** si la app entrega su propia vista, CEF siempre usa Alloy (`include/internal/cef_types_mac.h:151-153`) [L]. La [petición para cambiarlo](https://github.com/chromiumembedded/cef/issues/3294) sigue abierta desde hace años [C].
- **Qué funciona en Alloy:** scripts de contenido, reglas de red y proceso de fondo. **No funcionan** `chrome.tabs`, los menús de los botones ni la Web Store, según la [tabla de CefSwift](https://github.com/Rajaniraiyn/CefSwift/blob/main/docs/guide.md) con CEF 156 [C]. Bitwarden necesita su menú y saber en qué pestaña estás, así que no serviría [I].
- **[cef-rs](https://github.com/tauri-apps/cef-rs)** es del equipo de Tauri, soporta Mac arm64 y va en 158.1.1, del 12-12-2026. La licencia es Apache-2.0 [C].
- **Tamaño:** el paquete mínimo de CEF para Mac arm64 pesa 105 MB comprimido ([índice](https://cef-builds.spotifycdn.com/index.html)) [C]. La app de Chromium descargada en este Mac ocupa 385 MB en disco. Bruma hoy no carga con ningún motor.
- **Licencia:** BSD en Chromium y en CEF. Se puede copiar código conservando el aviso.

## 6. Seguridad y mantenimiento

- **Google parchea**, con versión mayor [cada dos semanas](https://developer.chrome.com/blog/chrome-two-week-start) desde septiembre de 2026 y [arreglos semanales](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/security/updates.md) [C]. Es el motor más maduro.
- **CEF va detrás.** Con el ciclo de dos semanas [ya no mantiene todas las versiones](https://github.com/chromiumembedded/cef/issues/4406): la 158 quedó sin soporte y el último parche fue para la 156, el 14-12-2026 [C]. La rama principal de Chromium va en la 162.
- **La tarea sería de Bruma:** compilar, firmar y publicar casi cada semana. Hoy la hace Apple con las actualizaciones de macOS [I].

## 7. Lo que falta con CEF

- **Passkeys:** hay un [pedido abierto](https://github.com/chromiumembedded/cef/issues/4407) para configurar Touch ID en Mac [C].
- **Contraseñas, historial y marcadores de Chrome:** no vienen con Alloy [I].
- **Sí trae** WebRTC, descargas, permisos, inspector, teclado internacional, accesibilidad e impresión [I].
- **No comprobé** Widevine ni si el paquete oficial de CEF reproduce H.264 y AAC. Hay que verlo antes de cualquier decisión.

## 8. Ideas para Bruma, sin cambiar de motor

Busqué cada una en `crates/` y no está. La licencia BSD permite copiar código en todas, pero solo conviene la idea: el original depende de medio Chromium. **Los ahorros son inferidos; nadie los midió en Bruma.**

**1. Congelar primero y descartar después. Es la de más valor.**
Chrome tiene dos pasos y Bruma salta directo al segundo. En WebKit el primer paso ya existe y casi nunca llega a actuar en Bruma. El cómo está en `webkit.md`, idea 1.
- *Ahorra:* CPU y memoria entre que dejas la pestaña y los 5 minutos, sin perder su estado.

**2. Dormir antes a la que gasta CPU. Esfuerzo bajo.**
Chrome actúa si una pestaña oculta usa más de 5% en 1 minuto (`freezing_policy.cc:55,1174`). Bruma ya lee la CPU de cada proceso en `usage/mod.rs`, pero solo para mostrarla. Bastaría una lectura al minuto de ocultarla y llamar a `sleep_if_safe`, que ya cuida el texto, el sonido y las llamadas.
- *Ahorra:* hasta 4 minutos de CPU por cada pestaña pesada.

**3. Con poca memoria, dormir de a una. Esfuerzo bajo.**
Hoy `memory_is_low` duerme todas a la vez, también con el aviso leve de macOS (`crates/bruma/src/page/sleep.rs:111`). Chrome ordena por importancia, descarta y vuelve a mirar (`page_discarding_helper.cc`). Propuesta: con aviso leve, dormir la más antigua y releer `kern.memorystatus_vm_pressure_level` a los 5 segundos. Con aviso crítico, todas, como ahora.
- *Ahorra:* recargas innecesarias, no memoria.

**4. Esperar más con las pestañas a las que siempre vuelves. Esfuerzo bajo.**
Chrome cuenta las visitas y deja de descartar las frecuentes (`memory_saver_mode_policy.cc:177`). Bruma podría subir de 5 a 15 minutos después de la tercera vuelta.
- *Ahorra:* esperas al volver. Gasta algo más de memoria, así que mejor combinarla con la idea 1.

**5. Ser más estricta con batería. Esfuerzo bajo.**
Con 20% o menos, o en modo de bajo consumo, bajar el plazo de 5 minutos a 1. No hay nada sobre batería en `crates/`. WebKit ya baja solo los timers visibles en ese modo.
- *Ahorra:* energía. Conjetura hasta medirla.

**6. Dos razones más para no dormir. Esfuerzo medio.**
`busy()` revisa cámara, micrófono, pantalla completa, video flotante, inspector y sonido (`sleep.rs:410`). Falta una **conexión WebRTC sin cámara ni sonido**, como al pasar un archivo entre dos equipos, y un **Web Lock** tomado (`navigator.locks.query()`).
- *Ahorra:* nada. Evita cortar una transferencia. El Web Lock se puede consultar justo antes de dormir. WebRTC pide un script en la página, que ella podría detectar.

**7. Usar `user_scripts.webidl` como contrato.**
Si Bruma hace su propio `chrome.userScripts`, este archivo de unas 200 líneas define nombres, tipos y errores. Aquí sí vale copiar el texto. El cómo está en `webkit.md`, idea 3.

**Descartadas:**

| Idea | Por qué no |
|---|---|
| Un proceso para 2 pestañas del mismo sitio | En WebKit pide `_relatedWebView`, marcada como obsoleta, y debilita el aislamiento |
| Límite de procesos por RAM | Bruma deja viva solo la pestaña visible y las que no puede dormir |
| No cargar pestañas restauradas hasta verlas | **Ya la tiene** (`crates/bruma/src/browser/mod.rs:770`) |
| Soltar las páginas anteriores | **Ya la tiene** (`_clearBackForwardCache`) |
| Congelar por muchas pestañas, con 5 activas | Apagada en el propio Chromium. Bruma ya deja solo 1 |
| Comprimir textos | Es interno del motor, y ellos la apagan en Mac |
| Bajar a 30 cuadros por segundo | Bruma no controla el dibujo de WebKit, y macOS ya lo ajusta en bajo consumo [I] |

## Lo que no pude comprobar

- El consumo real de CEF en modo Chrome.
- Por qué Google apagó la compresión y la limpieza al congelar en Mac.
- Que `cef-rs` sea estable en Mac. Hubo un [cierre inesperado](https://github.com/tauri-apps/cef-rs/issues/456) reportado y ya cerrado.
