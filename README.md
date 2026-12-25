# Bruma

Un browser para macOS que busca gastar la menor memoria y CPU posible. Usa el WebKit que ya trae el sistema y una interfaz nativa escrita en Rust.

Tiene pestañas que duermen cuando no las usas, bloqueo de anuncios y rastreadores, extensiones de Chrome, historial, descargas, y vuelve a abrir lo que dejaste. El plan y las mediciones que lo justifican están en [docs/informe-fase-1.md](docs/informe-fase-1.md).

## Construir

Necesitas macOS 26, las herramientas de línea de comandos de Xcode, [rustup](https://rustup.rs) y Node 22 o posterior para las pruebas.

```sh
./bundle.sh              # crea build/Bruma.app
open build/Bruma.app
```

Para que los enlaces de otras apps lleguen a Bruma, elígelo en Ajustes del Sistema > Escritorio y Dock > Navegador web predeterminado.

## Uso diario

| Atajo | Qué hace |
|---|---|
| ⌘T, ⌘W, ⇧⌘T | Abre, cierra y recupera una pestaña. Se pueden recuperar las últimas 25 |
| ⌘L | Escribe una dirección o una búsqueda. Sugiere páginas que ya visitaste |
| ⌘F, ⌘G, ⇧⌘G | Busca en la página y pasa al resultado siguiente o al anterior |
| ⌘Y | Muestra el historial, donde puedes buscar y borrar |
| ⌥⌘L | Muestra las descargas, con su avance |
| ⌘S, ⌘P | Guarda o imprime la página |
| ⌘, | Abre la configuración |
| ⌃⌘U | Muestra cuánta memoria y procesador usa cada pestaña |
| ⌥⌘I | Abre el inspector web de la página |

**Al abrir Bruma vuelven las pestañas de la última vez**, dormidas menos la que estaba al frente. Cada una conserva sus páginas anteriores y el lugar donde ibas. Bruma guarda los cambios cada 5 segundos, así que un cierre forzado pierde como mucho eso.

**El historial guarda un año, con una fila por dirección.** Borrar la última hora quita entera una página que viste hoy y también ayer. No borra las cookies.

**Las descargas van a tu carpeta Descargas** con la marca de seguridad que macOS pone a los archivos de internet. Bruma pregunta antes de que una página baje un segundo archivo sin que hagas nada. La lista se vacía al salir, los archivos no.

**Qué queda en el disco:** las direcciones, los títulos y el texto que escribiste en campos comunes, en archivos que solo tu usuario puede leer. Bruma no guarda contraseñas. Las pestañas y el historial están en `~/Library/Application Support/app.bruma.Bruma`.

## Pestañas y grupos

**Las pestañas van arriba, sobre la dirección, o a un costado de la página.** Se elige en la configuración o en el menú Visualización, y vale también para la próxima vez. El ancho de la columna se cambia arrastrando su borde, y Bruma lo recuerda.

**Un grupo junta pestañas con un nombre y uno de nueve colores.** El clic derecho en una pestaña crea un grupo, la mete en otro o la saca. Un clic en el nombre del grupo oculta sus pestañas o las muestra. El clic derecho en el nombre permite editarlo, desagruparlo o cerrarlo. Los grupos vuelven al abrir Bruma.

**Arrastrar cambia el orden.** Una pestaña entra en el grupo donde la sueltas, y un grupo se arrastra entero desde su nombre. Escape cancela.

## Bloqueo de anuncios

Bruma baja EasyList, EasyPrivacy y EasyList Spanish la primera vez que se abre y las renueva cada 4 días. Hasta que termina esa primera descarga los anuncios se ven. Tarda unos 10 segundos, y hasta un minuto con el equipo ocupado. El escudo que está junto a la dirección lo apaga en el sitio que estás viendo.

La conversión de las listas ocurre en un proceso aparte (`bruma --update-lists`) porque deja unos 170 MB ocupados en el proceso que la hace.

## Pestañas dormidas

Solo la pestaña que estás viendo queda siempre despierta. Las demás se duermen tras 5 minutos sin uso: su página y su proceso desaparecen, y vuelven al mostrarla. Con 15 pestañas sin uso, 14 duermen. En Configuración puedes elegir otro tiempo. Si el sistema se queda sin memoria, se duermen todas las que pueden sin esperar.

No se duerme una pestaña con texto escrito sin enviar, con sonido, cámara o micrófono, en pantalla completa, con el inspector abierto, cargando, o que muestra la respuesta a un formulario enviado. Tampoco una ventana que abrió otra página mientras las dos puedan hablarse, porque así funcionan muchos inicios de sesión. Bruma tampoco reenvía un formulario sin preguntarte.

**La ventana Consumo (⌃⌘U) muestra lo que usa cada pestaña y cada extensión**, y permite dormir una pestaña sin esperar ese tiempo. Si algo se perdería, Bruma la deja despierta y dice por qué. Dos pestañas del mismo sitio pueden compartir un proceso. Entonces la cifra aparece en una sola y la otra dice dónde se cuenta. La ventana solo mide mientras está a la vista. Si abres Bruma desde una terminal, macOS atribuye parte de sus procesos a la terminal, y la ventana avisa que el total está incompleto.

## Ajustes por sitio

El escudo abre un panel con tres interruptores para el sitio que estás viendo y sus subdominios:

- **Bloquear anuncios.**
- **Mantener despierto:** sus pestañas nunca se duermen.
- **Presentarse como Chrome:** para un sitio que rechaza a Bruma por su nombre. Solo cambia el user agent, así que un sitio que revisa otras funciones de Chrome igual lo nota.

Cambiar un ajuste vuelve a cargar la página. Si escribiste algo que se perdería, Bruma pregunta antes.

La ventana Configuración muestra todos los sitios con ajustes y permite quitarlos. Quedan en `settings.json`, en la misma carpeta que las pestañas.

Bruma puede traer ajustes propios para sitios que no funcionan sin ellos, cada uno con su motivo y su fecha de revisión, en `quirks.rs`. Hoy no trae ninguno: de 39 sitios probados, ninguno rechazó a Bruma. Lo que decidas tú va primero.

## Extensiones

El menú Extensiones instala una extensión de Chrome desde un archivo `.zip` o `.crx`, o desde su carpeta. Antes de instalarla, Bruma dice qué va a poder hacer. Su botón aparece en la barra. La ventana Extensiones muestra la memoria que usa cada una y permite apagarla o quitarla. Una extensión apagada no gasta memoria. Quitarla borra también sus datos. Para actualizarla, instala el archivo nuevo encima.

Probadas: uBlock Origin Lite, Dark Reader, SponsorBlock y Bitwarden. Todavía no hay atajos de teclado de extensiones, ni opciones en el menú de su botón, ni actualización automática. Al abrir Bruma, la primera página a veces carga antes de que WebKit aplique las reglas de red de una extensión. El bloqueo propio de Bruma no tiene ese retraso.

Las extensiones corren sobre el soporte de WebKit. `compat.js` y `worker.js` agregan lo que Chrome tiene y WebKit no. Bruma no toca los programas de la extensión. En su copia del paquete cambia tres cosas: qué se carga primero, un permiso de red que Chrome da por hecho, y las reglas que WebKit aplicaría a todos los sitios aunque sean solo para algunos.

## Probar

```sh
cargo test                       # lo que no depende de la interfaz de macOS
./bench/setup.sh                 # una vez: compila los medidores y baja las páginas de prueba
node --test --test-concurrency=3 'tests/*.test.mjs'   # maneja la app real, unos 30 segundos
node bench/gate.mjs              # presupuesto de rendimiento, unos 5 minutos
node bench/pairs.mjs <binario> <binario>   # la memoria de dos versiones por turnos, unos 2 minutos

cargo build --release --example verdicts
node bench/blocking.mjs          # compara con el motor de Brave, unos 40 segundos
node bench/extensions.mjs <paquetes> [cuenta.json]   # usa las cuatro extensiones reales, menos de un minuto
node bench/extensions-memory.mjs <paquetes>          # su memoria en uso y en reposo, unos 9 minutos
cargo run --release --example history -- <carpeta nueva> 100000   # el historial con 100.000 páginas
```

`gate.mjs` termina con error si la mediana pasa un límite. Los límites están en ese archivo. Abre ventanas mientras mide y no debes taparlas, porque una página oculta trabaja menos.

## Dónde está cada cosa

| Carpeta | Contenido |
|---|---|
| `src/` | La app. `browser.rs` es dueño de la ventana y ejecuta cada `Command`. `blocker.rs` aplica las reglas de bloqueo y `update.rs` las prepara. `sleep.rs` duerme las pestañas según `memory.rs`, y `unsent.js` detecta el texto sin enviar. `usage.rs` mide cada proceso y `usage_window.rs` es la ventana Consumo. `extensions.rs` instala y ejecuta las extensiones, `package.rs` lee sus paquetes, `library.rs` guarda cuáles hay, `web_tab.rs` les muestra las pestañas y `manager.rs` es su ventana. `session.rs` guarda las pestañas y `reopen.rs` las devuelve. `history.rs` es la base de datos de páginas, `visits.rs` anota cada visita, y `history_window.rs` y `suggestions.rs` las muestran. `downloading.rs` decide qué se baja, `downloads.rs` lo baja y `download_list.rs` lo muestra. `site_panel.rs` es el panel del escudo, `settings_window.rs` la configuración, `site_rules.rs` aplica lo que decides para un sitio, `quirks.rs` tiene lo que trae Bruma y `user_agent.rs` dice qué browser ve cada página. `settings.rs` guarda lo que decides y `disk.rs` escribe los archivos. `find.rs`, `print.rs` y `sign_in.rs` hacen lo que dice su nombre. La tira de pestañas es `strip.rs` con sus partes `strip_cell.rs`, `strip_drag.rs`, `strip_menu.rs` y `group_editor.rs`. `layout.rs` calcula dónde va cada cosa, `column.rs` pone las pestañas al costado y `rows.rs` las filas de la ventana. `inspector.rs` abre el inspector de WebKit. `tabs.rs`, `layout.rs`, `memory.rs`, `address.rs`, `filters.rs`, `sites.rs`, `quirks.rs`, `settings.rs`, `disk.rs`, `package.rs`, `library.rs`, `session.rs`, `history.rs` y `file_name.rs` no dependen de la interfaz de macOS |
| `bench/` | Medidores, páginas de prueba y presupuesto |
| `tests/` | Lo que una persona puede observar en la app real |
| `research/` | Experimentos que justifican las decisiones. No es producto |

Las pruebas usan `bruma --automation`, que recibe una orden por línea y responde en JSON. Ese modo nunca usa tus datos: guarda las sesiones solo en memoria.
