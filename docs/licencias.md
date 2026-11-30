# Licencias de terceros

Criterio del proyecto: solo se incorporan dependencias, modelos y sonidos cuya licencia permita uso comercial y redistribución.

## Dependencias directas actuales

| Componente | Uso | Licencia |
| --- | --- | --- |
| Tauri 2, tauri-plugin-dialog | Aplicación de escritorio | MIT / Apache-2.0 |
| rusqlite + SQLite (incluido) | Base de datos del proyecto | MIT / dominio público |
| serde, serde_json | Serialización | MIT / Apache-2.0 |
| uuid | Identificadores | MIT / Apache-2.0 |
| flate2 | Compresión de versiones | MIT / Apache-2.0 |
| sha2, hex | Hash de medios | MIT / Apache-2.0 |
| thiserror | Errores | MIT / Apache-2.0 |
| Symphonia 0.5 (WAV, FLAC, MP3, OGG/Vorbis, AIFF, MP4/M4A con AAC) | Decodificación de audio, también la pista de audio de videos MP4 | MPL-2.0. **A revisar antes de vender:** el formato AAC ha estado cubierto por patentes; las de AAC-LC más antiguas ya vencieron, pero conviene confirmarlo para los países de venta |
| cpal 0.15 | Salida de audio (WASAPI, ALSA, CoreAudio) | Apache-2.0 |
| rubato 0.15 | Remuestreo | MIT |
| signalsmith-stretch (Signalsmith Stretch) | Cambio de tempo y tono | MIT (requiere libclang al compilar) |
| arc-swap | Intercambio atómico del grafo de mezcla | MIT / Apache-2.0 |
| midly | Lectura y escritura MIDI | Unlicense |
| rustfft | Transformada de Fourier para el análisis | MIT / Apache-2.0 |
| roxmltree | Lectura de MusicXML | MIT / Apache-2.0 |
| zip | Lectura de MusicXML comprimido (.mxl) | MIT |
| hound | Escritura WAV (y pruebas) | Apache-2.0 |
| rustysynth 1.3 | Reproducción de partes con el banco SoundFont | MIT |
| **Banco GeneralUser GS 2.0.3** (S. Christian Collins), `assets/soundfonts/` | Sonido de los instrumentos (≈32 MB, archivo aparte junto a la aplicación) | Licencia propia que permite uso comercial y distribución con software. **Riesgo residual:** el autor no garantiza el origen del 100 % de las muestras (ver README de esa carpeta). **Riesgo aceptado por el propietario el 30/11/2026** |
| tract-onnx 0.23 (Sonos) | Ejecución local de modelos ONNX en CPU, sin red | MIT / Apache-2.0 (sus 160 dependencias transitivas: MIT, Apache-2.0, BSD o equivalentes; ninguna copyleft) |
| **Modelo Basic Pitch** (Spotify, ICASSP 2022), `crates/accordo-ai/models/basic-pitch/nmp.onnx` | Transcripción de audio a notas; va incluido en el binario (≈230 KB) | Apache-2.0 (código y pesos). Se incluyen `LICENSE` y `NOTICE`; el NOTICE debe acompañar a cada distribución. Origen y hash en el README de esa carpeta |
| **Modelo Spleeter 4stems** (Deezer), `crates/accordo-ai/models/spleeter-4stems/` | Separación en voz, batería, bajo y otros; incluido en el binario (≈79 MB, pesos en float16) | MIT (© Deezer SA). Convertido a ONNX con `export.py` del mismo directorio; origen, hashes y verificación en su README |
| proptest, tempfile | Solo pruebas | MIT / Apache-2.0 |
| Verovio 6.4.1 (en AccordoFrontend) | Grabado de partituras (WebAssembly) | LGPL-3.0: se distribuye como archivo separado y reemplazable (`verovio-module-*.js`), sin modificar; se incluirá su aviso de licencia en «Acerca de» y en el instalador |
| React, React DOM | Interfaz | MIT |
| @tauri-apps/api | Puente IPC | MIT / Apache-2.0 |
| lucide-react | Iconos | ISC |
| @fontsource (Inter, Cormorant Garamond, JetBrains Mono) | Fuentes | SIL OFL 1.1 |
| Vite, Vitest, Testing Library, TypeScript | Solo desarrollo | MIT / Apache-2.0 |

## Licencia del código de ACCORDO

Todos los derechos reservados (decisión del propietario del 30/11/2026).

## Excluidos por licencia (decisión del 29/11/2026)

MusicGen (pesos CC BY-NC 4.0), modelos de Essentia (CC BY-NC-SA), MuScriptor (CC BY-NC), checkpoints RoFormer con licencia NC, Rubber Band (GPL sin licencia comercial), MuseScore y LilyPond como bibliotecas enlazadas (GPL).

Antes de cada versión publicada se generará un inventario completo automático (SBOM) de todas las dependencias transitivas.
