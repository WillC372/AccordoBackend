//! Estado de la aplicación: proyecto abierto, historial y proyectos recientes.
//!
//! No depende de Tauri, para poder probarlo directamente.

use std::fs;
use std::path::{Path, PathBuf};

use accordo_domain::{Command, DomainError, History, Project, Step, TrackKind};
use accordo_store::{ProjectPackage, StoreError, VersionInfo, now_ms};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Error serializable hacia la interfaz: `code` se traduce en el cliente.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        Self::new(e.code(), e.to_string())
    }
}

impl From<DomainError> for ApiError {
    fn from(e: DomainError) -> Self {
        Self::new(e.code(), e.to_string())
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackView {
    pub id: Uuid,
    pub name: String,
    pub kind: TrackKind,
    pub color: u8,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub instrument_id: Option<String>,
    pub note_count: usize,
    pub clip_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub id: Uuid,
    pub path: String,
    pub title: String,
    pub description: String,
    pub created_ms: i64,
    pub modified_ms: i64,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub tempo_bpm: f64,
    pub tempo_changes: usize,
    pub meter: (u8, u8),
    pub key_fifths: i8,
    pub key_mode: accordo_domain::Mode,
    /// Tónica en español, p. ej. "Mi♭".
    pub key_tonic: String,
    pub tracks: Vec<TrackView>,
    pub contributors: Vec<accordo_domain::Contributor>,
    pub rights: Vec<accordo_domain::RightsRecord>,
    pub missing_media: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub path: String,
    pub title: String,
    pub opened_ms: i64,
    #[serde(default)]
    pub missing: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    pub project: ProjectView,
    /// Hay trabajo sin guardar de una sesión que terminó inesperadamente.
    pub recovery_available: bool,
    pub recovery_written_ms: Option<i64>,
}

struct OpenProject {
    pkg: ProjectPackage,
    project: Project,
    history: History,
    last_autosaved_state: u64,
}

pub struct Session {
    open: Option<OpenProject>,
    data_dir: PathBuf,
}

const MAX_RECENT: usize = 20;

fn tonic_name(key: accordo_domain::KeySignature) -> String {
    let (step, alter): (Step, i8) = key.tonic();
    let acc = match alter {
        -2 => "𝄫",
        -1 => "♭",
        1 => "♯",
        2 => "𝄪",
        _ => "",
    };
    format!("{}{}", step.name_es(), acc)
}

/// Convierte un título en un nombre de carpeta válido en Windows.
pub fn sanitize_file_name(title: &str) -> String {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let cleaned: String = title
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .collect();
    let mut name: String = cleaned
        .trim()
        .trim_end_matches('.')
        .chars()
        .take(80)
        .collect();
    name = name.trim().to_owned();
    if name.is_empty() || RESERVED.contains(&name.to_ascii_uppercase().as_str()) {
        name = "Proyecto".to_owned();
    }
    name
}

impl Session {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            open: None,
            data_dir,
        }
    }

    fn current(&self) -> ApiResult<&OpenProject> {
        self.open
            .as_ref()
            .ok_or_else(|| ApiError::new("session.no_project", "no project is open"))
    }

    fn current_mut(&mut self) -> ApiResult<&mut OpenProject> {
        self.open
            .as_mut()
            .ok_or_else(|| ApiError::new("session.no_project", "no project is open"))
    }

    fn view(&self) -> ApiResult<ProjectView> {
        let o = self.current()?;
        let p = &o.project;
        let initial_key = p.keys.changes()[0].key;
        let meter = p.meter.changes()[0].signature;
        Ok(ProjectView {
            id: p.id,
            path: o.pkg.root().to_string_lossy().into_owned(),
            title: p.title.clone(),
            description: p.description.clone(),
            created_ms: p.created_ms,
            modified_ms: p.modified_ms,
            dirty: o.history.is_dirty(),
            can_undo: o.history.can_undo(),
            can_redo: o.history.can_redo(),
            undo_label: o.history.undo_label().map(str::to_owned),
            tempo_bpm: p.tempo.changes()[0].bpm,
            tempo_changes: p.tempo.changes().len(),
            meter: (meter.numerator, meter.denominator),
            key_fifths: initial_key.fifths,
            key_mode: initial_key.mode,
            key_tonic: tonic_name(initial_key),
            tracks: p
                .tracks
                .iter()
                .map(|t| TrackView {
                    id: t.id,
                    name: t.name.clone(),
                    kind: t.kind,
                    color: t.color,
                    volume_db: t.volume_db,
                    pan: t.pan,
                    mute: t.mute,
                    solo: t.solo,
                    instrument_id: t.part.as_ref().map(|p| p.instrument_id.clone()),
                    note_count: t.part.as_ref().map_or(0, |p| p.notes.len()),
                    clip_count: t.clips.len(),
                })
                .collect(),
            contributors: p.contributors.clone(),
            rights: p.rights.clone(),
            missing_media: o.pkg.missing_media(p),
        })
    }

