# Bandolier HIFI Player para Linux y Windows

Versión para **Ubuntu** y **Windows** del reproductor de música local de alta fidelidad Bandolier.
Mismo diseño que la versión macOS (negro, acento dorado, ruta de señal siempre visible) y las mismas funciones.

## Stack

| Parte | Tecnología |
|---|---|
| App y ventana | [Tauri 2](https://tauri.app) (Rust), WebView del sistema |
| Interfaz | HTML/CSS/JS sin dependencias (`ui/`) |
| Decodificación | [Symphonia](https://github.com/pdeljanov/Symphonia): FLAC, ALAC, WAV, AIFF, MP3, AAC, OGG Vorbis |
| Metadatos | [lofty](https://github.com/Serial-ATA/lofty-rs): etiquetas, ReplayGain, carátulas |
| Salida Linux | ALSA directo: `hw:` (exclusivo, bit-perfect) o `plughw:`/`default` (compartido) |
| Salida Windows | WASAPI: exclusivo (PCM entero a la frecuencia de cada pista) o compartido |

## Qué hace

| Área | Estado |
|---|---|
| Biblioteca | Carpetas, vistas por álbum, artista, canción y carpeta; índice A–Z; orden por título, artista, pistas y año; búsqueda |
| Etiquetas | Limpia títulos "01 - Título" y números de pista repetidos (como en macOS) |
| Gapless | La pista siguiente entra en el mismo búfer si comparte frecuencia y canales |
| Frecuencia del DAC | Se abre la salida a la frecuencia de cada archivo (44,1 / 48 / 88,2 / 96 / 192 kHz…) |
| Bit-perfect | Sin EQ, ReplayGain ni volumen digital, en exclusiva y con PCM entero de igual o mayor profundidad |
| Ruta de señal | `ALAC 24/96 → FIIO KA13 • 96 kHz / 24 bit • BIT-PERFECT`, o `· REMUESTREO+EQ+VOL` si algo la altera |
| EQ | 10 bandas (31 Hz – 16 kHz) + preamplificador, preajustes |
| ReplayGain | Por pista o por álbum, con protección de picos |
| Cola | Reproducir, a continuación, agregar, quitar, aleatorio, repetir todo/una |
| Teclado | Espacio (pausa), ←/→ (±10 s), Ctrl+←/→ (anterior/siguiente), Ctrl+F (buscar) |

### Bit-perfect en Linux
Elige tu DAC en *Ajustes → Dispositivo de salida* (aparece como tarjeta ALSA) y activa *Modo bit-perfect*.
Bandolier abre `hw:CARD=…` directamente, sin PulseAudio ni PipeWire, y cambia la frecuencia del DAC a la de cada pista.
Mientras suena, el DAC queda ocupado por Bandolier. Si el DAC no soporta la frecuencia, se usa `plughw:` y la ruta de señal muestra REMUESTREO.

### Bit-perfect en Windows
Con *Modo bit-perfect* o *Modo exclusivo*, WASAPI abre el dispositivo en exclusiva con PCM entero (32, 24 o 16 bit) a la frecuencia de la pista.
Requiere que en *Panel de sonido → Propiedades → Opciones avanzadas* esté permitido el modo exclusivo (viene activado por omisión).

## Compilar

### Instaladores automáticos (GitHub Actions)
Cada push a `main` ejecuta `.github/workflows/build.yml` en máquinas Ubuntu 22.04 y Windows de GitHub y deja como artefactos:
- `.deb` y `.AppImage` (Ubuntu 22.04 o más nuevo, x86_64)
- `.msi` y `-setup.exe` (Windows 10/11, x64)

Al subir una etiqueta `v*` (por ejemplo `v1.0.0`) se crea además un borrador de *release* con los instaladores.

### Ubuntu, a mano
```bash
sudo apt install build-essential curl pkg-config libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev libayatana-appindicator3-dev libasound2-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cargo install tauri-cli --version "^2" --locked
cd src-tauri && cargo tauri build --bundles deb,appimage
```

### Windows, a mano
Instala Rust (rustup) y las *Build Tools de Visual Studio* (C++), luego:
```powershell
cargo install tauri-cli --version "^2" --locked
cd src-tauri; cargo tauri build
```
En Windows nativo también se genera el `.msi`.

### Desarrollo en macOS
`cargo tauri dev` dentro de `src-tauri/`. En macOS la salida usa Core Audio vía cpal solo para probar; la app de Mac de verdad es la versión SwiftUI.

## Estructura

```
src-tauri/src
├── lib.rs              Comandos para la interfaz, escaneo, protocolo cover://
├── settings.rs         Ajustes persistentes
├── library.rs          Escaneo, metadatos, carátulas en caché, normalización de etiquetas
└── audio/
    ├── mod.rs          Motor: cola, gapless, marcadores de posición, ruta de señal
    ├── decoder.rs      Symphonia → i32 alineado a la izquierda
    ├── dsp.rs          EQ biquad 10 bandas, preamp, ReplayGain, volumen (f64)
    └── output.rs       Búfer compartido + backends ALSA / WASAPI / cpal (macOS)
ui/                     index.html, styles.css, app.js, icons.js
```

## Próximos pasos
- DSD (DoP), APE, WavPack, Opus; archivos CUE.
- Controles multimedia del sistema (MPRIS en Linux, SMTC en Windows).
- Red: SMB, DLNA/UPnP, radios.
