# Bruma

Un browser para macOS que busca gastar la menor memoria y CPU posible. Usa el WebKit que ya trae el sistema y una interfaz nativa escrita en Rust.

Tiene pestañas que duermen cuando no las usas, navegación, bloqueo de anuncios y rastreadores, y extensiones de Chrome. El plan y las mediciones que lo justifican están en [docs/informe-fase-1.md](docs/informe-fase-1.md).

## Construir

Necesitas macOS 26, las herramientas de línea de comandos de Xcode, [rustup](https://rustup.rs) y Node 22 o posterior para las pruebas.

```sh
./bundle.sh              # crea build/Bruma.app
open build/Bruma.app
```

## Bloqueo de anuncios

Bruma baja EasyList, EasyPrivacy y EasyList Spanish la primera vez que se abre y las renueva cada 4 días. Hasta que termina esa primera descarga los anuncios se ven. Tarda unos 10 segundos, y hasta un minuto con el equipo ocupado. El escudo de la barra apaga el bloqueo en el sitio que estás viendo.

La conversión de las listas ocurre en un proceso aparte (`bruma --update-lists`) porque deja unos 170 MB ocupados en el proceso que la hace.

## Pestañas dormidas

Las 10 pestañas que usaste por última vez quedan despiertas. Cualquier otra se duerme tras 5 minutos sin uso: su página y su proceso desaparecen, y vuelven al mostrarla. Si el sistema se queda sin memoria, solo quedan despiertas 3.

No se duerme una pestaña con texto escrito sin enviar, con sonido, cámara o micrófono, en pantalla completa, cargando, o que muestra la respuesta a un formulario enviado. Bruma tampoco reenvía un formulario sin preguntarte.

## Extensiones

El menú Extensiones instala una extensión de Chrome desde un archivo `.zip` o `.crx`, o desde su carpeta. Antes de instalarla, Bruma dice qué va a poder hacer. Su botón aparece en la barra. La ventana Extensiones muestra la memoria que usa cada una y permite apagarla o quitarla. Una extensión apagada no gasta memoria. Quitarla borra también sus datos. Para actualizarla, instala el archivo nuevo encima.

Probadas: uBlock Origin Lite, Dark Reader, SponsorBlock y Bitwarden. Todavía no hay atajos de teclado de extensiones, ni opciones en el menú de su botón, ni actualización automática.

Las extensiones corren sobre el soporte de WebKit. `compat.js` y `worker.js` agregan lo que Chrome tiene y WebKit no. Bruma no toca los programas de la extensión. En su copia del paquete cambia tres cosas: qué se carga primero, un permiso de red que Chrome da por hecho, y las reglas que WebKit aplicaría a todos los sitios aunque sean solo para algunos.

## Probar

```sh
cargo test                       # pestañas, memoria, direcciones, listas, sitios y paquetes
./bench/setup.sh                 # una vez: compila los medidores y baja las páginas de prueba
node --test 'tests/*.test.mjs'   # maneja la app real, unos 15 segundos
node bench/gate.mjs              # presupuesto de rendimiento, unos 4 minutos

cargo build --release --example verdicts
node bench/blocking.mjs          # compara con el motor de Brave, unos 40 segundos
node bench/extensions.mjs <paquetes> [cuenta.json]   # usa las cuatro extensiones reales, menos de un minuto
node bench/extensions-memory.mjs <paquetes>          # su memoria en uso y en reposo, unos 9 minutos
```

`gate.mjs` termina con error si la mediana pasa un límite. Los límites están en ese archivo. Abre ventanas mientras mide y no debes taparlas, porque una página oculta trabaja menos.

## Dónde está cada cosa

| Carpeta | Contenido |
|---|---|
| `src/` | La app. `browser.rs` es dueño de la ventana y ejecuta cada `Command`. `blocker.rs` aplica las reglas de bloqueo y `update.rs` las prepara. `sleep.rs` duerme las pestañas según `memory.rs`, y `unsent.js` detecta el texto sin enviar. `extensions.rs` instala y ejecuta las extensiones, `package.rs` lee sus paquetes, `library.rs` guarda cuáles hay, `web_tab.rs` les muestra las pestañas y `manager.rs` es su ventana. `tabs.rs`, `memory.rs`, `address.rs`, `filters.rs`, `sites.rs`, `package.rs` y `library.rs` no dependen de la interfaz de macOS |
| `bench/` | Medidores, páginas de prueba y presupuesto |
| `tests/` | Lo que una persona puede observar en la app real |
| `research/` | Experimentos que justifican las decisiones. No es producto |

Las pruebas usan `bruma --automation`, que recibe una orden por línea y responde en JSON. Ese modo nunca usa tus datos: guarda las sesiones solo en memoria.
