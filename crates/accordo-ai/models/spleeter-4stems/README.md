# Spleeter 4stems (voz, batería, bajo y otros)

- Pesos originales: `4stems.tar.gz` de https://github.com/deezer/spleeter/releases/tag/v1.4.0
  (SHA-256 `3adb4a50ad4eb18c7c4d65fcf4cf2367a07d48408a5eb7d03cd20067429dfaa8`).
- Licencia: MIT, © 2019-present Deezer SA (`LICENSE`, copiado sin cambios del
  repositorio deezer/spleeter, commit `6f2c8a2e283914faa544631430f65b793f1b1218`).
- Conversión: `python export.py model spleeter-4stems.onnx vocals,drums,bass,other elu`
  (TensorFlow 2.21; construye a mano las cuatro U-Net de
  `spleeter/model/functions/unet.py`, con activaciones ELU como indica
  `4stems.json`, y guarda los pesos en float16).
  Resultado: `spleeter-4stems.onnx` (SHA-256 `48110e4c21d1844976066c5e5bd846ca9fbd7ba87bc22ae59d04496fbc96c8be`).
- Verificación de la conversión: con el grafo original de Deezer
  (`model.meta`) y el mismo espectrograma, la máscara de cada instrumento
  difiere en promedio entre 9·10⁻⁹ y 4·10⁻⁵ (máximo 0,036, por los pesos en
  float16).
- El mismo modelo da la separación en dos pistas: el acompañamiento es la
  suma de batería, bajo y otros. Preprocesado (STFT 4096/1024 con ventana de
  Hann periódica, máscaras con exponente 2 y extensión con ceros por encima
  del bin 1024) según `spleeter/model/__init__.py`; implementado en
  `src/separate.rs`.
