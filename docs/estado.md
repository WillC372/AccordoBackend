# Estado de ACCORDO

Última actualización: 29 de noviembre de 2026 · Fase 1 (Fundamentos) en curso.

Este documento es la referencia honesta de qué funciona. Si algo no aparece como **Completo**, no debe considerarse disponible.

## Funcionalidades

| Área | Estado | Detalle | Verificación |
| --- | --- | --- | --- |
| Modelo de tiempo (tics, tempo, compás, tonalidad) | Completo | 960 PPQ; conversión tic ↔ segundo ↔ muestra; cambios de tempo y compás; modulaciones | Pruebas unitarias y por propiedades |
| Alturas deletreadas y transposición | Completo | Conserva Do♯ ≠ Re♭; intervalos diatónicos; reescritura enarmónica de tonalidades teóricas; deletreo por contexto tonal | 10 pruebas, incluidas propiedades sobre todas las tonalidades |
| Claves | Completo en el modelo | Sol, Fa, Do en 1.ª–5.ª línea, 8va baja, percusión, tablatura | Sin dibujo todavía (editor de partituras: Fase 2) |
| Deshacer/rehacer | Completo | Cada comando devuelve su inverso exacto; comandos compuestos atómicos | Prueba por propiedades: secuencias aleatorias de hasta 40 ediciones, deshechas, vuelven al estado original |
| Registro de derechos y política de exportación | Completo (reglas v1) | Capas de derechos separadas; arreglista ≠ compositor; reglas por estado y propósito | 5 pruebas; no es asesoría legal |
| Formato .accordo | Completo | SQLite con migraciones; medios por hash; creación atómica; rechazo de versiones más nuevas | 10 pruebas, incluida transacción interrumpida |
| Versiones con nombre | Completo | Instantáneas comprimidas; restaurar es deshacible y guarda antes el estado actual | Pruebas en store y sesión |
| Autoguardado y recuperación | Completo | Cada 15 s si hay cambios; se ofrece al reabrir tras un cierre inesperado | Prueba de "cierre inesperado" en la sesión |
| Copias de seguridad rotativas | Completo | Últimas 10 antes de cada guardado | Prueba de rotación y restauración |
| Proyectos recientes | Completo | Marca los que ya no existen | Prueba en la sesión y verificación manual |
| Interfaz: bienvenida y espacio de proyecto | Parcial | Crear/abrir, propiedades musicales, créditos, derechos, versiones, atajos (Ctrl+N/O/S/Z/Y) | 6 pruebas de UI con IPC **simulado**; verificación manual de la app real en Linux |
| Sistema de diseño | Completo (base) | Tokens oscuro/claro con contraste AA verificado; fuentes OFL incluidas | 52 pruebas de contraste |
| Tema claro | Parcial | Tokens listos; falta el selector en Configuración | — |
| Reproducción de audio | Pendiente | Motor de audio (cpal) — siguiente entregable de la Fase 1 | — |
| Instalador Windows | Preparado, sin verificar | Configuración MSI/NSIS y CI en `windows-latest` | **No se ha ejecutado aún**: requiere subir el repositorio a GitHub |
| Importación, partitura, multipista, IA | Pendiente | Fases 2 a 6 del plan | — |

## Plataformas

| Sistema | Compilado | Probado |
| --- | --- | --- |
| Linux x64 (desarrollo) | Sí | Pruebas automáticas y ejecución manual en pantalla virtual |
| Windows 10/11 x64 | Configurado en CI | Pendiente del primer pipeline |
| macOS | No | No |

## Limitaciones conocidas

- Guardar reescribe todas las tablas del proyecto en una transacción. Es seguro, pero será lento con proyectos de decenas de miles de notas; se optimizará con guardado incremental antes de la Fase 3.
- Los tipos TypeScript del contrato IPC se mantienen a mano (`apps/desktop/src/lib/api.ts`); se generarán desde Rust más adelante.
- El símbolo del logotipo es una versión vectorial provisional basada en el concepto de los mockups; falta el diseño final de marca y su variante para 16 px.
- La lista de proyectos recientes se guarda como JSON en la carpeta de datos de la aplicación (se reconstruye si se pierde).
