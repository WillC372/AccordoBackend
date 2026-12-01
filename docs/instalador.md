# Instalador de Windows

El flujo **Instalador Windows** (`.github/workflows/installer.yml`) produce un instalador MSI y otro NSIS (`.exe`, instalación por usuario sin permisos de administrador).

## Ejecutarlo

1. En GitHub, abre AccordoBackend → pestaña **Actions** → **Instalador Windows**.
2. Pulsa **Run workflow** (puedes indicar una rama de AccordoFrontend; por defecto `main`).
3. Al terminar, descarga el artefacto `accordo-windows-installers`.

Solo se ejecuta a mano: desde el 01/12/2026, por decisión del propietario (no se distribuye instalador por ahora), crear una etiqueta de versión ya no lo dispara.

## Acceso a AccordoFrontend (privado)

GitHub no deja que un repositorio privado lea otro con el token automático. Hay dos opciones; basta una:

**Opción A — token de solo lectura (recomendada si quieres mantenerlo privado).**

1. GitHub → foto de perfil → *Settings* → *Developer settings* → *Personal access tokens* → *Fine-grained tokens* → *Generate new token*.
2. *Repository access*: solo `AccordoFrontend`. *Permissions*: *Contents* → *Read-only*.
3. Copia el token. En AccordoBackend → *Settings* → *Secrets and variables* → *Actions* → *New repository secret*: nombre `FRONTEND_REPO_TOKEN`, valor el token.

**Opción B — hacer público AccordoFrontend.** Entonces no hace falta ningún secreto.

## Estado de verificación

El instalador está configurado pero **aún no se ha generado ni probado en Windows**. Este documento se actualizará con el resultado de la primera ejecución.
