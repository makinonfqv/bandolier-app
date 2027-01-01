# Bandolier HIFI Player para Linux y Windows

Versión para **Ubuntu** y **Windows** del reproductor de música local de alta fidelidad Bandolier.
Mismo diseño que la versión macOS (negro, acento dorado, ruta de señal siempre visible) y las mismas funciones.

## Capturas

| | |
|---|---|
| ![Biblioteca](docs/screenshots/biblioteca.png) | ![Reproduciendo](docs/screenshots/reproduciendo.png) |
| Biblioteca por álbumes, con índice A–Z y la ruta de señal en el reproductor | Reproduciendo, con accesos «Ver álbum» y «Ver artista» |
| ![Lista de reproducción](docs/screenshots/lista.png) | ![Editor de etiquetas](docs/screenshots/etiquetas.png) |
| Listas de reproducción | Editor de etiquetas |
| ![Ajustes](docs/screenshots/ajustes.png) | ![Sonido](docs/screenshots/sonido.png) |
| Ajustes: salida bit-perfect, fundido cruzado y donación | Ecualizador de 10 bandas |

## Stack

| Parte | Tecnología |
|---|---|
| App y ventana | [Tauri 2](https://tauri.app) (Rust), WebView del sistema |
| Interfaz | HTML/CSS/JS sin dependencias (`ui/`) |
| Decodificación | [Symphonia](https://github.com/pdeljanov/Symphonia): FLAC, ALAC, WAV, AIFF, MP3, AAC, OGG Vorbis · [opus-decoder](https://crates.io/crates/opus-decoder): Opus · [ape-decoder](https://crates.io/crates/ape-decoder): APE · [wavicle](https://crates.io/crates/wavicle): WavPack · lector propio: DSD (DSF/DFF) |
| Metadatos | [lofty](https://github.com/Serial-ATA/lofty-rs): etiquetas, ReplayGain, carátulas |
| Salida Linux | ALSA directo: `hw:` (exclusivo, bit-perfect) o `plughw:`/`default` (compartido) |
| Salida Windows | WASAPI: exclusivo (PCM entero a la frecuencia de cada pista) o compartido |

## Qué hace

| Área | Estado |
|---|---|
| Biblioteca | Carpetas, vistas por álbum (cuadrícula o carrusel con vinilo), artista, canción y carpeta; índice A–Z; orden por título, artista, pistas, año y frecuencia de muestreo; filtro por frecuencia (44,1 kHz, 96 kHz, DSD64…); búsqueda |
| Reproduciendo | Accesos «Ver álbum» y «Ver artista» |
| Editor de etiquetas | Una o varias pistas a la vez («Varios» cuando difieren): título, artista, álbum, artista del álbum, compositor, género, año, pista/total, disco/total, comentario, letra, BPM, compilación; portadas (agregar, reemplazar, quitar, tipo, exportar) y «Todos los campos» con claves propias (TXXX, Vorbis/APE libres, MP4 `----`). MP3 ID3v1/v2.2/v2.3/v2.4 (conserva la versión; v2.2 se guarda como v2.3; sin ID3v2 se crea v2.3 o v2.4 según Ajustes), FLAC, Ogg, Opus, M4A, WAV, AIFF, APE, WavPack, DSF y DFF. Guardado seguro: se escribe en una copia, se comprueba que el audio sea idéntico y recién entonces se reemplaza el original |
| Listas de reproducción | Crear, renombrar, duplicar, eliminar; agregar desde el menú de canciones y álbumes; ordenar arrastrando; quitar; reproducir; importar M3U/M3U8 y exportar M3U8 |
| Fundido cruzado | 1–12 s con curvas de igual potencia (Ajustes › Reproducción). Opción «No fundir pistas del mismo álbum». Si cambia la frecuencia, con DSD nativo o en bit-perfect, se reproduce sin pausa |
| Licencia | Gratis, sin licencia de pago. Botón «Donar con PayPal» en Ajustes › Acerca de. © 2026 @pipebomb |
| Lectura de etiquetas | Limpia títulos "01 - Título" y números de pista repetidos (como en macOS) |
| Formatos | FLAC, ALAC, WAV, AIFF, APE, WavPack, MP3, AAC, OGG Vorbis, Opus, DSD64–DSD512 (DSF y DFF sin comprimir) |
| Hojas CUE | Un archivo de álbum completo con su `.cue` aparece como pistas separadas, con gapless exacto entre ellas |
| DSD | DoP (nativo) con salida exclusiva, sin EQ y volumen al 100 %; si no, conversión a PCM 24 bit (88,2 kHz para DSD64, 176,4 kHz para DSD128+) |
| Gapless | La pista siguiente entra en el mismo búfer si comparte frecuencia y canales |
| Frecuencia del DAC | Se abre la salida a la frecuencia de cada archivo (44,1 / 48 / 88,2 / 96 / 192 kHz…) |
| Bit-perfect | Sin EQ, ReplayGain ni volumen digital, en exclusiva y con PCM entero de igual o mayor profundidad |
| Ruta de señal | `ALAC 24/96 → FIIO KA13 • 96 kHz / 24 bit • BIT-PERFECT`, o `· REMUESTREO+EQ+VOL` si algo la altera |
| EQ | 10 bandas (31 Hz – 16 kHz) + preamplificador, preajustes |
| ReplayGain | Por pista o por álbum, con protección de picos |
| Cola | Reproducir, a continuación, agregar, quitar, aleatorio, repetir todo/una |
| Controles del sistema | Linux: MPRIS (teclas multimedia, menú de sonido de GNOME/KDE, auriculares Bluetooth). Windows: SMTC (teclas multimedia, panel de volumen, pantalla de bloqueo), con carátula, título y posición |
| Red: radios | Directorio radio-browser.info (búsqueda, géneros, país), favoritas, título de la canción en curso (ICY). MP3, AAC, OGG y Opus |
| Red: DLNA/UPnP | Descubre servidores (MinimServer, Plex, Jellyfin, NAS…), navega carpetas y reproduce con saltos (HTTP Range) |
| Red: SMB | Conecta carpetas compartidas (`smb://servidor/recurso` o `\\servidor\recurso`) y las agrega a la biblioteca. Linux usa GVFS (`gio mount`); Windows, rutas UNC |
| Teclado | Espacio (pausa), ←/→ (±10 s), Ctrl+←/→ (anterior/siguiente), Ctrl+F (buscar) |

### Bit-perfect en Linux
Elige tu DAC en *Ajustes → Dispositivo de salida* (aparece como tarjeta ALSA) y activa *Modo bit-perfect*.
Bandolier abre `hw:CARD=…` directamente, sin PulseAudio ni PipeWire, y cambia la frecuencia del DAC a la de cada pista.
Mientras suena, el DAC queda ocupado por Bandolier. Si el DAC no soporta la frecuencia, se usa `plughw:` y la ruta de señal muestra REMUESTREO.

### DSD
Con *Modo exclusivo* (o bit-perfect) y *DSD nativo (DoP)* activado, los archivos DSF/DFF se envían como DoP: el DAC recibe los bits DSD intactos y debería mostrar DSD en su pantalla. La ruta de señal muestra `DSD64 → … • 176,4 kHz / 24 bit • DoP • BIT-PERFECT`.
Si el DAC no acepta DoP (se oye ruido blanco), desactiva *DSD nativo (DoP)* y Bandolier convertirá a PCM. DST (DFF comprimido) no está soportado.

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
├── tags.rs             Editor de etiquetas (lofty + ID3v2 propio en DSF/DFF), guardado verificado
├── playlists.rs        Listas (playlists.json) e importación/exportación M3U
├── media.rs            Controles multimedia del sistema (MPRIS / SMTC, con souvlaki)
├── net/http.rs         Lectura HTTP con saltos (Range) y metadatos ICY
├── net/radio.rs        radio-browser.info y favoritas
├── net/upnp.rs         SSDP + ContentDirectory (DIDL-Lite)
├── net/smb.rs          Conexión de carpetas compartidas
├── library.rs          Escaneo, metadatos, carátulas en caché, normalización de etiquetas
├── library/cue.rs      Hojas CUE → pistas con inicio y fin
├── library/dsdmeta.rs  Propiedades DSD y etiquetas ID3v2 de DSF/DFF
└── audio/
    ├── mod.rs          Motor: cola, gapless, marcadores de posición, ruta de señal
    ├── decoder.rs      Symphonia/Opus/APE/WavPack → i32 alineado a la izquierda, rangos CUE
    ├── dsd.rs          Lector DSF/DFF, DoP y conversión DSD→PCM (FIR por tablas)
    ├── dsp.rs          EQ biquad 10 bandas, preamp, ReplayGain, volumen (f64)
    └── output.rs       Búfer compartido + backends ALSA / WASAPI / cpal (macOS)
ui/                     index.html, styles.css, app.js, features.js (etiquetas, listas, fundido), icons.js
```

## Próximos pasos
- Radios HLS (.m3u8) y AAC HE (hoy el AAC se decodifica como AAC-LC).