    pub fn create_project(&mut self, parent_dir: &Path, title: &str) -> ApiResult<ProjectView> {
        if !parent_dir.is_dir() {
            return Err(ApiError::new(
                "session.invalid_folder",
                format!("{} is not a folder", parent_dir.display()),
            ));
        }
        let project = Project::new(title, now_ms())?;
        let base = sanitize_file_name(title);
        let mut path = parent_dir.join(format!("{base}.{}", accordo_store::PACKAGE_EXTENSION));
        let mut n = 2;
        while path.exists() {
            path = parent_dir.join(format!("{base} ({n}).{}", accordo_store::PACKAGE_EXTENSION));
            n += 1;
        }
        let pkg = ProjectPackage::create(&path, &project)?;
        self.open = Some(OpenProject {
            pkg,
            project,
            history: History::new(),
            last_autosaved_state: 0,
        });
        self.touch_recent()?;
        self.view()
    }

    pub fn open_project(&mut self, path: &Path) -> ApiResult<OpenResult> {
        let pkg = ProjectPackage::open(path)?;
        let project = pkg.load()?;
        let recovery = pkg.read_recovery()?;
        self.open = Some(OpenProject {
            pkg,
            project,
            history: History::new(),
            last_autosaved_state: 0,
        });
        self.touch_recent()?;
        Ok(OpenResult {
            project: self.view()?,
            recovery_available: recovery.is_some(),
            recovery_written_ms: recovery.map(|r| r.written_ms),
        })
    }

    /// Aplica el autoguardado como un cambio deshacible (no se guarda hasta que el usuario guarde).
    pub fn apply_recovery(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        let recovery = o
            .pkg
            .read_recovery()?
            .ok_or_else(|| ApiError::new("session.no_recovery", "no recovery data"))?;
        o.history.execute(
            &mut o.project,
            Command::RestoreSnapshot {
                project: Box::new(recovery.project),
            },
        )?;
        self.view()
    }

    pub fn discard_recovery(&mut self) -> ApiResult<()> {
        self.current()?.pkg.clear_recovery()?;
        Ok(())
    }

    pub fn close_project(&mut self) -> ApiResult<()> {
        if let Some(o) = self.open.take() {
            // Cerrar sin guardar descarta también el autoguardado: la interfaz
            // pide confirmación antes de llamar aquí si hay cambios.
            o.pkg.clear_recovery()?;
        }
        Ok(())
    }

    pub fn project_view(&self) -> ApiResult<Option<ProjectView>> {
        if self.open.is_none() {
            return Ok(None);
        }
        self.view().map(Some)
    }

