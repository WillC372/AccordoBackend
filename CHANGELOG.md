# Cambios

## v0.2.0 (01/12/2026)

Núcleo de ACCORDO (Rust y Tauri). Se usa junto con AccordoFrontend v0.2.0. No incluye instalador.

## Qué trae
- **Proyectos y edición:** formato `.accordo` con versiones y recuperación; deshacer; partitura (MEI/MusicXML) con ligaduras, letras por estrofa, tresillos y percusión; importar y exportar MusicXML, MIDI y WAV.
- **Audio:** importar WAV, FLAC, MP3, OGG, AIFF y AAC en M4A o video MP4 (también HE-AAC); grabar; sonido con el banco GeneralUser GS.
- **IA local (CPU, sin red):** transcripción de audio a notas (Basic Pitch) y separación de voz, batería, bajo y resto (Spleeter).
- **Ritmos:** catálogo de 12 ritmos con las descripciones del propietario; plantillas de referencia aprendidas de sus grabaciones; cambiar y mezclar ritmos; aprender un ritmo de una grabación.
- **Identificar ritmo y tonalidad** de una canción, con explicación (pulsos con tempo variable, afinación compensada, rasgos melódicos).
- **Arreglos:** segunda voz y arreglo automático por ritmo, con explicación.
- **Derechos:** en una obra registrada, el propietario queda bloqueado; el arreglista solo se acredita si hay arreglo.

## Límites conocidos
- Las plantillas de referencia **no están validadas por un músico**. Con una grabación por ritmo, la validación por mitades acertó 14 de 24; albazo, bambuco sureño y tribal no se reconocen.
- En 4 de las 12 grabaciones, la tonalidad del audio y la de las notas difieren en una quinta; la app lo avisa.
- Todos los derechos reservados.
