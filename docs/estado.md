# Estado de ACCORDO

Última actualización: 29 de noviembre de 2026 · Base funcional completa (sin IA de separación, transcripción ni composición). El código se divide en AccordoBackend (este repositorio) y AccordoFrontend.

Este documento es la referencia honesta de qué funciona. Si algo no aparece como **Completo**, no debe considerarse disponible.

## Funcionalidades

| Área | Estado | Detalle | Verificación |
| --- | --- | --- | --- |
| Modelo de tiempo (tics, tempo, compás, tonalidad) | Completo | 960 PPQ; conversión tic ↔ segundo ↔ muestra; cambios de tempo y compás; modulaciones | Pruebas unitarias y por propiedades |
| Alturas deletreadas y transposición | Completo | Conserva Do♯ ≠ Re♭; intervalos diatónicos; reescritura enarmónica de tonalidades teóricas; deletreo por contexto tonal | 10 pruebas, incluidas propiedades sobre todas las tonalidades |
| Claves | Completo | Sol, Fa, Do en 1.ª–5.ª línea, 8va baja, percusión, tablatura (dibujada como pentagrama normal) | Pruebas de grabado |
| Deshacer/rehacer | Completo | Cada comando devuelve su inverso exacto; comandos compuestos atómicos | Prueba por propiedades: secuencias aleatorias de hasta 40 ediciones, deshechas, vuelven al estado original |
| Registro de derechos y política de exportación | Completo (reglas v1) | Capas de derechos separadas; arreglista ≠ compositor; reglas por estado y propósito | 5 pruebas; no es asesoría legal |
| Formato .accordo | Completo | SQLite con migraciones; medios por hash; creación atómica; rechazo de versiones más nuevas | 10 pruebas, incluida transacción interrumpida |
| Versiones con nombre | Completo | Instantáneas comprimidas; restaurar es deshacible y guarda antes el estado actual | Pruebas en store y sesión |
| Autoguardado y recuperación | Completo | Cada 15 s si hay cambios; se ofrece al reabrir tras un cierre inesperado | Prueba de "cierre inesperado" en la sesión |
| Copias de seguridad rotativas | Completo | Últimas 10 antes de cada guardado | Prueba de rotación y restauración |
| Proyectos recientes | Completo | Marca los que ya no existen | Prueba en la sesión y verificación manual |
| Interfaz: bienvenida y espacio de proyecto | Parcial | Crear/abrir, propiedades musicales, pistas de audio, transporte, créditos, derechos, versiones, atajos (Ctrl+N/O/S/Z/Y, Espacio) | 7 pruebas de UI con IPC **simulado**; verificación manual de la app real en Linux |
| Sistema de diseño | Completo (base) | En AccordoFrontend: tokens oscuro/claro con contraste AA verificado; fuentes OFL incluidas | 52 pruebas de contraste |
| Importación de audio | Completo | WAV, FLAC, MP3, OGG/Vorbis y AIFF; se valida decodificando antes de copiar; límite de 3 h; la grabación queda como «procedencia desconocida» hasta clasificarla | Pruebas con archivos generados y con archivos falsos |
| Reproducción de audio | Completo (básica) | Motor en tiempo real sin bloqueos; remuestreo a la frecuencia del dispositivo; mezcla con volumen, silencio y solo; transporte con reproducir, pausa, detener y barra espaciadora | Pruebas de mezcla al sample; verificación real: tono de 440 Hz reproducido por la app y grabado desde un dispositivo virtual midió 439,6 Hz con el nivel esperado |
| Editor de audio multipista (base) | Completo (base) | Línea de tiempo con regla, zoom (10–400 px/s), formas de onda, cursor de reproducción y salto por clic; mover (arrastre o flechas), dividir en el cursor, duplicar y eliminar clips; todo deshacible | Pruebas de dominio, sesión e interfaz; verificación real: tras dividir y mover un clip, la grabación de la salida mostró sonido en 0–2,0 s y 5,9–8,1 s, como en la edición |
| Formas de onda en caché | Completo | Picos por medio en `cache/`; se reutilizan al reabrir aunque falte el audio | Prueba de sesión |
| Catálogo de instrumentos | Completo | 69 instrumentos, 18 andinos y tradicionales (incluidos tiple, bandola, cuatro llanero, gaita y marimba de chonta), con claves, transposición, registro y programa GM; registros tradicionales marcados para validar | Pruebas de coherencia y de escritura transpuesta |
| Grabado de partituras (MEI) | Completo (base) | Compases según el mapa de compás, silencios por pulso, puntillos, ligaduras entre compases, acordes, voces automáticas, alteraciones por armadura y compás, armadura y alturas transpuestas, barras por pulso, notas fuera de registro resaltadas | 11 pruebas; el MEI se valida con Verovio 6.4.1 sin avisos |
| Editor de partituras | Parcial | Dibujo con Verovio dentro de la app; añadir instrumento del catálogo; escribir con el teclado (letras, duraciones, puntillo, silencio, sobrescritura, acordes), cambiar altura por grado, alteración u octava, seleccionar con clic, borrar; tresillos con T; letra con varias estrofas; marcas de la nota (articulaciones, dinámica, ligaduras de expresión con S y letra sílaba a sílaba con L y Enter; «Can-» une la sílaba con la siguiente); todo deshacible | 21 pruebas de interfaz con backend simulado; verificación en la app real |
| Reproducción de partes de instrumento | Completo | Con el banco SoundFont GeneralUser GS (muestras reales) y rustysynth: programa General MIDI de cada instrumento del catálogo, kit de batería en pentagramas de percusión, dinámicas y articulaciones aplicadas; cada parte se renderiza fuera de línea con caché por contenido, así que al editar solo se vuelve a renderizar esa parte. Si falta el banco, sintetizador interno por familia. Los instrumentos andinos usan el programa GM más cercano (p. ej. flauta de pan): no hay muestras propias de quena, charango o zampoña | Pruebas: La4 de flauta a 440 Hz en el instante correcto, timbres distintos por programa, kit de percusión, exportación WAV con el banco y vuelta al sintetizador sin él |
| Importar y exportar MIDI | Completo | SMF tipo 0 y 1: tempo, compases, tonalidades, pistas por canal, programa GM → instrumento del catálogo, deletreo reconstruido por tonalidad; importar es una sola acción deshacible y registra la procedencia como desconocida | Prueba de ida y vuelta, archivo tipo 0, archivos inválidos |
| Exportar mezcla WAV | Completo | 24 bits, renderizado fuera de línea de audio y notas | Prueba de sesión y lectura del WAV |
| Partitura a PDF | Parcial | Mediante el diálogo de impresión del sistema («Microsoft Print to PDF» en Windows) | Sin verificar en Windows |
| MusicXML | Completo (base) | Exportación 4.0 desde la misma disposición que el grabado (partes, claves, transposición, ligaduras, barras, alteraciones, tempo, créditos) e importación de .musicxml/.xml/.mxl (acordes, voces, pentagramas, ligaduras, armaduras, compases, transposición, tempo, dinámicas, articulaciones, calderón, ligaduras de expresión y letra con sílabas unidas); se ignoran adornos y otras marcas | Ida y vuelta completa; archivo al estilo de otro editor; Verovio lee el MusicXML exportado sin avisos |
| Transportar el proyecto | Completo | Todas las partes y tonalidades en una acción; reescritura enarmónica si la tonalidad sería teórica | Prueba: Do♯ mayor + 2.ª mayor → Mi♭ mayor |
| Cambiar instrumento | Completo | Claves y transposición del nuevo instrumento, cambio de octava opcional con recuento de notas fuera de registro y recomendación | Pruebas de dominio, sesión e interfaz |
| Análisis de tonalidad y tempo | Completo (métodos clásicos) | Tonalidad de partes escritas y de audio (Krumhansl-Kessler), tempo de audio (autocorrelación de ataques), tres candidatos con confianza; aplicar es deshacible | Señales de prueba: Sol mayor, La menor, Re mayor, 92/120/140 BPM con error < 2 BPM |
| Tema claro | Completo | Selector en la barra lateral; se recuerda | — |
| Tempo y tono del audio | Completo | Por clip, no destructivo: tempo conservando afinación y tono conservando duración (Signalsmith Stretch) o velocidad tipo cinta; crea un medio nuevo, conserva el original y copia sus derechos; deshacible | Pruebas: 1,25× mantiene 440 Hz; +12 st da 880 Hz con la misma duración; cinta ×2 cambia ambos |
| Dinámicas, articulaciones y letra | Completo (base) | Por nota: ppp–fff y sfz; staccato, acento, tenuto, marcato y calderón; una sílaba de letra (primera estrofa). Se graban, se exportan e importan en MusicXML y se oyen (intensidad, duración) | Pruebas de grabado, ida y vuelta MusicXML, migración de proyectos v1 y reproducción |
| Reclasificar derechos | Completo | Cambio de estado deshacible desde la lista de derechos | Prueba de dominio y verificación manual |
| Instalador Windows | Preparado, sin verificar | Flujo `installer.yml` que une backend y frontend | **No se ha ejecutado aún**; necesita acceso de lectura a AccordoFrontend (docs/instalador.md) |
| Aprender: informe de estudio | Completo (heurístico) | Por parte: notas usadas, tesitura (80 % del tiempo), registro del instrumento y notas fuera de él, ataques por segundo, pasaje más denso con sus compases y botón para escucharlo, salto mayor, nivel de dificultad 1–5 con sus cuatro factores y recomendaciones (tempo de estudio sugerido, aislar el pasaje, saltos, registro extremo) | 5 pruebas del cálculo y 2 de interfaz; verificación en la app real. **No** validado por pedagogos: no considera digitación, respiración ni técnica |
| Transcripción de audio a partitura (IA local) | Completo (base) | Modelo Basic Pitch de Spotify (Apache-2.0, ≈230 KB, incluido) ejecutado en la CPU con tract, sin red; polifónico; crea una pista nueva del instrumento elegido, cuantizada a semicorcheas con el mapa de tempo, deletreada según la tonalidad, notas marcadas como «automáticas» con su confianza; opción de ignorar notas débiles (armónicos) y de limitar al registro del instrumento; procedencia registrada en derechos; deshacible. Unas 15 veces más rápido que tiempo real en CPU | Pruebas con audio sintético con armónicos: melodía, acorde que cruza ventanas, nota tardía (inicio ±50 ms), silencio, cancelación; prueba de sesión de extremo a extremo. **No** comparado aún con la implementación de referencia en Python ni con grabaciones reales |
| Separación de fuentes (IA local) | Completo (base) | Spleeter 4stems de Deezer (MIT) convertido a ONNX y ejecutado en la CPU con tract, sin red: voz, batería, bajo y otros, o voz y acompañamiento (suma de los otros tres); se procesa por segmentos (memoria acotada); desde el editor de audio crea las pistas nuevas alineadas con el clip, silencia la original y copia sus derechos con la procedencia; deshacible. ≈4 veces más rápido que tiempo real (compilación optimizada). Por encima de ≈11 kHz las pistas quedan sin contenido, como en Spleeter | Comparado con el Spleeter 4stems original (TensorFlow) sobre la misma mezcla: SNR entre 49 y 74 dB por fuente; pruebas de STFT, de separación de una señal tipo voz, de que las cuatro pistas reconstruyen la mezcla y de sesión |
| Armonización y acompañamiento | Completo (algorítmico, no IA) | Sugiere un acorde por compás o medio compás para una melodía (tríadas diatónicas, menor con dominante mayor, sigue cambios de tonalidad), con ajuste a la melodía y progresiones funcionales resueltas con Viterbi y cadencia final; el usuario puede cambiar cada acorde; genera una pista de acompañamiento (acordes sostenidos, bajo y acorde, o arpegio) dentro del registro del instrumento elegido, con conducción de voces simple; deshacible | 5 pruebas del algoritmo (I-IV-V-I, i-V-i en menor, cambio de tonalidad, estilos y registros) y prueba de sesión. Sin séptimas, dominantes secundarias ni estilos regionales |
| Composición con IA | Pendiente | Requieren modelos locales con licencia comercial compatible y pruebas de calidad | — |
| Grabación desde micrófono | Completo (base) | Entrada predeterminada del sistema (micrófono o interfaz), cualquier formato de muestra, mono duplicado a estéreo; empieza en la posición del cursor, con opción de reproducir el proyecto a la vez (sin compensación de latencia); medidor de nivel; la toma entra como pista nueva con derechos «desconocidos» hasta clasificarla; deshacible; máximo 1 h por toma | Pruebas de conversión de canales, acumulación y nivel, y de sesión; verificación real en Linux: un tono de 440 Hz enviado a una fuente virtual de PulseAudio se grabó a 440,0 Hz con el nivel esperado |

