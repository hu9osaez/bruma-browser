# Bruma

Un browser para macOS que busca gastar la menor memoria y CPU posible. Usa el WebKit que ya trae el sistema y una interfaz nativa escrita en Rust.

Está en la etapa 1: una ventana con pestañas y navegación. El plan y las mediciones que lo justifican están en [docs/informe-fase-1.md](docs/informe-fase-1.md).

## Construir

Necesitas macOS 26, las herramientas de línea de comandos de Xcode, [rustup](https://rustup.rs) y Node 22 o posterior para las pruebas.

```sh
./bundle.sh              # crea build/Bruma.app
open build/Bruma.app
```

## Probar

```sh
cargo test                       # pestañas, direcciones y comandos
./bench/setup.sh                 # una vez: compila los medidores y baja las páginas de prueba
node --test 'tests/*.test.mjs'   # maneja la app real, unos 3 segundos
node bench/gate.mjs              # presupuesto de rendimiento, unos 4 minutos
```

`gate.mjs` termina con error si la mediana pasa un límite. Los límites están en ese archivo. Abre ventanas mientras mide y no debes taparlas, porque una página oculta trabaja menos.

## Dónde está cada cosa

| Carpeta | Contenido |
|---|---|
| `src/` | La app. `browser.rs` es dueño de la ventana y ejecuta cada `Command`. `tabs.rs` y `address.rs` no dependen de macOS |
| `bench/` | Medidores, páginas de prueba y presupuesto |
| `tests/` | Lo que una persona puede observar en la app real |
| `research/` | Experimentos que justifican las decisiones. No es producto |

Las pruebas usan `bruma --automation`, que recibe una orden por línea y responde en JSON. Ese modo nunca usa tus datos: guarda las sesiones solo en memoria.
