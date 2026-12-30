<img src="icon/bruma.svg" width="128" alt="">

# Bruma

Un browser para macOS que busca gastar la menor memoria y CPU posible. Usa el WebKit que ya trae el sistema y una interfaz nativa escrita en Rust.

Tiene pestañas que duermen cuando no las usas, bloqueo de anuncios y rastreadores, extensiones de Chrome, marcadores, pestañas privadas, modo lectura, historial, descargas, y vuelve a abrir lo que dejaste. El plan y las mediciones que lo justifican están en [docs/informe-fase-1.md](docs/informe-fase-1.md).

## Construir

Necesitas macOS 26, Xcode completo, porque `actool` no viene con las herramientas de línea de comandos, [rustup](https://rustup.rs) y Node 22 o posterior para las pruebas.

```sh
./bundle.sh              # crea build/Bruma.app
open build/Bruma.app
```

Para que los enlaces de otras apps lleguen a Bruma, usa «Hacer predeterminado» en el último paso de la bienvenida, o elígelo en Ajustes del Sistema > Escritorio y Dock > Navegador web predeterminado.

## La bienvenida

La primera vez, Bruma saluda en una pestaña con tres pasos: dónde van las pestañas y qué buscador usar, traer marcadores, y qué hace Bruma por su cuenta. Lo que eliges se aplica al momento, y «Omitir» no cambia nada más. No aparece si ya usaste Bruma ni cuando la abre un enlace. Para volver a verla: menú Bruma > Ver la bienvenida.

## Uso diario

| Atajo | Qué hace |
|---|---|
| ⌘T, ⌘W, ⇧⌘T | Abre, cierra y recupera una pestaña. Se pueden recuperar las últimas 25 |
| ⌘K | Busca entre las pestañas abiertas |
| ⇧⌘N | Abre una pestaña privada |
| ⌘L | Escribe una dirección o una búsqueda. Sugiere tus páginas y lo que otros buscan |
| ⇧⌘H | Va a la página de inicio, igual que el botón de la casa |
| ⌘D, ⇧⌘B, ⌥⌘B | Guarda la página en marcadores, muestra su barra y abre la ventana con todos |
| ⌃⌘R | Pasa al modo lectura |
| ⇧⌘C | Copia la dirección sin contraseñas ni códigos de seguimiento, como `utm_source` |
| ⌘[, ⌘] | Va a la página anterior o a la siguiente, igual que los botones laterales del mouse |
| ⌘F, ⌘G, ⇧⌘G | Busca en la página y pasa al resultado siguiente o al anterior |
| ⌘Y | Abre el historial en una pestaña, donde puedes buscar y borrar |
| ⌥⌘L | Abre las descargas en una pestaña, con su avance |
| ⌘S, ⌘P | Guarda o imprime la página |
| ⌘R | Recarga la página |
| ⌥⌘R o ⇧⌘R | Recarga la página sin usar copias guardadas |
| ⇧⌘P | Deja el video flotando sobre las otras ventanas. No ve los videos de un marco de otro sitio |
| ⌘, | Abre la configuración |
| ⌥⌘E | Abre la página de las extensiones |
| ⌃⌘U | Muestra cuánta memoria y procesador usa cada pestaña |
| ⌥⌘I | Abre el inspector web de la página |

**Al abrir Bruma vuelven las pestañas de la última vez**, dormidas menos la que estaba al frente, que es la única que se carga sola. Cada una conserva sus páginas anteriores y el lugar donde ibas. Bruma guarda los cambios cada 5 segundos, así que un cierre forzado pierde como mucho eso.

**El historial guarda un año, con una fila por dirección.** Un clic abre una página, y con ⌘ la abre en otra pestaña. Para quitar varias, márcalas con la casilla de su fila. Borrar la última hora quita entera una página que viste hoy y también ayer. No borra las cookies.

**Las descargas van a tu carpeta Descargas** con la marca de seguridad que macOS pone a los archivos de internet. Bruma pregunta antes de que una página baje un segundo archivo sin que hagas nada. Cuando llega un archivo, la lista de esta sesión se abre sola unos segundos junto a la dirección, sin quitarte el teclado. Su botón muestra el avance y la vuelve a abrir. Un clic en un archivo lo abre: un PDF en otra pestaña, y lo demás en su app. Si el archivo ya no está, o es un PDF dañado, Bruma lo dice. El botón se va cinco minutos después de la última, y si alguna falló espera a que la veas. La página de descargas recuerda los últimos 200 archivos terminados, pero nunca los de una pestaña privada. Quitarlos de la lista no borra los archivos.

**Al pasar el puntero sobre un enlace**, su dirección aparece abajo a la izquierda de la página. Si el puntero está ahí, aparece a la derecha. No muestra el usuario ni la contraseña que lleve la dirección.

**Una pestaña que suena lleva un altavoz** antes de su título. Con el clic derecho puedes silenciar esa pestaña o su sitio sin pausar la reproducción. El silencio del sitio solo afecta al host exacto: `video.ejemplo.com` no es `ejemplo.com`. Una pestaña silenciada lleva el altavoz tachado. Si el sitio está silenciado, puedes reactivar una sola pestaña mientras siga ahí. Bruma no restaura el silencio al volver a abrir, aunque recupere las pestañas. Las pestañas privadas empiezan con los sitios silenciados de las demás, y lo que decides en ellas termina con ellas.

**Los menús Archivo y Visualización** también duplican una pestaña, comparten la página, la exportan como PDF y detienen su sonido. El clic derecho en la dirección tiene «Pegar e ir». Bruma recuerda el tamaño de texto que eliges para cada sitio.

**Bruma también lee los PDF de tu Mac.** Aparece en «Abrir con» del Finder, y solo es la app predeterminada si tú la eliges. Los muestra el visor de WebKit, y Bruma no añade nada para anotar, firmar ni rellenar: lo que escribas en un formulario no queda en el archivo. La página de un PDF solo puede leer ese archivo, salvo que en la misma pestaña hayas abierto antes otra página de tu disco. Una pestaña que mostró un PDF de tu disco no recuerda sus páginas anteriores al despertar ni al volver a abrir Bruma.

**Un PDF que viene dentro de su dirección** (`data:application/pdf`) se ve en su pestaña como cualquier otro. Esa pestaña no vuelve al abrir Bruma de nuevo, porque guardarla sería guardar el documento.

**Qué queda en el disco:** las direcciones, los títulos y el texto que escribiste en campos comunes, en archivos que solo tu usuario puede leer. Bruma no guarda contraseñas. Las pestañas, los marcadores, el historial y la lista de descargas están en `~/Library/Application Support/app.bruma.Bruma`.

**Borrar lo que guardan los sitios:** el menú Historial y la ventana Configuración borran las cookies y los datos de un sitio o de todos. Lo que guardan las extensiones se queda. Una página abierta conserva lo suyo hasta que la recargas.

## Idioma

**Bruma habla español e inglés**, con las fechas y los números de cada uno. Usa el idioma del sistema: el primero de tu lista que sea español o inglés, y si no hay ninguno, inglés. En la configuración, «Idioma» elige otro y cambia al momento.

Lo que escribe macOS, como los paneles para abrir y guardar, cambia la próxima vez que abras Bruma. Los nombres ya guardados, como los de tus carpetas, se quedan igual. Los sitios siguen recibiendo los idiomas del sistema.

## Búsqueda y página de inicio

**La dirección busca con Google**, y en la configuración puedes elegir otro buscador. Mientras escribes, Bruma le manda ese texto al buscador para mostrar lo que otros buscan. Lo hace sin cookies, nunca en una pestaña privada y nunca con algo que parece una dirección. Se apaga con «Mostrar lo que otros buscan mientras escribes».

**La página de inicio es la pestaña nueva** hasta que escribas otra dirección en la configuración. Ahí también se elige con qué abre Bruma y si el botón de la casa se ve.

## Pestaña nueva

**Muestra un buscador, la hora y tus sitios**, hasta diez: primero los que fijas, después los que más visitas. Con el clic derecho o el botón «…» de cada uno lo fijas, lo cambias o lo quitas. Los iconos son los que Bruma ya vio al visitar el sitio. No los pide a la red.

**El clima está apagado hasta que eliges «Agregar el clima».** Escribes una ciudad o usas tu ubicación. Bruma le pide el dato a [Open-Meteo](https://open-meteo.com) (CC BY 4.0) con coordenadas de un solo decimal, unos 11 km, y solo cuando ves una pestaña nueva y el dato tiene más de 30 minutos.

**El fondo puede ser liso, un degradado suave o una imagen tuya.** Bruma guarda una copia de la imagen al tamaño de tu pantalla. Una imagen ocupa unos 9 MB de memoria mientras hay una pestaña nueva abierta.

Lo que eliges y la cuenta de anuncios bloqueados quedan en `newtab.json`. La ciudad queda en los ajustes.

## Marcadores

**⌘D o la estrella de la dirección guardan la página.** ⇧⌘B muestra la barra y ⌥⌘B abre la ventana con todos, donde puedes buscar, ordenar, cambiar nombres y deshacer lo que quitaste.

**Cada enlace de la barra muestra el icono de su sitio**, o un globo si todavía no lo visitaste. Si le quitas el nombre queda solo el icono. Son los iconos que Bruma ya vio al visitar cada sitio: no los pide a la red, y se quedan aunque borres el historial.

**Se traen de otro navegador** en Marcadores > Importar de otro navegador…: Safari, Chrome, Firefox, Brave, Edge, Arc, Vivaldi, Opera y Chromium, cada perfil por su nombre. Bruma busca cuáles tienes al abrir esa ventana o el último paso de la bienvenida, lee solo los marcadores de los que eliges, desde una copia que borra al terminar, y no escribe nada en ellos. Si no tenías marcadores van a la barra; si no, a una carpeta como «Importado de Chrome (Trabajo)». Traerlos otra vez solo agrega los nuevos. De Arc llegan las pestañas fijadas de cada espacio. macOS protege los de Safari: «Dar permiso…» abre su carpeta para que la elijas.

**También se importan y exportan como archivo HTML**, el formato que usan todos. Las fechas se pierden al importar.

**Se guardan en `bookmarks.json`**, sin contraseñas en las direcciones. Las direcciones `javascript:` y `data:` no se pueden guardar.

## Pestañas privadas

⇧⌘N abre una en la misma ventana, con unos lentes en la pestaña y en la dirección.

- **Nada queda en el disco**, salvo los archivos que bajas. Un cierre forzado puede dejar una descarga a medias.
- **Las privadas comparten cookies solo entre ellas.** Todo se borra al cerrar la última.
- **Las extensiones no actúan en ellas.** El bloqueo de anuncios sí.
- **Los sitios reciben audio, dibujos y pantalla con ruido**, el mismo que Safari pone en sus ventanas privadas, para que les cueste reconocer este equipo.
- No entran en grupos ni se pueden recuperar.
- Al abrir una hay un buscador, sin tus sitios ni el clima.

## Modo lectura

**⌃⌘R, o el libro que aparece en la dirección cuando la página tiene un artículo**, muestra solo el texto con sus imágenes, tablas y código. Puede ser claro, sepia, oscuro o como el sistema, con serifa o sin ella. ⌘+ y ⌘- cambian el tamaño. Al salir, la página sigue donde estaba.

El artículo se muestra sin JavaScript y sin nada que la página pueda ejecutar. Lo que la página esconde, como el texto para suscriptores, no se muestra. Los videos incrustados quedan como un enlace. Si la pestaña se duerme mientras lees, al despertarla vuelve a su página.

## Páginas que molestan

- **La dirección es la de lo que ves.** Si una página pide ir a otro sitio, la dirección no cambia hasta que ese sitio responde. Un usuario escrito antes del servidor no se muestra, y de un nombre muy largo ves el final, que dice de quién es.
- **Una página que escribió Bruma lo dice en la dirección**, con «Página de Bruma». Un sitio puede copiar su aspecto, pero no esa marca.
- **Ventanas emergentes:** una página puede abrir una por cada clic tuyo. Las demás quedan en un aviso dentro de la dirección, desde donde puedes abrirlas o permitirlas en ese sitio.
- **Preguntas de una página que no estás viendo:** esperan hasta que vuelves a ella, y su pestaña muestra un punto. Desde la segunda pregunta puedes elegir «No mostrar más».
- **Certificados propios**, como el de un router: la página de error ofrece «Entrar de todos modos». Vale solo para ese servidor y hasta que cierras Bruma, y la dirección dice «No es segura». Lo que aceptas en una pestaña privada termina con las privadas. Un sitio que exige un certificado bueno, como un banco, no ofrece ese botón.

## Pestañas y grupos

**Las pestañas van arriba, sobre la dirección, o a un costado de la página.** Se elige en la configuración o en el menú Visualización, y vale también para la próxima vez. El ancho de la columna se cambia arrastrando su borde, y Bruma lo recuerda.

**Un grupo junta pestañas con un nombre y uno de nueve colores.** El clic derecho en una pestaña crea un grupo, la mete en otro o la saca. Un clic en el nombre del grupo oculta sus pestañas o las muestra. El clic derecho en el nombre permite editarlo, desagruparlo o cerrarlo. Los grupos vuelven al abrir Bruma.

**Arrastrar cambia el orden.** Una pestaña entra en el grupo donde la sueltas, y un grupo se arrastra entero desde su nombre. Escape cancela.

**Cada pestaña muestra el icono de su sitio**, o un globo si no tiene. Las pestañas que Bruma recupera al abrirse muestran el globo hasta que las despiertas.

## Bloqueo de anuncios

Bruma baja EasyList, EasyPrivacy y EasyList Spanish la primera vez que se abre y las renueva cada 4 días. Hasta que termina esa primera descarga los anuncios se ven. Tarda unos 10 segundos, y hasta un minuto con el equipo ocupado. Si una lista falla en esa primera vez, Bruma bloquea con las que llegaron y vuelve a pedirlas todas a los 10 minutos, y espera el doble cada vez que siga faltando alguna. Si no llega ninguna, reintenta a los 2 segundos y espera el doble cada vez, hasta 10 minutos. El escudo que está junto a la dirección lo apaga en el sitio que estás viendo.

Los anuncios de YouTube vienen dentro de la respuesta que dice cómo ver el video, así que ninguna regla por dirección los detiene. Bruma los saca de esa respuesta en la propia página (`crates/bruma-blocking/src/scriptlets.js`), desde la primera visita y sin esperar a las listas. Si un video venía con anuncios, lo pide otra vez como una vista previa: sin eso YouTube deja la pantalla en espera varios segundos. Las reglas propias están en `crates/bruma-blocking/src/scriptlets.txt`, y las listas de uBlock Origin agregan las más nuevas. Una lista solo elige entre lo que Bruma ya sabe hacer y solo para YouTube; nunca trae código.

La conversión de las listas ocurre en un proceso aparte (`bruma --update-lists`) porque deja unos 170 MB ocupados en el proceso que la hace.

## Pestañas dormidas

Solo la pestaña que estás viendo queda siempre despierta. Las demás se duermen tras 5 minutos sin uso: su página y su proceso desaparecen, y vuelven cuando las despiertas. Con 15 pestañas sin uso, 14 duermen. En Configuración puedes elegir otro tiempo. Si a macOS le empieza a faltar memoria, se duermen de a una por segundo, primero la que más pesa, hasta que deje de faltar. Si la situación es crítica, se duermen todas las que pueden a la vez.

**Seleccionar una pestaña dormida no la carga.** En su lugar ves cómo estaba la página la última vez, bajo una niebla que se abre al pasar el puntero, y hace cuánto se durmió. La dirección dice «Dormida». Un clic en cualquier parte, Retorno, Espacio o Recargar la despiertan donde ibas. También se carga si escribes otra dirección en ella, la duplicas o la reabres. La imagen está solo en la memoria, nunca en el disco. Las pestañas privadas, las que vuelven al abrir Bruma y las que se duermen por falta de memoria muestran el título y la dirección en su lugar.

No se duerme una pestaña con texto escrito sin enviar, tampoco si quedó en una de las dos páginas anteriores, con sonido, cámara o micrófono, en pantalla completa, con el inspector abierto, cargando, o que muestra la respuesta a un formulario enviado. Tampoco una ventana que abrió otra página mientras las dos puedan hablarse, porque así funcionan muchos inicios de sesión. Bruma tampoco reenvía un formulario sin preguntarte.

**Las páginas anteriores de una pestaña también salen de la memoria**, con el mismo tiempo. Sin eso WebKit conserva las dos últimas con sus procesos. Al volver atrás, la página se carga de nuevo en el lugar donde ibas. Se conservan las que tienen texto escrito o responden a un formulario.

**La ventana Consumo (⌃⌘U) muestra lo que usa cada pestaña y cada extensión**, y permite dormir una pestaña sin esperar ese tiempo. Si algo se perdería, Bruma la deja despierta y dice por qué. Dos pestañas del mismo sitio pueden compartir un proceso. Entonces la cifra aparece en una sola y la otra dice dónde se cuenta. La ventana solo mide mientras está a la vista. Si abres Bruma desde una terminal, macOS atribuye parte de sus procesos a la terminal, y la ventana avisa que el total está incompleto.

## Ajustes por sitio

El escudo abre un panel con tres interruptores para el sitio que estás viendo y sus subdominios:

- **Bloquear anuncios.**
- **Mantener despierto:** sus pestañas nunca se duermen.
- **Permitir ventanas:** las que el sitio abre sin que hagas nada.

Cambiar un ajuste vuelve a cargar la página. Si escribiste algo que se perdería, Bruma pregunta antes.

La ventana Configuración muestra todos los sitios con ajustes y permite quitarlos. Quedan en `settings.json`, en la misma carpeta que las pestañas.

## Cómo se presenta Bruma

Bruma dice su nombre, y dice lo mismo a todos los sitios:

`Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7; Bruma/0.1.0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.6 Safari/605.1.15`

`Version` y `Safari` indican qué WebKit usa. Sin ellos, WhatsApp, Slack y Canva lo rechazan. El nombre va en el primer paréntesis porque WhatsApp también rechaza un nombre que no conoce al final. Solo las páginas de las extensiones ven a Chrome, porque están hechas para él.

## Extensiones

**La página `bruma://extensions` (⌥⌘E) instala, apaga y quita las extensiones de Chrome**, y muestra lo que puede hacer cada una y la memoria que usa. Se instalan desde la Chrome Web Store, desde un archivo `.zip` o `.crx`, o desde su carpeta. Antes de instalar, Bruma dice qué va a poder hacer la extensión. Una apagada no gasta memoria. Quitarla borra también sus datos.

**El botón de la Chrome Web Store instala y quita la extensión que muestra su página.** Si Google cambia la página y ese botón deja de servir, la pieza de puzle al final de la dirección hace lo mismo.

- **Bruma solo instala lo que la tienda firmó.** Comprueba la firma antes de abrir el paquete, y tampoco acepta una versión más antigua que la que tienes. De un archivo `.crx` que eliges tú comprueba que lo firmó el dueño de esa extensión, aunque no venga de la tienda. Un `.zip` o una carpeta no llevan firma, y por eso no pueden reemplazar a una extensión que sí la tiene.
- **Google recibe la identidad de la extensión que instalas**, y nada tuyo aparte de la conexión: la pregunta y la descarga van sin cookies. La página de la tienda solo sabe si tienes la extensión que muestra, no cuáles son las demás. En una pestaña privada no sabe nada ni puede instalar.
- **Todavía no se actualizan solas.** Para actualizar una, instala el archivo nuevo encima, o quítala y vuelve a instalarla desde la tienda, lo que borra sus datos.
- La tienda sigue recomendando Chrome en sus avisos. Puedes cerrarlos.

**La pieza de puzle de la barra tiene todas las que están activas.** Aparece cuando instalas la primera. Desde ahí las usas o fijas su botón en la barra. Una nueva empieza sin fijar. En una pestaña privada no funcionan, y el botón lo dice.

| Extensión | ¿Sirve? |
|---|---|
| uBlock Origin Lite, Dark Reader, SponsorBlock, Bitwarden | Sí |
| Vimium, Refined GitHub, JSONVue, I still don't care about cookies | Sí |
| OneTab | Sí, sin los grupos |
| Google Translate | En parte |
| Proton Pass | Abre hasta el inicio de sesión. No probé una cuenta |
| Return YouTube Dislike | No muestra el número |
| Stylus, Violentmonkey, Tampermonkey, uBlock Origin clásico | No |

Las versiones y lo que se comprobó de cada una están en la sección 2.4 del [informe](docs/informe-fase-1.md).

**Pueden mostrar notificaciones de macOS**, con el nombre de la extensión. macOS te pide permiso la primera vez que una lo intenta, no antes. Todavía no hay atajos de teclado de extensiones, ni opciones en el menú de su botón, ni actualización automática. Al abrir Bruma, la primera página a veces carga antes de que WebKit aplique las reglas de red de una extensión. El bloqueo propio de Bruma no tiene ese retraso.

Las extensiones corren sobre el soporte de WebKit. `compat.js`, `bridge.js` y `worker.js` agregan lo que Chrome tiene y WebKit no. `bridge.js` le pide a Bruma lo que WebKit no puede hacer: notificaciones y páginas ocultas. Bruma no toca los programas de la extensión. En su copia del paquete cambia tres cosas: qué se carga primero, un permiso de red que Chrome da por hecho, y las reglas que WebKit aplicaría a todos los sitios aunque sean solo para algunos.

## Probar

```sh
cargo test                       # lo que no depende de la interfaz de macOS, de todos los paquetes
./bench/setup.sh                 # una vez: compila los medidores y baja las páginas de prueba
node --test --test-concurrency=3 'tests/*.test.mjs'   # maneja la app real, un minuto o dos
node bench/gate.mjs              # presupuesto de rendimiento, unos 12 minutos
node bench/frames.mjs <binario> <binario>  # cuánto tarda en verse una página al volver a ella, por turnos
node bench/pairs.mjs <binario> <binario>   # la memoria de dos versiones por turnos, unos 2 minutos

cargo build --release --example verdicts
node bench/blocking.mjs          # compara con el motor de Brave, unos 40 segundos
node bench/extensions.mjs <paquetes> [cuenta.json]   # usa las cuatro extensiones reales, menos de un minuto
node bench/extensions-memory.mjs <paquetes>          # su memoria en uso y en reposo, unos 9 minutos
cargo run --release --example history -- <carpeta nueva> 100000   # el historial con 100.000 páginas
```

`gate.mjs` termina con error si la mediana pasa un límite, o si lo pasa el p95 al volver a una pestaña. Los límites están en ese archivo. Abre ventanas mientras mide y no debes taparlas, porque una página oculta trabaja menos. Con `HIDDEN=1` no muestra nada.

## Dónde está cada cosa

| Carpeta | Contenido |
|---|---|
| `crates/` | El código, en cinco paquetes de Rust |
| `bench/` | Medidores, páginas de prueba y presupuesto |
| `tests/` | Lo que una persona puede observar en la app real |
| `icon/` | El ícono. `python3 icon/draw.py` lo dibuja de nuevo en todos sus tamaños |
| `locales/` | Lo que macOS dice en nombre de Bruma, como el permiso para usar la cámara |
| `research/` | Experimentos que justifican las decisiones, como la [comparación de motores](docs/motores.md). No es producto |
| `vendor/` | Código de otros, sin cambios |

| Paquete | Qué hace | De qué depende |
|---|---|---|
| [`bruma-core`](crates/bruma-core) | Lo que Bruma sabe y decide: direcciones, pestañas, sesión, historial, marcadores y ajustes | De nada de la ventana ni de WebKit |
| [`bruma-blocking`](crates/bruma-blocking) | Convierte las listas de filtros en reglas de WebKit y saca los anuncios que un sitio mezcla con su contenido | `bruma-core` y `adblock` |
| [`bruma-extensions`](crates/bruma-extensions) | Lee, revisa y guarda los paquetes de las extensiones | `bruma-core` |
| [`bruma-paint`](crates/bruma-paint) | Muestra lo que dibuja GPUI sin usar la GPU | `gpui` |
| [`bruma`](crates/bruma) | La app: la ventana, las pestañas y lo que se ve en ellas | De los cuatro anteriores |

Dentro de [`crates/bruma/src`](crates/bruma/src) hay una carpeta por tema, y la primera línea de cada archivo dice qué hace:

- **`browser/`** es dueño de la ventana. `command.rs` nombra cada orden y `run.rs` la ejecuta, venga del menú, de un botón o de una prueba.
- **`window/`** es lo que rodea a la página: la dirección, las sugerencias y sus botones. **`strip/`** es la tira de pestañas.
- **`welcome/`** es la bienvenida: sus tres pasos, sus dibujos y el navegador predeterminado.
- **`start/`** es la pestaña nueva: el buscador, los sitios, el clima y el fondo.
- **`page/`** es una pestaña y todo lo que su página le pide a la persona. `sleep.rs` la duerme y `reopen.rs` la devuelve.
- **`bookmarks/`, `history/`, `downloads/`, `extensions/`, `reader/`, `private/`, `sites/`, `settings/` y `usage/`** tienen cada función completa, con sus ventanas.
- **`ui/`** son las piezas que se repiten: botones, campos, filas y formas. Los colores y los tamaños están en [`bruma-core/src/theme.rs`](crates/bruma-core/src/theme.rs), en claro y en oscuro, y todo lo demás los toma de ahí.
- **`language.rs`** elige el idioma y vuelve a escribir lo que está abierto.
- **`automation/`** es la puerta de las pruebas.

Dos reglas que el código hace cumplir: `bruma-core` no puede usar AppKit ni WebKit, y todo lo que se escribe en el disco sobre una pestaña pasa por `lasting.rs`, que una pestaña privada no cruza.

**Los textos** están en la carpeta `locales` de cada paquete, un archivo por tema. Para agregar uno, escribe la frase completa en los dos idiomas:

```yaml
# crates/bruma/locales/downloads.yml
  more:
    es: "¿Permitir que %{site} descargue más archivos?"
    en: "Allow %{site} to download more files?"
```

En el código, `t!("downloads.more", site = name)` da el texto y `say!` lo da como lo recibe AppKit. Si cambia con una cantidad, el texto tiene `one` y `other`, y se pide con `many!("history.remove", count)`. `cargo test -p bruma-core --test texts` falla si falta un idioma, si sobra un texto, si el código pide uno que no existe o si quedó uno escrito en el código.

Las pruebas usan `bruma --automation`, que recibe una orden por línea y responde en JSON. Ese modo nunca usa tus datos: guarda las sesiones solo en memoria. Tampoco te quita el teclado ni tapa tus ventanas: las suyas quedan debajo del fondo de escritorio. Con `front: true` se abre al frente, como hacen las pruebas de rendimiento. Habla español, salvo que la prueba pida otro idioma.

## Código de otros

| Qué | Licencia | Cómo llega |
|---|---|---|
| [Readability](https://github.com/mozilla/readability) 0.6.0, de Mozilla | Apache-2.0 | En `vendor/readability`, dentro de la app, con dos cambios de Bruma que su cabecera explica |
| [GPUI](https://github.com/zed-industries/gpui) 0.3, de Zed | Apache-2.0 | Biblioteca de Rust |
| [adblock-rust](https://github.com/brave/adblock-rust), de Brave | MPL-2.0 | Biblioteca de Rust |
| [EasyList, EasyPrivacy y EasyList Spanish](https://easylist.to/pages/licence.html) | GPLv3 o CC BY-SA | Cada persona las baja al abrir Bruma. No vienen en la app |
| [Filtros de uBlock Origin](https://github.com/uBlockOrigin/uAssets) | GPLv3 | Cada persona los baja al abrir Bruma, y solo se usan sus reglas de YouTube. No vienen en la app |

Varias ideas vienen de [Emblem](https://github.com/KJ-AIML/emblem), un browser hecho con GPUI. No se copió código. La sección 8 del informe dice cuáles y por qué.
