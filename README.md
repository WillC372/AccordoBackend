# ACCORDO

*The Art of Music, Reimagined.*

ACCORDO es una plataforma de escritorio para crear, editar, analizar, interpretar y producir música, con asistencia de inteligencia artificial local. Este repositorio contiene todo el código: núcleo musical en Rust, interfaz en React y, en fases posteriores, el servicio de IA en Python.

> **Estado:** Fase 1 (Fundamentos) en curso. Consulta [docs/estado.md](docs/estado.md) para ver qué funciona hoy y qué falta. Nada de lo que no aparece ahí está implementado.

## Decisiones del proyecto

| Tema | Decisión |
| --- | --- |
| Plataforma | Windows 10/11 x64 primero; macOS y Linux solo tras probarse (Fase 7) |
| Hardware | Debe funcionar en cualquier PC (4 núcleos, 8 GB, sin GPU); la GPU acelera si existe |
| IA | Solo modelos locales; ningún dato sale del equipo |
| Licencias de terceros | Se planifica como producto comercial: se excluyen modelos y sonidos con licencia no comercial |
| Marco legal de derechos | Colombia (Ley 23 de 1982, Ley 1915 de 2018, Decisión Andina 351) |

## Estructura

```
accordo/
├─ apps/desktop/          Aplicación Tauri 2
│  ├─ src/                Interfaz React + TypeScript
│  └─ src-tauri/          Comandos IPC y sesión (Rust)
├─ crates/
│  ├─ accordo-domain/     Modelo musical: tiempo, alturas, proyecto, derechos, deshacer
│  ├─ accordo-audio/      Decodificación, remuestreo, mezcla y salida en tiempo real
│  └─ accordo-store/      Formato .accordo: SQLite + medios, versiones, recuperación
├─ packages/design-tokens/ Colores, tipografía y espaciado (fuente única)
├─ docs/                  Documentación en español
└─ .github/workflows/     Integración continua e instalador de Windows
```

## Requisitos para desarrollar

- [Rust](https://rustup.rs/) estable (1.85 o superior).
- [Node.js](https://nodejs.org/) 22 y [pnpm](https://pnpm.io/) 10.
- **Windows:** WebView2 (incluido en Windows 10/11 actualizados) y las *Build Tools* de Visual Studio con el componente "Desarrollo para el escritorio con C++".
- **Linux (solo desarrollo):** `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev`.

## Comandos

Instalar dependencias (una vez):

```bash
pnpm install
```

Ejecutar la aplicación en modo desarrollo:

```bash
pnpm --filter @accordo/desktop tauri dev
```

Ejecutar todas las pruebas:

```bash
cargo test --workspace
```

```bash
pnpm test
```

Construir el instalador de Windows (desde Windows):

```bash
pnpm --filter @accordo/desktop tauri build
```

Los instaladores quedan en `target/release/bundle/msi/` y `target/release/bundle/nsis/`. La integración continua también los genera en cada cambio de `main` (artefacto `accordo-windows-installers`).

## Documentación

- [Estado actual y limitaciones](docs/estado.md)
- [Formato de proyecto .accordo](docs/formato-proyecto.md)
- [Sistema de diseño](docs/diseno.md)
- Documento de planeación completo: compartido aparte como documento de Claude Docs.

## Licencia

Pendiente de decisión del propietario del proyecto. Hasta entonces, todos los derechos reservados. Las dependencias de terceros y sus licencias se listan en [docs/licencias.md](docs/licencias.md).
