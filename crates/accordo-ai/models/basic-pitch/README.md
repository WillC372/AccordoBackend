# Basic Pitch (ICASSP 2022)

- Origen: https://github.com/spotify/basic-pitch, archivo
  `basic_pitch/saved_models/icassp_2022/nmp.onnx`, commit
  `fa5997af0a8210982619003269994a1be25eddf3`.
- SHA-256: `2c3c1d144bfa61ad236e92e169c13535c880469a12a047d4e73451f2c059a0ec`.
- Licencia: Apache-2.0 (código y pesos), © 2022 Spotify AB. Se incluyen
  `LICENSE` y `NOTICE` sin cambios; el aviso NOTICE debe acompañar a las
  distribuciones de ACCORDO.
- Artículo: Bittner et al., «A Lightweight Instrument-Agnostic Model for
  Polyphonic Note Transcription and Multipitch Estimation», ICASSP 2022.

El posprocesado de `src/transcribe.rs` es una traducción a Rust de
`basic_pitch/note_creation.py` e `inference.py` del mismo commit (Apache-2.0).
