# Spleeter 2stems (voz / acompañamiento)

- Pesos originales: `2stems.tar.gz` de https://github.com/deezer/spleeter/releases/tag/v1.4.0
  (SHA-256 `f3a90b39dd2874269e8b05a48a86745df897b848c61f3958efc80a39152bd692`).
- Licencia: MIT, © 2019-present Deezer SA (`LICENSE`, copiado sin cambios del
  repositorio deezer/spleeter, commit `6f2c8a2e283914faa544631430f65b793f1b1218`).
- Conversión: `export.py` (de este directorio) lee el checkpoint con
  TensorFlow 2.21 y construye a mano el grafo ONNX de las dos U-Net de
  Spleeter (`spleeter/model/functions/unet.py`), con los pesos en float16.
  Resultado: `spleeter-2stems.onnx`
  (SHA-256 `88a57dba305cffe0baa8567cf32a476ec144389183db1ca33ad599fadc7cc4be`).
- Verificación de la conversión: con el grafo original de Deezer
  (`model.meta`) y el mismo espectrograma de entrada, la máscara de cada
  instrumento difiere en promedio 6·10⁻⁵ (máximo 0,013, por los pesos en
  float16).
- El preprocesado (STFT 4096/1024 con ventana de Hann periódica, máscaras con
  exponente 2 y extensión con ceros por encima del bin 1024) sigue
  `spleeter/model/__init__.py` y está implementado en `src/separate.rs`.
