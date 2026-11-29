# Formato de proyecto `.accordo`

Un proyecto es una **carpeta** con extensión `.accordo`. Copiarla completa equivale a copiar el proyecto.

```
Mi canción.accordo/
├─ project.db          SQLite: estructura musical, derechos, versiones
├─ media/              audio importado, nombrado por su SHA-256
├─ cache/              datos regenerables (se pueden borrar)
├─ renders/            SVG/PDF generados (se pueden borrar)
└─ recovery/
   ├─ autosave.json.gz trabajo sin guardar (solo tras un cierre inesperado)
   └─ backups/         últimas 10 copias de project.db
```

## Garantías

- **Creación atómica:** el paquete se construye en una carpeta temporal y se renombra al final.
- **Guardado atómico:** todo el contenido se escribe en una transacción SQLite (modo WAL, `synchronous=FULL`). Un corte de energía deja el estado anterior intacto.
- **Medios sin duplicar:** importar dos veces el mismo archivo no ocupa el doble.
- **Detección de faltantes:** al abrir se comprueba que cada medio existe y tiene el tamaño esperado; la verificación por hash completa está disponible.
- **Compatibilidad hacia delante segura:** un proyecto creado con una versión más nueva de ACCORDO no se abre (para no perder datos al guardarlo con una versión antigua).

## Tiempo y alturas

- Posiciones simbólicas en tics a 960 por negra; el audio se ubica en muestras.
- Las notas guardan la altura que **suena** con su nombre (letra, alteración, octava). La altura escrita para instrumentos transpositores se calcula con el intervalo de transposición de la parte.

## Tablas (esquema v1)

`meta`, `project`, `contributor`, `asset`, `rights_record`, `tempo_change`, `meter_change`, `key_change`, `track`, `part`, `note_event`, `clip`, `version`. El esquema completo está en `crates/accordo-store/src/schema.rs`.

## Recuperar un proyecto dañado

Si `project.db` se daña, copia el archivo más reciente de `recovery/backups/` sobre `project.db` (con ACCORDO cerrado).
