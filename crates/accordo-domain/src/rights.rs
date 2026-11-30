//! Derechos, procedencia y política de exportación.
//!
//! ACCORDO registra quién hizo qué y en qué condiciones. Esto ayuda al
//! usuario a decidir, pero no constituye asesoría legal ni garantiza que un
//! uso sea lícito.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Rol de una persona (o modelo) respecto al material.
///
/// Arreglar o transcribir NO convierte a nadie en compositor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    Composer,
    Lyricist,
    Arranger,
    Transcriber,
    Performer,
    Producer,
    Editor,
    AiModel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contributor {
    pub id: Uuid,
    pub name: String,
    pub role: Role,
    /// `true` si el usuario lo declaró; `false` si proviene de metadatos importados.
    pub declared_by_user: bool,
    /// Propietario de una obra registrada: no se puede quitar ni cambiar.
    #[serde(default)]
    pub locked: bool,
}

/// Capa de derechos a la que se refiere un registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RightsLayer {
    Composition,
    Lyrics,
    Arrangement,
    Performance,
    Recording,
    Samples,
    Edition,
    AiContent,
}

/// Estado del material.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RightsStatus {
    /// Creación propia del usuario.
    Original,
    /// Obra en dominio público (verificado por el usuario).
    PublicDomain,
    /// Licencia abierta identificada por SPDX (p. ej. "CC-BY-4.0", "CC0-1.0").
    OpenLicense { spdx: String },
    /// Material protegido; `permission` describe la licencia o permiso obtenido, si existe.
    Protected { permission: Option<String> },
    /// Procedencia desconocida.
    Unknown,
    /// Generado por un modelo de IA.
    AiGenerated {
        model: String,
        output_license: Option<String>,
    },
}

/// A qué se refiere un registro de derechos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum RightsSubject {
    Project,
    Asset(Uuid),
    Track(Uuid),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RightsRecord {
    pub id: Uuid,
    pub subject: RightsSubject,
    pub layer: RightsLayer,
    pub status: RightsStatus,
    /// Autor original conocido u otra atribución.
    pub attribution: Option<String>,
    /// Fuente (archivo, editorial, URL de licencia…).
    pub source: Option<String>,
    /// Notas o evidencia aportada por el usuario.
    pub notes: Option<String>,
    /// Derivado de una obra registrada: la atribución (propietario), la capa
    /// y el sujeto no pueden cambiarse ni el registro borrarse. El estado sí
    /// (p. ej. cuando el usuario obtiene un permiso).
    #[serde(default)]
    pub locked: bool,
}

/// `true` si el registro declara el propietario de una obra (composición o
/// letra con autor conocido y estado clasificado).
pub fn is_registered_source(r: &RightsRecord) -> bool {
    matches!(r.layer, RightsLayer::Composition | RightsLayer::Lyrics)
        && r.attribution
            .as_deref()
            .is_some_and(|a| !a.trim().is_empty())
        && !matches!(
            r.status,
            RightsStatus::Unknown | RightsStatus::AiGenerated { .. }
        )
}

/// Copias bloqueadas, para `subject`, de los registros de propietario
/// (registrados o ya bloqueados) que tengan alguno de los sujetos `from`.
pub fn derived_owner_records(
    records: &[RightsRecord],
    from: &[RightsSubject],
    subject: RightsSubject,
    note: &str,
) -> Vec<RightsRecord> {
    let mut out: Vec<RightsRecord> = Vec::new();
    for r in records
        .iter()
        .filter(|r| from.contains(&r.subject) && (r.locked || is_registered_source(r)))
        .filter(|r| matches!(r.layer, RightsLayer::Composition | RightsLayer::Lyrics))
    {
        if out
            .iter()
            .any(|o| o.layer == r.layer && o.attribution == r.attribution)
        {
            continue;
        }
        out.push(RightsRecord {
            id: Uuid::new_v4(),
            subject,
            layer: r.layer,
            status: r.status.clone(),
            attribution: r.attribution.clone(),
            source: r.source.clone(),
            notes: Some(note.to_owned()),
            locked: true,
        });
    }
    out
}

