//! Plantillas de referencia de los ritmos del catálogo.
//!
//! Se aprendieron con [`crate::autolearn`] de las grabaciones que envió la
//! persona usuaria (una por ritmo), sin alinearlas a mano, y se validaron
//! aprendiendo con una mitad de cada grabación y reconociendo la otra entre
//! todas. Están en `data/referencias.json` (solo los golpes del patrón, nunca
//! audio) y las genera el ejemplo `validar_plantillas` del escritorio.
//!
//! **No están validadas por un músico**: cada una explica en sus notas de qué
//! grabación sale, cómo se aprendió y qué tan constante resultó. Sustituyen a
//! los borradores escritos a mano antes de tener grabaciones (ver
//! [`RETIRED`]).

use std::sync::OnceLock;

use uuid::Uuid;

use crate::RhythmPattern;

const DATA: &str = include_str!("../data/referencias.json");

/// Borradores escritos a mano (1–13, antes de tener grabaciones; incluye los
/// de ritmos quitados del catálogo): se borran de la biblioteca.
pub const RETIRED: &[Uuid] = &[
    draft_id(1),
    draft_id(2),
    draft_id(3),
    draft_id(4),
    draft_id(5),
    draft_id(6),
    draft_id(7),
    draft_id(8),
    draft_id(9),
    draft_id(10),
    draft_id(11),
    draft_id(12),
    draft_id(13),
];

const fn draft_id(n: u128) -> Uuid {
    Uuid::from_u128(0x0acc_0d0a_0000_4000_8000_0000_0000_0000 | n)
}

/// Identificador fijo de la plantilla de referencia del ritmo `index` del
/// catálogo (para no duplicarla al volver a añadirla).
pub const fn reference_id(index: usize) -> Uuid {
    Uuid::from_u128(0x0acc_0de0_0000_4000_8000_0000_0000_0000 | index as u128)
}

/// Plantillas de referencia (una por ritmo que tiene grabación).
pub fn references() -> &'static [RhythmPattern] {
    static CELL: OnceLock<Vec<RhythmPattern>> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(DATA).expect("data/referencias.json válido"))
}

/// Ritmos del catálogo sin plantilla de referencia y el motivo.
pub fn without_reference() -> Vec<(&'static str, &'static str)> {
    crate::genres::GENRES
        .iter()
        .filter(|g| {
            !references()
                .iter()
                .any(|p| p.genre_id.as_deref() == Some(g.id))
        })
        .map(|g| (g.id, "No hay una grabación de referencia de este ritmo."))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genres::GENRES;

    #[test]
    fn references_are_valid_unvalidated_explained_and_stable() {
        let all = references();
        let mut ids = std::collections::HashSet::new();
        for p in all {
            p.validate().unwrap();
            assert!(!p.validated, "{}", p.genre);
            assert!(ids.insert(p.id));
            assert!(!RETIRED.contains(&p.id));
            let g = crate::genres::genre(p.genre_id.as_deref().unwrap()).unwrap();
            let index = GENRES.iter().position(|x| x.id == g.id).unwrap();
            assert_eq!(p.id, reference_id(index));
            assert!(
                p.notes.contains("sin validar") && p.notes.contains("grabación"),
                "{}",
                p.notes
            );
            assert!(p.source.as_deref().is_some_and(|s| s.ends_with(".m4a")));
            if !g.meters.is_empty() {
                assert!(
                    g.meters.contains(&(p.meter.numerator, p.meter.denominator)),
                    "{}",
                    g.id
                );
            }
        }
        // Una por ritmo del catálogo.
        assert_eq!(all.len(), GENRES.len());
        assert!(without_reference().is_empty());
    }
}
