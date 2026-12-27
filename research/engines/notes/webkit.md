# WebKit para Bruma: qué falta usar y si conviene compilar uno propio

Leí dos versiones. No compilé ni abrí browsers.

- **`26.6`**: tag [`WebKit-7624.5.1.11.3`](https://github.com/WebKit/WebKit/tree/WebKit-7624.5.1.11.3). Coincide con el WebKit de este Mac (`21624.5.1.11.3`).
- **`main`**: [`55c85b6b4c38`](https://github.com/WebKit/WebKit/tree/55c85b6b4c38d3efaafd44f5920abad5a3044f7b), 26-12-2026.

**[L]** leído en código, **[C]** citado, **[I]** inferido, **[M]** consultado en este Mac. Las rutas parten de `Source/`.

## Veredicto

1. **Quedarse con el WebKit del sistema.** Compilar uno propio en macOS pierde la suspensión de procesos en segundo plano, que es justo lo que Bruma busca.
2. **La prueba de la fase 1 que descartó congelar midió demasiado pronto.** WebKit espera 8 minutos antes de suspender una pestaña oculta. La prueba leyó a los 14 segundos. Hay que repetirla.
3. **`chrome.userScripts` se puede hacer en Bruma**, sin tocar WebKit. El bloqueo con `webRequest` no.

## 1. La suspensión que Bruma no llega a usar

**Cómo funciona [L]:**

- Al ocultarse una página, WebKit la mantiene corriendo con el motivo «View was recently visible» (`26.6: WebKit/UIProcess/WebProcessActivityState.cpp:158-167`).
- El plazo es de **8 minutos** (`26.6: WebKit/UIProcess/WebProcessPool.cpp:2814-2821`). En `7625`, `7626` y `main` bajó a 4.
- Al vencer, el proceso libera memoria y queda detenido. Tira imágenes decodificadas, cachés de estilo y código JIT, y corre el recolector de basura (`26.6: WebKit/WebProcess/WebProcess.cpp:1836-1844`; `main: WebCore/page/MemoryRelease.cpp`).

**Por qué importa:**

- Bruma duerme las pestañas a los 5 minutos, así que esta suspensión casi nunca ocurre [I].
- `research/bench/idle.mjs` espera 6 segundos, mide 8 y termina. Las cuatro políticas dieron lo mismo porque ninguna había empezado a actuar [I]. La conclusión «Congelar no aportó» del informe (sección 2.6) no está probada.
- El plazo se cambia con una preferencia de la app, `DebugWebProcessSuspensionDelay`, en segundos [L].

Una app debe estar enlazada con un SDK reciente para que la suspensión sea completa (`main: WebKit/Shared/WebPreferencesDefaultValues.cpp:200-229`) [L]. Bruma usa el SDK 27.3 [M].

## 2. Procesos y memoria

- **Un proceso por pestaña, más uno de red y uno de GPU.** Los iframes de otro sitio van en el mismo proceso: `SiteIsolationEnabled` está apagado en este Mac [M] y es `unstable` en `main` [L]. Gasta menos que Chromium y aísla menos.
- **Caché de procesos:** hasta 32, pero solo si la app la pide (`usesWebProcessCache`, falso por defecto) [L]. Bruma no la pide, y está bien así.
- **Caché de recursos:** 128 MB por proceso como máximo en modo browser, y 96 MB en los otros (`main: WebKit/Shared/CacheModel.cpp`) [L].
- **Páginas anteriores:** 2 por la misma tabla. Bruma ya las suelta.
- **Límites propios de WebKit:** revisa cada 30 segundos y solo cierra un proceso oculto desde unos 4 GB (`main: WTF/wtf/MemoryPressureHandler.cpp:55,114,125`) [L]. No protege a un equipo de 8 GB [I].
- **Timers ocultos:** 1 vez por segundo (`main: WebCore/page/DOMTimer.h:54`) [L].

## 3. Extensiones: qué existe

| API | macOS 26.6 (instalado) | `7626` (rama siguiente) | `main` |
|---|---|---|---|
| `action`, `alarms`, `commands`, `cookies`, `menus`, `permissions`, `scripting`, `storage`, `tabs`, `windows`, `webNavigation`, `declarativeNetRequest`, `devtools`, `i18n`, `runtime` | Sí | Sí | Sí |
| `webRequest` | Solo mirar | Solo mirar | Solo mirar |
| `offscreen` | No | **Sí, encendida** | **Sí, encendida** |
| `notifications` | Solo en pruebas | No encendida | **Hecha, apagada** |
| `sidePanel`, `sidebarAction` | No se compila | No se compila | No se compila |
| `bookmarks` | No se compila | No se compila | No se compila |
| `userScripts`, `downloads`, `history`, `identity`, `idle`, `management`, `privacy`, `storage.managed` | No | No | No |

Fuentes [L]: `WebKit/WebProcess/Extensions/Interfaces/WebExtensionAPINamespace.idl` en cada versión; `main: WTF/wtf/PlatformEnableCocoa.h:1164-1194`; `main: WTF/Scripts/Preferences/UnifiedWebPreferences.yaml:7847-7881`; `main: .../API/WebExtensionAPINamespace.cpp:72,102,113`.

- **`offscreen`** se agregó en agosto de 2026 ([PR 71091](https://github.com/WebKit/WebKit/pull/71091)). **`notifications`**, entre septiembre y octubre ([`e7fcdaa2dc`](https://github.com/WebKit/WebKit/commit/e7fcdaa2dc)). WebKit le entrega el aviso a la app por un delegado privado.
- **`webRequest` descarta la opción `blocking` sin avisar.** Solo conserva `requestBody`, `requestHeaders` y `responseHeaders` (`main: .../API/Cocoa/WebExtensionAPIWebRequestEventCocoa.mm:83-87`) [L]. Por eso uBlock Origin clásico carga y no bloquea.
- **No encontré plan público de Apple para `userScripts`.** No está en el `.idl` ni en la lista de permisos (`main: WebKit/Shared/Extensions/WebExtensionPermission.cpp`) [L], ni entre los PR que busqué. Apple sí apoya mejoras a esa API en el [grupo de estándares](https://github.com/w3c/webextensions/issues/606) [C].
- **MV2 y MV3:** acepta ambas [L].

## 4. ¿Compilar un WebKit propio?

**Permitiría agregar las API. No conviene.**

| Qué | Dificultad con código propio | ¿Hace falta? |
|---|---|---|
| `offscreen`, `notifications`, `sidePanel` | Baja. El código está, se enciende | No. Bruma ya hace las dos primeras |
| `userScripts` | Media. `scripting.registerContentScripts` ya guarda scripts dinámicos y mundos aislados [L] | No. Se puede hacer fuera, idea 3 |
| `webRequest` bloqueante | Alta. El proceso de red tendría que esperar la respuesta de la extensión en cada petición [I] | Es la única que lo exige |

El bloqueo con `webRequest` también costaría memoria: la extensión tendría que seguir viva mientras navegas [I].

**Costos:**

- **Se pierde la suspensión.** `USE_RUNNINGBOARD` en Mac exige el SDK interno de Apple (`main: WTF/wtf/PlatformUse.h:335-336`; `26.6`: línea 319) [L]. Un WebKit compilado fuera de Apple no detiene pestañas ocultas por esta vía [I].
- **Tamaño.** El WebKit de Playwright para Mac arm64 pesa [85 MB comprimido](https://cdn.playwright.dev/dbazure/download/playwright/builds/webkit/2417/webkit-mac-26-arm64.zip) [C]. El proyecto zer0 midió 387 MB dentro de la app para dos arquitecturas, y estima la mitad para una ([ADR 5](https://github.com/thezer0com/zer0/blob/928b9c88307e28dda9c573d59d087db708057748/docs/adr/0005-we-build-webkit-from-source-and-embed-it.md)) [C]. Tampoco se compartiría en memoria el código que macOS ya tiene cargado [I].
- **Compilación.** 35 minutos en un M4 Max y 41 GB de disco. Pide Xcode completo y las herramientas de Metal ([zer0](https://github.com/thezer0com/zer0/blob/928b9c88307e28dda9c573d59d087db708057748/scripts/webkit/README.md)) [C].
- **Permisos.** Los procesos de WebKit llevan permisos `com.apple.private.*` que solo Apple firma, activados con `WK_USE_RESTRICTED_ENTITLEMENTS` (`main: WebKit/Scripts/process-entitlements.sh:14-24,230-283`) [L]. El JIT sí es público (`com.apple.security.cs.allow-jit`). Para notarizar, zer0 concluye que hace falta permitir variables `DYLD_*`, lo que debilita la app [C]. Un motor propio no resuelve el permiso de passkeys [I].
- **Seguridad, el costo mayor.** Cada falla pasa a ser tarea de Bruma. Orion envía su propio WebKit: el 22-12-2026 publicó de una vez [104 correcciones](https://orionbrowser.com/updates/orion-release-notes.html), de Safari 26.3 a 27.2 [C]. Tiene un equipo detrás.
- **Licencia.** WebCore y JavaScriptCore son LGPL 2.1 en parte, y el resto BSD. Hay que publicar los cambios a la parte LGPL y permitir reemplazarla [I].

**Qué me haría cambiar:** que `webRequest` bloqueante sea intocable. Aun así, antes miraría los scripts y reglas que Bruma ya inyecta.

## 5. Embeber, seguridad y funciones

- **Embeber:** API pública de Apple, sin peso extra y con ventana propia. Bruma ya lo hace con `objc2`.
- **Parches:** llegan con macOS. Con Safari 27.2 (tag `7625`) la espera baja sola de 8 a 4 minutos [L].
- **Faltan:** Widevine, notificaciones push y passkeys sin el permiso de Apple (informe, secciones 2.7 y 6). Lo demás de la lista del encargo ya funciona en Bruma.

## 6. Ideas para Bruma, por valor y esfuerzo

Busqué cada una en `crates/`. Ninguna está. Todos los nombres existen en `26.6`. Ninguna copia código de WebKit: son llamadas a lo que macOS ya trae.

**1. Suspender antes de dormir. Pocas líneas, es la más valiosa.**
Al iniciar, antes de crear la primera página, guardar `DebugWebProcessSuspensionDelay` en las preferencias de la app con 20 a 30 segundos. El valor se lee una sola vez.
- *Ahorro:* CPU casi cero y menos memoria entre el segundo 30 y el minuto 5, sin perder el estado de JavaScript. También alcanza a las pestañas que Bruma no puede dormir, como las que tienen texto sin enviar. Inferido, sin medir.
- *Prueba:* `defaults write app.bruma.Bruma DebugWebProcessSuspensionDelay -int 20`, 10 pestañas con timers, leer a los 60 segundos.
- *Riesgo:* un chat oculto deja de actualizar su título. Es una preferencia de depuración y Apple puede quitarla. Revisar que `brumaUnsent()` despierte bien la página.

**2. Frenar los timers ocultos. Una línea.**
`_setHiddenPageDOMTimerThrottlingAutoIncreases:` en `WKPreferences` (`26.6: WKPreferencesPrivate.h:95`). El intervalo crece desde 1 segundo hasta 20 por cada pestaña oculta. WebKit lo calculó para quedar bajo 1% de CPU (`26.6: WebProcessPool.cpp:2049-2060`) [L].
- *Ahorro:* CPU en el tramo en que la pestaña aún no está suspendida. Diseño de ellos, sin medición publicada. Sirve de respaldo si la idea 1 falla.

**3. `chrome.userScripts` en Bruma. Esfuerzo medio, la API que más extensiones abriría.**
Bruma ya tiene el puente que usa para `notifications` y `offscreen` (`bruma-extensions/src/bridge.js`). Faltan `register`, `update`, `unregister`, `getScripts` y `configureWorld`. Cada script se convierte en un `WKUserScript` con su `WKContentWorld`.
- El filtro por sitio existe: `_initWithSource:…includeMatchPatternStrings:excludeMatchPatternStrings:…` (`26.6: WKUserScriptPrivate.h:35`) [L].
- *Riesgo:* un script de usuario puede leer cualquier página. Debe pedir un permiso aparte, como en Chrome. No garantiza que Tampermonkey arranque: puede faltarle algo más.

**4. Suspender más rápido con poca memoria. Esfuerzo medio.**
`suspendsWebProcessesAggressivelyOnMemoryPressure` baja la espera a 10 segundos cuando macOS avisa (`26.6: WebProcessPool.cpp:2777-2838`) [L]. Exige que Bruma cree su propio `WKProcessPool` con `_WKProcessPoolConfiguration` y use el mismo en todas las páginas y extensiones.
- *Ahorro:* protege las pestañas que `memory_is_low` no puede dormir. Si la idea 1 funciona, aporta poco.

**5. Aviso cuando una página pasa cierto tamaño. Esfuerzo medio, usa el mismo pool.**
`memoryFootprintNotificationThresholds` y el aviso `didExceedMemoryFootprintThreshold` del almacén de datos (`26.6: _WKWebsiteDataStoreDelegate.h:74`) [L]. Permite dormir primero lo pesado o avisar «esta pestaña pasó 1 GB». Calza con la idea de mostrar y limitar el consumo.
- *Límite:* informa el dominio, no la pestaña. Hay que cruzarlo con los datos de `usage`.

**6. Tope de CPU para sitios que nunca duermen. Una línea, solo para ellos.**
`_setCPULimit:` en la configuración (`26.6: WKWebViewConfigurationPrivate.h:130`). Si una página oculta lo supera en 8 minutos, WebKit la suspende.
- *Riesgo:* si tiene un service worker corriendo, la **cierra** (`26.6: WebProcessProxy.cpp:2299-2337`) [L]. No usarlo con texto sin enviar.

**7. Dejar paso a lo nativo. Mantenimiento.**
Cuando llegue la versión con `offscreen`, Bruma debe comprobar si existe antes de poner el suyo, y luego borrar `offscreen.rs`. Lo mismo con `notifications`.

**Descartadas:**

| Idea | Por qué no |
|---|---|
| `_suspendPage:` | Solo detiene la página. No libera memoria del proceso y corta el vínculo con las ventanas que abrió (`main: WebPage.cpp:5481-5495`) |
| `usesWebProcessCache` | Gasta más memoria para navegar más rápido |
| `_relatedWebView`, un proceso para varias pestañas | Marcada como obsoleta y debilita el aislamiento |
| `usesSingleWebProcess` | Una falla cerraría todas las pestañas |
| Encender `SiteIsolation` | Agrega procesos y es inestable |

## Lo que no pude comprobar

- Cuánta memoria libera de verdad la suspensión. Es la medición más importante que falta.
- Si FairPlay funciona en un WebKit compilado fuera de Apple.
- En qué versión de macOS saldrá `7626`.