    pub fn execute(&mut self, command: Command) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.history.execute(&mut o.project, command)?;
        self.view()
    }

    pub fn undo(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.history.undo(&mut o.project)?;
        self.view()
    }

    pub fn redo(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.history.redo(&mut o.project)?;
        self.view()
    }

    pub fn save(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.pkg.save(&mut o.project)?;
        o.history.mark_saved();
        o.last_autosaved_state = o.history.state_id();
        self.touch_recent()?;
        self.view()
    }

    /// Escribe el autoguardado si hay cambios desde el último. Devuelve si escribió.
    pub fn autosave_if_needed(&mut self) -> ApiResult<bool> {
        let Some(o) = self.open.as_mut() else {
            return Ok(false);
        };
        let state = o.history.state_id();
        if !o.history.is_dirty() || state == o.last_autosaved_state {
            return Ok(false);
        }
        o.pkg.write_recovery(&o.project)?;
        o.last_autosaved_state = state;
        Ok(true)
    }

    pub fn create_version(&mut self, name: &str) -> ApiResult<VersionInfo> {
        let o = self.current()?;
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::new(
                "session.empty_version_name",
                "version name is empty",
            ));
        }
        let parent = o.pkg.list_versions()?.last().map(|v| v.id);
        Ok(o.pkg.create_version(&o.project, name, "user", parent)?)
    }

    pub fn list_versions(&self) -> ApiResult<Vec<VersionInfo>> {
        Ok(self.current()?.pkg.list_versions()?)
    }

    /// Restaura una versión como cambio deshacible; antes guarda el estado actual como versión.
    pub fn restore_version(&mut self, id: Uuid) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        let snapshot = o.pkg.load_version(id)?;
        let name = o
            .pkg
            .list_versions()?
            .into_iter()
            .find(|v| v.id == id)
            .map(|v| v.name)
            .unwrap_or_default();
        o.pkg.create_version(
            &o.project,
            &format!("Antes de restaurar «{name}»"),
            "user",
            Some(id),
        )?;
        o.history.execute(
            &mut o.project,
            Command::RestoreSnapshot {
                project: Box::new(snapshot),
            },
        )?;
        self.view()
    }

    /// Evalúa los registros de derechos para un propósito de exportación.
    pub fn export_check(
        &self,
        purpose: accordo_domain::ExportPurpose,
    ) -> ApiResult<accordo_domain::ExportDecision> {
        let p = &self.current()?.project;
        if p.rights.is_empty() {
            // Sin clasificar equivale a procedencia desconocida.
            return Ok(accordo_domain::evaluate_export(
                &[accordo_domain::RightsRecord {
                    id: Uuid::nil(),
                    subject: accordo_domain::RightsSubject::Project,
                    layer: accordo_domain::RightsLayer::Composition,
                    status: accordo_domain::RightsStatus::Unknown,
                    attribution: None,
                    source: None,
                    notes: None,
                }],
                purpose,
            ));
        }
        Ok(accordo_domain::evaluate_export(&p.rights, purpose))
    }

    // ---------- Proyectos recientes ----------

    fn recent_file(&self) -> PathBuf {
        self.data_dir.join("recent.json")
    }

    fn read_recent(&self) -> Vec<RecentProject> {
        fs::read(self.recent_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn touch_recent(&self) -> ApiResult<()> {
        let o = self.current()?;
        let path = o.pkg.root().to_string_lossy().into_owned();
        let mut list = self.read_recent();
        list.retain(|r| r.path != path);
        list.insert(
            0,
            RecentProject {
                path,
                title: o.project.title.clone(),
                opened_ms: now_ms(),
                missing: false,
            },
        );
        list.truncate(MAX_RECENT);
        fs::create_dir_all(&self.data_dir).map_err(StoreError::from)?;
        let tmp = self.recent_file().with_extension("json.tmp");
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(&list).map_err(StoreError::from)?,
        )
        .map_err(StoreError::from)?;
        fs::rename(&tmp, self.recent_file()).map_err(StoreError::from)?;
        Ok(())
    }

    pub fn recent_projects(&self) -> Vec<RecentProject> {
        self.read_recent()
            .into_iter()
            .map(|mut r| {
                r.missing = !Path::new(&r.path).join("project.db").is_file();
                r
            })
            .collect()
    }

    pub fn forget_recent(&self, path: &str) -> ApiResult<()> {
        let mut list = self.read_recent();
        list.retain(|r| r.path != path);
        fs::write(
            self.recent_file(),
            serde_json::to_vec_pretty(&list).map_err(StoreError::from)?,
        )
        .map_err(StoreError::from)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordo_domain::{Clef, Part, Staff, Track};

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new(dir.path().join("appdata"));
        (dir, s)
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(
            sanitize_file_name("Mi canción: versión 2/3?"),
            "Mi canción versión 23"
        );
        assert_eq!(sanitize_file_name("  ...  "), "Proyecto");
        assert_eq!(sanitize_file_name("con"), "Proyecto");
        assert_eq!(sanitize_file_name("Huayno."), "Huayno");
    }

    #[test]
    fn create_edit_save_reopen() {
        let (dir, mut s) = session();
        let v = s.create_project(dir.path(), "Huayno de prueba").unwrap();
        assert!(v.path.ends_with("Huayno de prueba.accordo"));
        assert!(!v.dirty);
        let track = Track::new_instrument(
            "Quena",
            Part::new(
                "andean.quena",
                vec![Staff {
                    clef: Clef::TREBLE,
                    lines: 5,
                }],
            ),
        );
        let v = s
            .execute(Command::AddTrack {
                index: 0,
                track: Box::new(track),
            })
            .unwrap();
        assert!(v.dirty && v.can_undo);
        assert_eq!(v.tracks.len(), 1);
        let v = s.save().unwrap();
        assert!(!v.dirty);
        let path = PathBuf::from(&v.path);
        s.close_project().unwrap();
        let r = s.open_project(&path).unwrap();
        assert_eq!(r.project.tracks[0].name, "Quena");
        assert!(!r.recovery_available);
        // Un segundo proyecto con el mismo título no sobrescribe el primero.
        let v2 = s.create_project(dir.path(), "Huayno de prueba").unwrap();
        assert!(v2.path.ends_with("Huayno de prueba (2).accordo"));
        let recent = s.recent_projects();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].path, v2.path);
    }

    #[test]
    fn autosave_and_recovery_after_crash() {
        let (dir, mut s) = session();
        let v = s.create_project(dir.path(), "Recuperable").unwrap();
        assert!(
            !s.autosave_if_needed().unwrap(),
            "sin cambios no se autoguarda"
        );
        s.execute(Command::SetTitle {
            title: "Cambio sin guardar".into(),
        })
        .unwrap();
        assert!(s.autosave_if_needed().unwrap());
        assert!(
            !s.autosave_if_needed().unwrap(),
            "no repite si no hay cambios nuevos"
        );
        // Cierre inesperado: se pierde la sesión sin cerrar el proyecto.
        drop(s);
        let mut s = Session::new(dir.path().join("appdata"));
        let r = s.open_project(Path::new(&v.path)).unwrap();
        assert!(r.recovery_available);
        assert_eq!(r.project.title, "Recuperable");
        let v = s.apply_recovery().unwrap();
        assert_eq!(v.title, "Cambio sin guardar");
        assert!(v.dirty && v.can_undo);
        let v = s.undo().unwrap();
        assert_eq!(v.title, "Recuperable");
    }

    #[test]
    fn versions_restore_is_undoable_and_keeps_current_state() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Versiones").unwrap();
        let v1 = s.create_version("Idea inicial").unwrap();
        s.execute(Command::SetTitle {
            title: "Desarrollo".into(),
        })
        .unwrap();
        let v = s.restore_version(v1.id).unwrap();
        assert_eq!(v.title, "Versiones");
        let versions = s.list_versions().unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[1].name, "Antes de restaurar «Idea inicial»");
        assert_eq!(s.undo().unwrap().title, "Desarrollo");
        assert!(s.create_version("   ").is_err());
    }

    #[test]
    fn errors_have_codes() {
        let (dir, mut s) = session();
        assert_eq!(s.undo().unwrap_err().code, "session.no_project");
        assert_eq!(
            s.open_project(dir.path()).unwrap_err().code,
            "store.not_a_package"
        );
        s.create_project(dir.path(), "X").unwrap();
        let err = s
            .execute(Command::SetTempo {
                at: accordo_domain::Tick(0),
                bpm: 0.0,
            })
            .unwrap_err();
        assert_eq!(err.code, "domain.invalid_tempo");
    }

    #[test]
    fn missing_recent_projects_are_flagged() {
        let (dir, mut s) = session();
        let v = s.create_project(dir.path(), "Temporal").unwrap();
        s.close_project().unwrap();
        fs::remove_dir_all(&v.path).unwrap();
        let recent = s.recent_projects();
        assert!(recent[0].missing);
        s.forget_recent(&v.path).unwrap();
        assert!(s.recent_projects().is_empty());
    }
}