/// La obra del proyecto está registrada (hay propietarios bloqueados).
pub fn project_is_registered(p: &crate::Project) -> bool {
    p.rights.iter().any(|r| r.locked) || p.contributors.iter().any(|c| c.locked)
}

/// Hay arreglo: un registro de la capa de arreglo, o una parte escrita por el
/// usuario que no deriva de la obra registrada.
pub fn project_has_arrangement(p: &crate::Project) -> bool {
    p.rights.iter().any(|r| r.layer == RightsLayer::Arrangement)
        || p.tracks.iter().any(|t| {
            t.part.as_ref().is_some_and(|part| !part.notes.is_empty())
                && !p
                    .rights
                    .iter()
                    .any(|r| r.locked && r.subject == RightsSubject::Track(t.id))
        })
}

/// Reglas para los cambios que pide el usuario (no para deshacer/rehacer):
/// en una obra registrada no se cambia ni se quita al propietario, ni se
/// añaden compositores o letristas; el arreglista solo se puede poner si hay
/// un arreglo.
pub fn check_user_command(
    p: &crate::Project,
    cmd: &crate::Command,
) -> Result<(), crate::DomainError> {
    use crate::{Command, DomainError};
    match cmd {
        Command::Batch { commands, .. } => {
            for c in commands {
                check_user_command(p, c)?;
            }
        }
        Command::UpdateRights { record } => {
            if let Some(old) = p.rights.iter().find(|r| r.id == record.id) {
                if old.locked
                    && (record.attribution != old.attribution
                        || record.layer != old.layer
                        || record.subject != old.subject
                        || !record.locked)
                {
                    return Err(DomainError::OwnerLocked);
                }
            }
        }
        Command::RemoveRights { id } => {
            if p.rights.iter().any(|r| r.id == *id && r.locked) {
                return Err(DomainError::OwnerLocked);
            }
        }
        Command::AddRights { record } => {
            let owner_layer =
                matches!(record.layer, RightsLayer::Composition | RightsLayer::Lyrics);
            let covered = p.rights.iter().any(|r| {
                r.locked
                    && r.layer == record.layer
                    && (r.subject == record.subject || record.subject == RightsSubject::Project)
            });
            if record.locked || (owner_layer && covered) {
                return Err(DomainError::OwnerLocked);
            }
        }
        Command::RemoveContributor { id } => {
            if p.contributors.iter().any(|c| c.id == *id && c.locked) {
                return Err(DomainError::OwnerLocked);
            }
        }
        Command::AddContributor { contributor } => {
            if project_is_registered(p) {
                match contributor.role {
                    Role::Composer | Role::Lyricist => return Err(DomainError::OwnerLocked),
                    Role::Arranger if !project_has_arrangement(p) => {
                        return Err(DomainError::ArrangerWithoutArrangement);
                    }
                    _ => {}
                }
            }
            if contributor.locked {
                return Err(DomainError::OwnerLocked);
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportPurpose {
    /// Uso personal, estudio o práctica.
    Private,
    /// Publicación, distribución o uso comercial.
    Distribution,
}

/// Resultado de evaluar una exportación.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", content = "reasons", rename_all = "snake_case")]
pub enum ExportDecision {
    Allowed,
    /// Se permite mostrando avisos (códigos de mensaje para la interfaz).
    AllowedWithWarnings(Vec<String>),
    /// Requiere que el usuario confirme explícitamente que tiene permiso.
    RequiresConfirmation(Vec<String>),
    /// No se permite hasta que el usuario clasifique o resuelva el material.
    Blocked(Vec<String>),
}

fn is_non_commercial(spdx: &str) -> bool {
    spdx.to_ascii_uppercase().contains("-NC")
}

/// Evalúa si los registros permiten exportar con el propósito indicado.
///
/// Reglas (sección 14 del documento de planeación):
/// - Desconocido: aviso en uso privado; bloqueado para distribuir.
/// - Protegido sin permiso declarado: aviso en privado; confirmación para distribuir.
/// - Licencia NC: bloqueada para distribución comercial (se avisa).
/// - Generado por IA: permitido con etiqueta obligatoria (aviso).
pub fn evaluate_export(records: &[RightsRecord], purpose: ExportPurpose) -> ExportDecision {
    let mut warnings = Vec::new();
    let mut confirmations = Vec::new();
    let mut blockers = Vec::new();

    for r in records {
        match (&r.status, purpose) {
            (RightsStatus::Original | RightsStatus::PublicDomain, _) => {}
            (RightsStatus::OpenLicense { spdx }, ExportPurpose::Distribution) => {
                warnings.push("rights.attribution_required".to_owned());
                if is_non_commercial(spdx) {
                    warnings.push("rights.non_commercial_license".to_owned());
                }
                if spdx.to_ascii_uppercase().contains("-ND") {
                    confirmations.push("rights.no_derivatives_license".to_owned());
                }
            }
            (RightsStatus::OpenLicense { .. }, ExportPurpose::Private) => {}
            (RightsStatus::Protected { permission }, ExportPurpose::Private) => {
                if permission.is_none() {
                    warnings.push("rights.protected_private_use".to_owned());
                }
            }
            (RightsStatus::Protected { permission }, ExportPurpose::Distribution) => {
                if permission.is_none() {
                    confirmations.push("rights.protected_needs_permission".to_owned());
                } else {
                    warnings.push("rights.protected_with_permission".to_owned());
                }
            }
            (RightsStatus::Unknown, ExportPurpose::Private) => {
                warnings.push("rights.unknown_origin".to_owned());
            }
            (RightsStatus::Unknown, ExportPurpose::Distribution) => {
                blockers.push("rights.unknown_origin_blocks_distribution".to_owned());
            }
            (RightsStatus::AiGenerated { .. }, _) => {
                warnings.push("rights.ai_label_required".to_owned());
            }
        }
    }

    warnings.dedup();
    if !blockers.is_empty() {
        ExportDecision::Blocked(blockers)
    } else if !confirmations.is_empty() {
        ExportDecision::RequiresConfirmation(confirmations)
    } else if !warnings.is_empty() {
        ExportDecision::AllowedWithWarnings(warnings)
    } else {
        ExportDecision::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(status: RightsStatus) -> RightsRecord {
        RightsRecord {
            id: Uuid::new_v4(),
            subject: RightsSubject::Project,
            layer: RightsLayer::Composition,
            status,
            attribution: None,
            source: None,
            notes: None,
            locked: false,
        }
    }

    #[test]
    fn original_is_free() {
        let r = [record(RightsStatus::Original)];
        assert_eq!(
            evaluate_export(&r, ExportPurpose::Distribution),
            ExportDecision::Allowed
        );
    }

    #[test]
    fn unknown_blocks_distribution_only() {
        let r = [record(RightsStatus::Unknown)];
        assert!(matches!(
            evaluate_export(&r, ExportPurpose::Private),
            ExportDecision::AllowedWithWarnings(_)
        ));
        assert!(matches!(
            evaluate_export(&r, ExportPurpose::Distribution),
            ExportDecision::Blocked(_)
        ));
    }

    #[test]
    fn protected_requires_confirmation_to_distribute() {
        let r = [record(RightsStatus::Protected { permission: None })];
        assert!(matches!(
            evaluate_export(&r, ExportPurpose::Distribution),
            ExportDecision::RequiresConfirmation(_)
        ));
        let r = [record(RightsStatus::Protected {
            permission: Some("Licencia de arreglo firmada 2026-11-01".into()),
        })];
        assert!(matches!(
            evaluate_export(&r, ExportPurpose::Distribution),
            ExportDecision::AllowedWithWarnings(_)
        ));
    }

    #[test]
    fn non_commercial_and_no_derivatives() {
        let r = [record(RightsStatus::OpenLicense {
            spdx: "CC-BY-NC-ND-4.0".into(),
        })];
        match evaluate_export(&r, ExportPurpose::Distribution) {
            ExportDecision::RequiresConfirmation(reasons) => {
                assert_eq!(reasons, vec!["rights.no_derivatives_license".to_owned()]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn blocker_wins_over_warnings() {
        let r = [
            record(RightsStatus::AiGenerated {
                model: "amt".into(),
                output_license: None,
            }),
            record(RightsStatus::Unknown),
        ];
        assert!(matches!(
            evaluate_export(&r, ExportPurpose::Distribution),
            ExportDecision::Blocked(_)
        ));
    }
}
