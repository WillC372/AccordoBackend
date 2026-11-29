//! Formato de proyecto nativo de ACCORDO.
//!
//! Un proyecto es una carpeta-paquete `Nombre.accordo/`:
//!
//! ```text
//! Nombre.accordo/
//! ├─ project.db     SQLite: estructura musical, derechos, versiones
//! ├─ media/         audio direccionado por SHA-256 (nunca dentro de SQLite)
//! ├─ cache/         datos regenerables (picos, espectrogramas)
//! ├─ renders/       SVG/PDF generados (regenerables)
//! └─ recovery/      autoguardado y copias de seguridad rotativas
//! ```

mod codec;
pub mod schema;

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use accordo_domain::{AssetRef, DomainError, Project};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

pub const PACKAGE_EXTENSION: &str = "accordo";
const DB_FILE: &str = "project.db";
const RECOVERY_FILE: &str = "autosave.json.gz";
/// Número de copias de seguridad rotativas que se conservan.
pub const BACKUPS_KEPT: usize = 10;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid project data: {0}")]
    Domain(#[from] DomainError),
    #[error("{0} is not an ACCORDO project package")]
    NotAPackage(PathBuf),
    #[error("{0} already exists")]
    AlreadyExists(PathBuf),
    #[error("project format {found} is newer than supported {supported}; update ACCORDO")]
    NewerFormat { found: u32, supported: u32 },
    #[error("database schema {found} is newer than supported {supported}; update ACCORDO")]
    NewerSchema { found: u32, supported: u32 },
    #[error("project file is corrupt: {0}")]
    Corrupt(String),
    #[error("version {0} not found")]
    VersionNotFound(Uuid),
}

impl StoreError {
    /// Código estable para la interfaz.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "store.io",
            Self::Sqlite(_) => "store.database",
            Self::Json(_) => "store.serialization",
            Self::Domain(_) => "store.invalid_data",
            Self::NotAPackage(_) => "store.not_a_package",
            Self::AlreadyExists(_) => "store.already_exists",
            Self::NewerFormat { .. } | Self::NewerSchema { .. } => "store.newer_format",
            Self::Corrupt(_) => "store.corrupt",
            Self::VersionNotFound(_) => "store.version_not_found",
        }
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Escribe un archivo de forma atómica: temporal + `fsync` + renombrado.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4().simple()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn compress_json<T: Serialize>(value: &T) -> Result<Vec<u8>, StoreError> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    serde_json::to_writer(&mut enc, value)?;
    Ok(enc.finish()?)
}

fn decompress_json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, StoreError> {
    let mut json = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut json)?;
    Ok(serde_json::from_slice(&json)?)
}

/// Metadatos de una versión guardada.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    /// "user" o el identificador del modelo de IA que la propuso.
    pub author: String,
    pub created_ms: i64,
}

/// Datos de recuperación tras un cierre inesperado.
#[derive(Clone, Debug, PartialEq)]
pub struct Recovery {
    pub project: Project,
    pub written_ms: i64,
}

/// Paquete de proyecto abierto en disco.
pub struct ProjectPackage {
    root: PathBuf,
    conn: Connection,
}

