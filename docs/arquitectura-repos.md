# Organización en dos repositorios

Decisión del propietario (29/11/2026): el código se divide en **AccordoBackend** y **AccordoFrontend**. El historial de cada repositorio conserva los commits originales del monorepositorio inicial que afectaban a sus archivos.

## Responsabilidades

| Tema | AccordoBackend | AccordoFrontend |
| --- | --- | --- |
| Modelo musical, teoría, deshacer | Sí | — |
| Formato `.accordo`, versiones, recuperación | Sí | — |
| Motor de audio | Sí | — |
| IA local (Fase 3 en adelante) | Sí (servicio Python en este repositorio) | Paneles de IA |
| Comandos IPC (contrato) | Define | Consume (`src/lib/api.ts`) |
| Pantallas, componentes, accesibilidad | — | Sí |
| Sistema de diseño y textos (i18n) | — | Sí |
| Iconos de la aplicación e instalador | Sí (`desktop/icons`) | — |

## Contrato y versiones

- Cada comando IPC está en `desktop/src/lib.rs` con sus tipos serializados.
- El frontend mantiene los tipos equivalentes en `src/lib/api.ts`.
- Regla: un cambio que rompe el contrato se publica a la vez en ambos repositorios con el mismo nombre de rama, y el instalador se construye indicando la rama del frontend.

## Integración

- Cada repositorio tiene su propia CI independiente.
- El instalador une ambos: el flujo `installer.yml` de este repositorio descarga AccordoFrontend, compila la interfaz y empaqueta la aplicación.
