# ACCORDO — Backend

*The Art of Music, Reimagined.*

Núcleo de ACCORDO en Rust: modelo musical, formato de proyecto, motor de audio y la capa de escritorio (Tauri) que expone todo ello a la interfaz. La interfaz vive en el repositorio hermano [AccordoFrontend](https://github.com/WillC372/AccordoFrontend).

> **Estado:** Fase 1 (Fundamentos) avanzada. Consulta [docs/estado.md](docs/estado.md): lo que no aparece ahí como completo no está implementado.

## Contenido

```
AccordoBackend/
├─ crates/
│  ├─ accordo-domain/   Tiempo, alturas, proyecto, derechos, comandos con deshacer
│  ├─ accordo-store/    Formato .accordo: SQLite + medios, versiones, recuperación
│  └─ accordo-audio/    Decodificación, remuestreo, mezcla y salida en tiempo real
├─ desktop/             Aplicación Tauri 2: sesión, comandos IPC, autoguardado
├─ docs/                Estado, formato de proyecto, licencias, instalador
└─ .github/workflows/   CI (Linux y Windows) e instalador de Windows
```

## Cómo se relacionan los dos repositorios

| Repositorio | Responsabilidad | Tecnología |
| --- | --- | --- |
| AccordoBackend (este) | Lógica musical, persistencia, audio, IA (fases futuras), comandos IPC, empaquetado | Rust, Tauri 2 |
| AccordoFrontend | Pantallas, componentes, sistema de diseño, textos en español | React, TypeScript, Vite |

El contrato entre ambos son los comandos IPC de `desktop/src/lib.rs`; el frontend los refleja en `src/lib/api.ts`. Un cambio de contrato requiere actualizar ambos repositorios. Detalle en [docs/arquitectura-repos.md](docs/arquitectura-repos.md).

## Desarrollo local

Clona los dos repositorios **uno al lado del otro** (la configuración de Tauri busca `../AccordoFrontend/dist`):

```
proyectos/
├─ AccordoBackend/
└─ AccordoFrontend/
```

Requisitos: Rust estable, Node.js 22 con pnpm 10 y, en Windows, las *Build Tools* de Visual Studio ("Desarrollo para el escritorio con C++") y WebView2.

Terminal 1, servidor de la interfaz:

```bash
cd AccordoFrontend && pnpm install && pnpm dev
```

Terminal 2, aplicación de escritorio:

```bash
cd AccordoBackend/desktop && npx @tauri-apps/cli@2.13.0 dev
```

Pruebas del núcleo (no necesitan el frontend):

```bash
cargo test --workspace
```

## Instalador de Windows

Se construye con el flujo **Instalador Windows** de GitHub Actions (manual o al publicar una etiqueta `v*`). Ver [docs/instalador.md](docs/instalador.md), incluido el único ajuste necesario porque AccordoFrontend es privado.

## Licencia

Todos los derechos reservados (decisión del propietario del 30/11/2026). Que el código sea visible no concede permiso para usarlo, copiarlo, modificarlo ni distribuirlo. Dependencias de terceros en [docs/licencias.md](docs/licencias.md).