impl ProjectPackage {
    /// Crea un paquete nuevo. Se construye en una carpeta temporal hermana y
    /// se renombra al final: nunca queda un paquete a medio crear.
    pub fn create(root: impl AsRef<Path>, project: &Project) -> Result<Self, StoreError> {
        let root = root.as_ref().to_path_buf();
        if root.exists() {
            return Err(StoreError::AlreadyExists(root));
        }
        let parent = root.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(".accordo-new-{}", Uuid::new_v4().simple()));
        fs::create_dir(&tmp)?;
        let result = (|| {
            for dir in ["media", "cache", "renders", "recovery"] {
                fs::create_dir(tmp.join(dir))?;
            }
            let mut conn = Connection::open(tmp.join(DB_FILE))?;
            schema::configure(&conn)?;
            schema::migrate(&mut conn)?;
            let tx = conn.transaction()?;
            codec::write_project(&tx, project)?;
            tx.commit()?;
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
            drop(conn);
            Ok::<(), StoreError>(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        fs::rename(&tmp, &root)?;
        Self::open(root)
    }

    /// Abre un paquete existente, aplicando migraciones si hace falta.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, StoreError> {
        let root = root.as_ref().to_path_buf();
        let db = root.join(DB_FILE);
        if !db.is_file() {
            return Err(StoreError::NotAPackage(root));
        }
        let mut conn = Connection::open(&db)?;
        schema::configure(&conn)?;
        schema::migrate(&mut conn)?;
        for dir in ["media", "cache", "renders", "recovery"] {
            fs::create_dir_all(root.join(dir))?;
        }
        Ok(Self { root, conn })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn load(&self) -> Result<Project, StoreError> {
        codec::read_project(&self.conn)
    }

    /// Guarda el proyecto en una sola transacción y hace una copia de
    /// seguridad rotativa del estado anterior. Borra el autoguardado.
    pub fn save(&mut self, project: &mut Project) -> Result<(), StoreError> {
        self.backup()?;
        project.modified_ms = now_ms();
        let tx = self.conn.transaction()?;
        codec::write_project(&tx, project)?;
        tx.commit()?;
        self.clear_recovery()?;
        Ok(())
    }

    /// Guarda una copia completa en otra ubicación (incluye los medios usados).
    pub fn save_as(
        &self,
        project: &Project,
        dest: impl AsRef<Path>,
    ) -> Result<ProjectPackage, StoreError> {
        let mut copy = project.clone();
        copy.id = Uuid::new_v4();
        let pkg = ProjectPackage::create(dest, &copy)?;
        for asset in &project.assets {
            let src = self.root.join(&asset.relative_path);
            if src.is_file() {
                fs::copy(&src, pkg.root.join(&asset.relative_path))?;
            }
        }
        Ok(pkg)
    }

    fn backup(&self) -> Result<(), StoreError> {
        let dir = self.root.join("recovery").join("backups");
        fs::create_dir_all(&dir)?;
        let target = dir.join(format!("project-{}.db", now_ms()));
        // VACUUM INTO produce una copia consistente aunque haya WAL pendiente.
        self.conn
            .execute("VACUUM INTO ?1", [target.to_string_lossy().as_ref()])?;
        let mut backups: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "db"))
            .collect();
        backups.sort();
        while backups.len() > BACKUPS_KEPT {
            fs::remove_file(backups.remove(0))?;
        }
        Ok(())
    }

    pub fn backups(&self) -> Result<Vec<PathBuf>, StoreError> {
        let dir = self.root.join("recovery").join("backups");
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut v: Vec<PathBuf> = fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        v.sort();
        Ok(v)
    }

    // ---------- Autoguardado y recuperación ----------

    /// Escribe el estado actual (sin guardar) para recuperarlo tras un cierre inesperado.
    pub fn write_recovery(&self, project: &Project) -> Result<(), StoreError> {
        let bytes = compress_json(&(now_ms(), project))?;
        write_atomic(&self.root.join("recovery").join(RECOVERY_FILE), &bytes)
    }

    /// Devuelve el autoguardado si existe y es más reciente que el último guardado.
    pub fn read_recovery(&self) -> Result<Option<Recovery>, StoreError> {
        let path = self.root.join("recovery").join(RECOVERY_FILE);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let (written_ms, project): (i64, Project) = decompress_json(&bytes)?;
        let saved_ms: i64 = self
            .conn
            .query_row("SELECT modified_ms FROM project", [], |r| r.get(0))?;
        if written_ms < saved_ms {
            return Ok(None);
        }
        Ok(Some(Recovery {
            project,
            written_ms,
        }))
    }