## Plataformas

| Sistema | Compilado | Probado |
| --- | --- | --- |
| Linux x64 (desarrollo) | Sí | Pruebas automáticas y ejecución manual en pantalla virtual |
| Windows 10/11 x64 | Configurado en CI | Pendiente del primer pipeline |
| macOS | No | No |

## Limitaciones conocidas

- Editor de partituras: valoraciones especiales detectadas automáticamente: tresillos de negras, corcheas y semicorcheas en compases simples, y dosillos y cuatrillos en compases compuestos; quintillos y otras agrupaciones se aproximan con figuras binarias y ligaduras; letra de hasta 4 estrofas en el editor (el formato y MusicXML admiten más); la tablatura se dibuja como pentagrama normal; los cambios de tonalidad a mitad de compás se aplican desde el compás siguiente; las alteraciones se calculan por voz.
- Se escribe en altura escrita: en instrumentos transpositores la letra pulsada es la nota escrita y el programa guarda la que suena.

- En el editor de audio, la forma de onda de un clip se dibuja hasta 16 384 píxeles de ancho; con zoom alto en clips muy largos el resto del clip se ve sin forma de onda.
- Aún no hay ajuste a rejilla de compases, fundidos, recorte de bordes con el ratón ni movimiento de clips entre pistas.

- El audio se decodifica completo en memoria (unos 23 MB por minuto estéreo a 48 kHz). La lectura en streaming desde disco llegará con el editor multipista (Fase 2).
- La primera vez que se pulsa Reproducir se abre el dispositivo y se prepara el audio, lo que puede tardar un momento con archivos largos.
- Aún no hay selector de dispositivo de audio ni de tamaño de búfer: se usa la salida predeterminada de Windows (WASAPI compartido). ASIO y modo exclusivo llegarán en la Fase 2.
- Importar un archivo largo bloquea otras acciones del proyecto mientras se decodifica (la interfaz sigue respondiendo).

- Guardar reescribe todas las tablas del proyecto en una transacción. Es seguro, pero será lento con proyectos de decenas de miles de notas; se optimizará con guardado incremental antes de la Fase 3.
- Los tipos TypeScript del contrato IPC se mantienen a mano (`src/lib/api.ts` en AccordoFrontend); se generarán desde Rust más adelante.
- El símbolo del logotipo es una versión vectorial provisional basada en el concepto de los mockups; falta el diseño final de marca y su variante para 16 px.
- La lista de proyectos recientes se guarda como JSON en la carpeta de datos de la aplicación (se reconstruye si se pierde).