    pub fn clear_recovery(&self) -> Result<(), StoreError> {
        match fs::remove_file(self.root.join("recovery").join(RECOVERY_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    // ---------- Medios ----------

    /// Copia un archivo a `media/` con nombre por hash (sin duplicar contenido
    /// ya importado) y devuelve su referencia. No modifica el proyecto.
    pub fn import_media(&self, source: impl AsRef<Path>) -> Result<AssetRef, StoreError> {
        let source = source.as_ref();
        let (sha256, byte_len) = hash_file(source)?;
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| e.chars().all(|c| c.is_ascii_alphanumeric()) && e.len() <= 8)
            .unwrap_or_else(|| "bin".into());
        let relative_path = format!("media/{sha256}.{ext}");
        let dest = self.root.join(&relative_path);
        if !dest.is_file() {
            let tmp = dest.with_extension("partial");
            fs::copy(source, &tmp)?;
            // En Windows, FlushFileBuffers exige un manejador con permiso de escritura.
            fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
            fs::rename(&tmp, &dest)?;
        }
        Ok(AssetRef {
            id: Uuid::new_v4(),
            sha256,
            original_name: source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            relative_path,
            byte_len,
            format: ext,
            sample_rate: None,
            channels: None,
            frames: None,
        })
    }

    /// Medios referenciados que no están en disco o cuyo tamaño no coincide.
    pub fn missing_media(&self, project: &Project) -> Vec<Uuid> {
        project
            .assets
            .iter()
            .filter(|a| {
                fs::metadata(self.root.join(&a.relative_path))
                    .map(|m| m.len() != a.byte_len)
                    .unwrap_or(true)
            })
            .map(|a| a.id)
            .collect()
    }

    /// Verificación completa por hash (más lenta).
    pub fn corrupted_media(&self, project: &Project) -> Result<Vec<Uuid>, StoreError> {
        let mut bad = Vec::new();
        for a in &project.assets {
            match hash_file(self.root.join(&a.relative_path)) {
                Ok((h, _)) if h == a.sha256 => {}
                _ => bad.push(a.id),
            }
        }
        Ok(bad)
    }

    // ---------- Versiones ----------

    /// Guarda una instantánea con nombre del proyecto.
    pub fn create_version(
        &self,
        project: &Project,
        name: &str,
        author: &str,
        parent_id: Option<Uuid>,
    ) -> Result<VersionInfo, StoreError> {
        let info = VersionInfo {
            id: Uuid::new_v4(),
            parent_id,
            name: name.to_owned(),
            author: author.to_owned(),
            created_ms: now_ms(),
        };
        self.conn.execute(
            "INSERT INTO version(id, parent_id, name, author, created_ms, snapshot)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                info.id.to_string(),
                info.parent_id.map(|p| p.to_string()),
                info.name,
                info.author,
                info.created_ms,
                compress_json(project)?
            ],
        )?;
        Ok(info)
    }

    pub fn list_versions(&self) -> Result<Vec<VersionInfo>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_id, name, author, created_ms FROM version ORDER BY created_ms, rowid",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let parent: Option<String> = r.get(1)?;
            out.push(VersionInfo {
                id: Uuid::parse_str(&id).map_err(|e| StoreError::Corrupt(e.to_string()))?,
                parent_id: parent
                    .map(|p| Uuid::parse_str(&p).map_err(|e| StoreError::Corrupt(e.to_string())))
                    .transpose()?,
                name: r.get(2)?,
                author: r.get(3)?,
                created_ms: r.get(4)?,
            });
        }
        Ok(out)
    }

    /// Recupera el proyecto tal como estaba en una versión.
    pub fn load_version(&self, id: Uuid) -> Result<Project, StoreError> {
        let blob: Vec<u8> = self
            .conn
            .query_row(
                "SELECT snapshot FROM version WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StoreError::VersionNotFound(id))?;
        decompress_json(&blob)
    }
}

/// SHA-256 en hexadecimal y tamaño en bytes, leyendo por bloques.
pub fn hash_file(path: impl AsRef<Path>) -> Result<(String, u64), StoreError> {
    let mut f = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut len = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
    Ok((hex::encode(hasher.finalize()), len))
}

#[cfg(test)]
mod tests;
