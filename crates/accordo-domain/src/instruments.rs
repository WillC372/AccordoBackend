//! Catálogo de instrumentos: claves, transposición y registro sonoro.
//!
//! Los registros son los habituales de la literatura de orquestación. Los de
//! los instrumentos andinos son valores de partida que deben validarse con
//! intérpretes: varían por región y constructor (`needs_validation`).

use serde::Serialize;

use crate::model::{Clef, Part, Staff};
use crate::pitch::Interval;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Keyboards,
    Strings,
    Woodwinds,
    Brass,
    Percussion,
    Voice,
    Andean,
}

/// Definición de un instrumento.
#[derive(Clone, Debug, Serialize)]
pub struct InstrumentDef {
    pub id: &'static str,
    pub name_es: &'static str,
    pub family: Family,
    pub staves: &'static [Clef],
    /// Intervalo de lo escrito a lo que suena.
    pub transposition: Interval,
    /// Registro sonoro (MIDI, inclusive).
    pub low: u8,
    pub high: u8,
    /// Afinación, técnica o notas de escritura (español).
    pub notes_es: &'static str,
    /// Programa General MIDI (0–127) para reproducción y exportación.
    pub gm_program: u8,
    pub needs_validation: bool,
}

impl InstrumentDef {
    pub fn in_range(&self, midi: u8) -> bool {
        (self.low..=self.high).contains(&midi)
    }

    /// Crea una parte vacía con las claves y la transposición del instrumento.
    pub fn new_part(&self) -> Part {
        let staves = self
            .staves
            .iter()
            .map(|&clef| Staff {
                clef,
                lines: if clef == Clef::PERCUSSION && self.id == "andean.bombo" {
                    1
                } else {
                    5
                },
            })
            .collect();
        let mut part = Part::new(self.id, staves);
        part.transposition = self.transposition;
        part
    }
}

const OCT_DOWN: Interval = Interval::new(-7, -12);
const OCT_UP: Interval = Interval::new(7, 12);
const NONE: Interval = Interval::UNISON;
const TREBLE: &[Clef] = &[Clef::TREBLE];
const TREBLE_8VB: &[Clef] = &[Clef::TREBLE_8VB];
const BASS: &[Clef] = &[Clef::BASS];
const BASS_8VB: &[Clef] = &[Clef::BASS_8VB];
const ALTO: &[Clef] = &[Clef::ALTO];
const GRAND: &[Clef] = &[Clef::TREBLE, Clef::BASS];
const PERC: &[Clef] = &[Clef::PERCUSSION];

macro_rules! inst {
    ($id:expr, $name:expr, $fam:ident, $staves:expr, $tr:expr, $lo:expr, $hi:expr, $gm:expr, $val:expr, $notes:expr) => {
        InstrumentDef {
            id: $id,
            name_es: $name,
            family: Family::$fam,
            staves: $staves,
            transposition: $tr,
            low: $lo,
            high: $hi,
            notes_es: $notes,
            gm_program: $gm,
            needs_validation: $val,
        }
    };
}

/// Catálogo de instrumentos (Fase 2).
pub static CATALOG: &[InstrumentDef] = &[
    // Teclados
    inst!(
        "keys.piano",
        "Piano",
        Keyboards,
        GRAND,
        NONE,
        21,
        108,
        0,
        false,
        "88 teclas, La0–Do8."
    ),
    inst!(
        "keys.harpsichord",
        "Clavecín",
        Keyboards,
        GRAND,
        NONE,
        29,
        89,
        6,
        false,
        "Fa1–Fa6; sin dinámica por pulsación."
    ),
    inst!(
        "keys.organ",
        "Órgano",
        Keyboards,
        GRAND,
        NONE,
        36,
        96,
        19,
        false,
        "Manual Do2–Do7; el pedal se escribe aparte."
    ),
    // Cuerdas
    inst!(
        "strings.violin",
        "Violín",
        Strings,
        TREBLE,
        NONE,
        55,
        105,
        40,
        false,
        "Cuerdas Sol3 Re4 La4 Mi5."
    ),
    inst!(
        "strings.viola",
        "Viola",
        Strings,
        ALTO,
        NONE,
        48,
        88,
        41,
        false,
        "Cuerdas Do3 Sol3 Re4 La4; clave de do en 3.ª."
    ),
    inst!(
        "strings.cello",
        "Violonchelo",
        Strings,
        BASS,
        NONE,
        36,
        81,
        42,
        false,
        "Cuerdas Do2 Sol2 Re3 La3; registro agudo en clave de do en 4.ª o sol."
    ),
    inst!(
        "strings.contrabass",
        "Contrabajo",
        Strings,
        BASS,
        OCT_DOWN,
        28,
        67,
        43,
        false,
        "Suena una octava más grave de lo escrito."
    ),
    inst!(
        "strings.guitar",
        "Guitarra",
        Strings,
        TREBLE_8VB,
        OCT_DOWN,
        40,
        83,
        24,
        false,
        "Mi2 La2 Re3 Sol3 Si3 Mi4; se escribe una octava arriba."
    ),
    inst!(
        "strings.electric_bass",
        "Bajo eléctrico",
        Strings,
        BASS_8VB,
        OCT_DOWN,
        28,
        67,
        33,
        false,
        "Mi1 La1 Re2 Sol2; se escribe una octava arriba."
    ),
    inst!(
        "strings.harp",
        "Arpa",
        Strings,
        GRAND,
        NONE,
        24,
        103,
        46,
        false,
        "Afinación diatónica con pedales."
    ),
    // Vientos madera
    inst!(
        "woodwinds.flute",
        "Flauta",
        Woodwinds,
        TREBLE,
        NONE,
        60,
        96,
        73,
        false,
        "Do4–Do7."
    ),
    inst!(
        "woodwinds.piccolo",
        "Flautín",
        Woodwinds,
        TREBLE,
        OCT_UP,
        74,
        108,
        72,
        false,
        "Suena una octava más aguda de lo escrito."
    ),
    inst!(
        "woodwinds.oboe",
        "Oboe",
        Woodwinds,
        TREBLE,
        NONE,
        58,
        93,
        68,
        false,
        "Si♭3–La6."
    ),
    inst!(
        "woodwinds.clarinet_bb",
        "Clarinete en Si♭",
        Woodwinds,
        TREBLE,
        Interval::new(-1, -2),
        50,
        94,
        71,
        false,
        "Suena una segunda mayor más grave de lo escrito."
    ),
    inst!(
        "woodwinds.bassoon",
        "Fagot",
        Woodwinds,
        BASS,
        NONE,
        34,
        75,
        70,
        false,
        "Si♭1–Mi♭5."
    ),
    inst!(
        "woodwinds.alto_sax",
        "Saxofón alto en Mi♭",
        Woodwinds,
        TREBLE,
        Interval::new(-5, -9),
        49,
        80,
        65,
        false,
        "Suena una sexta mayor más grave de lo escrito."
    ),
    inst!(
        "woodwinds.tenor_sax",
        "Saxofón tenor en Si♭",
        Woodwinds,
        TREBLE,
        Interval::new(-8, -14),
        44,
        76,
        66,
        false,
        "Suena una novena mayor más grave de lo escrito."
    ),
    // Metales
    inst!(
        "brass.trumpet_bb",
        "Trompeta en Si♭",
        Brass,
        TREBLE,
        Interval::new(-1, -2),
        52,
        82,
        56,
        false,
        "Suena una segunda mayor más grave de lo escrito."
    ),
    inst!(
        "brass.horn_f",
        "Trompa en Fa",
        Brass,
        TREBLE,
        Interval::new(-4, -7),
        35,
        77,
        60,
        false,
        "Suena una quinta justa más grave de lo escrito."
    ),
    inst!(
        "brass.trombone",
        "Trombón",
        Brass,
        BASS,
        NONE,
        40,
        77,
        57,
        false,
        "Mi2–Fa5."
    ),
    inst!(
        "brass.tuba",
        "Tuba",
        Brass,
        BASS,
        NONE,
        26,
        65,
        58,
        false,
        "Re1–Fa4."
    ),
    // Voz
    inst!(
        "voice.soprano",
        "Soprano",
        Voice,
        TREBLE,
        NONE,
        60,
        84,
        52,
        false,
        "Tesitura orientativa Do4–Do6."
    ),
    inst!(
        "voice.alto",
        "Contralto",
        Voice,
        TREBLE,
        NONE,
        53,
        77,
        52,
        false,
        "Tesitura orientativa Fa3–Fa5."
    ),
    inst!(
        "voice.tenor",
        "Tenor",
        Voice,
        TREBLE_8VB,
        OCT_DOWN,
        48,
        72,
        52,
        false,
        "Se escribe en clave de sol octava baja."
    ),
    inst!(
        "voice.bass",
        "Bajo (voz)",
        Voice,
        BASS,
        NONE,
        40,
        64,
        52,
        false,
        "Tesitura orientativa Mi2–Mi4."
    ),
    // Percusión
    inst!(
        "percussion.drums",
        "Batería",
        Percussion,
        PERC,
        NONE,
        35,
        81,
        0,
        false,
        "Pentagrama de percusión; alturas = sonidos GM."
    ),
    inst!(
        "keys.accordion",
        "Acordeón",
        Keyboards,
        TREBLE,
        NONE,
        53,
        93,
        21,
        false,
        "Teclado de la mano derecha; los bajos de la izquierda no se escriben aparte."
    ),
    inst!(
        "keys.synth_lead",
        "Sintetizador (solista)",
        Keyboards,
        TREBLE,
        NONE,
        36,
        96,
        81,
        false,
        "Sonido General MIDI de diente de sierra; melodías y punteos."
    ),
    inst!(
        "keys.synth_pad",
        "Sintetizador (colchón)",
        Keyboards,
        GRAND,
        NONE,
        36,
        96,
        89,
        false,
        "Sonido General MIDI de colchón cálido; armonías sostenidas."
    ),
    inst!(
        "keys.synth_brass",
        "Metales sintéticos",
        Keyboards,
        TREBLE,
        NONE,
        48,
        84,
        62,
        false,
        "Sonido General MIDI de metales sintéticos (fusiones electrónicas, p. ej. tecnocumbia)."
    ),
    inst!(
        "strings.electric_guitar",
        "Guitarra eléctrica",
        Strings,
        TREBLE_8VB,
        OCT_DOWN,
        40,
        86,
        27,
        false,
        "Sonido limpio; se escribe una octava arriba."
    ),
    inst!(
        "percussion.drum_machine",
        "Batería electrónica",
        Percussion,
        PERC,
        NONE,
        35,
        81,
        25,
        false,
        "Kit electrónico (programa de batería 25 del banco); alturas = sonidos GM."
    ),
    // Andinos y tradicionales
    inst!(
        "andean.quena",
        "Quena",
        Andean,
        TREBLE,
        NONE,
        67,
        98,
        77,
        true,
        "Afinada en Sol; bisel en U. Registro de partida Sol4–Re7."
    ),
    inst!(
        "andean.quenacho",
        "Quenacho",
        Andean,
        TREBLE,
        NONE,
        62,
        93,
        77,
        true,
        "Quena grave en Re, una cuarta más grave que la quena."
    ),
    inst!(
        "andean.zampona_malta",
        "Zampoña malta",
        Andean,
        TREBLE,
        NONE,
        64,
        83,
        75,
        true,
        "Siku diatónico (ira + arca); hoquetus entre dos músicos."
    ),
    inst!(
        "andean.zampona_zanka",
        "Zampoña zanka",
        Andean,
        TREBLE,
        NONE,
        52,
        71,
        75,
        true,
        "Una octava más grave que la malta."
    ),
    inst!(
        "andean.zampona_chuli",
        "Zampoña chuli",
        Andean,
        TREBLE,
        NONE,
        76,
        95,
        75,
        true,
        "Una octava más aguda que la malta."
    ),
    inst!(
        "andean.toyo",
        "Toyo",
        Andean,
        BASS,
        NONE,
        40,
        59,
        75,
        true,
        "Siku de gran tamaño, el más grave de la familia."
    ),
    inst!(
        "andean.rondador",
        "Rondador",
        Andean,
        TREBLE,
        NONE,
        64,
        88,
        75,
        true,
        "Flauta de pan ecuatoriana de una hilera; tubos alternados que permiten intervalos dobles."
    ),
    inst!(
        "andean.charango",
        "Charango",
        Andean,
        TREBLE,
        NONE,
        64,
        93,
        24,
        true,
        "Cinco órdenes dobles: Sol4 Do5 Mi5/Mi4 La4 Mi5 (temple natural); afinación reentrante."
    ),
    inst!(
        "andean.requinto",
        "Requinto andino",
        Andean,
        TREBLE_8VB,
        OCT_DOWN,
        45,
        88,
        24,
        true,
        "Guitarra pequeña de afinación aguda; la afinación varía por región."
    ),
    inst!(
        "andean.bombo",
        "Bombo andino",
        Andean,
        PERC,
        NONE,
        35,
        81,
        116,
        true,
        "Membrana de cuero; golpes en parche y aro."
    ), // Tradicionales colombianos. Registros y afinaciones de referencia: deben
    // validarlos intérpretes. Sonido: programa General MIDI más cercano.
    inst!(
        "traditional.tiple",
        "Tiple colombiano",
        Andean,
        TREBLE_8VB,
        OCT_DOWN,
        50,
        81,
        25,
        true,
        "Cuatro órdenes triples afinados Re Sol Si Mi (como las cuatro cuerdas agudas de la guitarra), con cuerdas a la octava en los órdenes graves; se escribe una octava arriba."
    ),
    inst!(
        "traditional.bandola",
        "Bandola andina colombiana",
        Andean,
        TREBLE,
        NONE,
        54,
        88,
        25,
        true,
        "Seis órdenes (dobles y triples) afinados por cuartas; se toca con plectro y lleva la melodía en el trío andino."
    ),
    inst!(
        "traditional.cuatro",
        "Cuatro llanero",
        Andean,
        TREBLE_8VB,
        OCT_DOWN,
        57,
        79,
        24,
        true,
        "Cuatro cuerdas La Re Fa♯ Si con afinación reentrante; rasgueo rítmico del joropo; se escribe una octava arriba."
    ),
    inst!(
        "traditional.arpa_llanera",
        "Arpa llanera",
        Andean,
        GRAND,
        NONE,
        36,
        91,
        46,
        true,
        "Arpa diatónica de unas 32 cuerdas, sin pedales; bajos (bordones) y melodía en el joropo."
    ),
    inst!(
        "traditional.gaita_hembra",
        "Gaita hembra",
        Andean,
        TREBLE,
        NONE,
        67,
        86,
        74,
        true,
        "Flauta de cardón con cabeza de cera y pluma; cinco orificios; lleva la melodía."
    ),
    inst!(
        "traditional.gaita_macho",
        "Gaita macho",
        Andean,
        TREBLE,
        NONE,
        67,
        79,
        74,
        true,
        "Dos orificios; se toca con una mano mientras la otra agita la maraca; hace el acompañamiento."
    ),
    inst!(
        "traditional.flauta_millo",
        "Flauta de millo",
        Andean,
        TREBLE,
        NONE,
        72,
        96,
        72,
        true,
        "Caña de millo con lengüeta tallada en el mismo tubo (idioglota); cuatro orificios; sonido agudo y penetrante."
    ),
    inst!(
        "traditional.marimba_chonta",
        "Marimba de chonta",
        Andean,
        TREBLE,
        NONE,
        55,
        86,
        12,
        true,
        "Tablillas de palma de chonta sobre resonadores de guadua; afinación propia del Pacífico, no temperada."
    ),
    inst!(
        "traditional.tambora",
        "Tambora",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Parche y aro (golpe en la madera); alturas = sonidos GM de percusión."
    ),
    inst!(
        "traditional.alegre",
        "Tambor alegre",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Tambor de cumbia que improvisa; alturas = sonidos GM de percusión (congas)."
    ),
    inst!(
        "traditional.guacharaca",
        "Guacharaca",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Raspador de caña con trinche; alturas = sonidos GM de percusión (güiro corto y largo, Do♯5 y Re5)."
    ),
    inst!(
        "traditional.bandolin",
        "Bandolín",
        Andean,
        TREBLE,
        NONE,
        55,
        88,
        25,
        true,
        "Cuerdas dobles con plectro; punteos y trémolos en la música andina tradicional."
    ),
    inst!(
        "traditional.bombo_golpeador",
        "Bombo golpeador",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Bombo de doble parche del Pacífico que lleva el bajo; alturas = sonidos GM de percusión (bombo y aro)."
    ),
    inst!(
        "traditional.bombo_arrullador",
        "Bombo arrullador",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Bombo del Pacífico que dialoga con el golpeador; alturas = sonidos GM de percusión."
    ),
    inst!(
        "traditional.cununo",
        "Cununos (hembra y macho)",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Tambores cónicos de un parche tocados con las manos; alturas = sonidos GM de percusión (congas)."
    ),
    inst!(
        "traditional.guasa",
        "Guasá",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Sonajero tubular de guadua con semillas; alturas = sonidos GM de percusión (cabasa y maracas)."
    ),
    inst!(
        "traditional.llamador",
        "Llamador",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Tambor que marca el contratiempo en la cumbia; alturas = sonidos GM de percusión (conga)."
    ),
    inst!(
        "traditional.guira",
        "Güira",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Raspador metálico del merengue y la cumbia; alturas = sonidos GM de percusión (cabasa y güiro)."
    ),
    inst!(
        "traditional.tambora_dominicana",
        "Tambora dominicana",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Tocada con mano y baqueta en el merengue; alturas = sonidos GM de percusión (tom y aro)."
    ),
    inst!(
        "traditional.bombardino",
        "Bombardino",
        Andean,
        BASS,
        NONE,
        40,
        70,
        58,
        true,
        "Metal grave de la banda de pueblo; sonido General MIDI de tuba."
    ),
    inst!(
        "traditional.maracas",
        "Maracas",
        Andean,
        PERC,
        NONE,
        35,
        81,
        0,
        true,
        "Alturas = sonidos GM de percusión (maracas, La♯4)."
    ),
];

/// Busca un instrumento por identificador.
pub fn instrument(id: &str) -> Option<&'static InstrumentDef> {
    CATALOG.iter().find(|i| i.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::{SpelledPitch, Step};
    use std::collections::HashSet;

    #[test]
    fn catalog_is_consistent() {
        let mut ids = HashSet::new();
        for i in CATALOG {
            assert!(ids.insert(i.id), "id duplicado {}", i.id);
            assert!(i.low < i.high, "{}", i.id);
            assert!(!i.staves.is_empty(), "{}", i.id);
            assert!(i.gm_program < 128);
        }
        let andean = CATALOG
            .iter()
            .filter(|i| i.family == Family::Andean)
            .count();
        assert!(
            andean >= 10,
            "al menos 10 instrumentos andinos, hay {andean}"
        );
    }

    #[test]
    fn transposing_instruments_write_correctly() {
        let concert_c5 = SpelledPitch::new(Step::C, 0, 5).unwrap();
        let written = |id: &str| {
            instrument(id)
                .unwrap()
                .new_part()
                .written_pitch(concert_c5)
                .unwrap()
        };
        assert_eq!(written("woodwinds.clarinet_bb").to_string(), "D5");
        assert_eq!(written("brass.horn_f").to_string(), "G5");
        assert_eq!(written("woodwinds.alto_sax").to_string(), "A5");
        assert_eq!(written("woodwinds.tenor_sax").to_string(), "D6");
        assert_eq!(written("strings.guitar").to_string(), "C6");
        assert_eq!(written("andean.quena").to_string(), "C5");
    }

    #[test]
    fn colombian_traditional_instruments() {
        for id in [
            "traditional.tiple",
            "traditional.bandola",
            "traditional.cuatro",
            "traditional.arpa_llanera",
            "traditional.gaita_hembra",
            "traditional.gaita_macho",
            "traditional.flauta_millo",
            "traditional.marimba_chonta",
            "traditional.tambora",
            "traditional.alegre",
            "traditional.guacharaca",
            "traditional.maracas",
        ] {
            let i = instrument(id).unwrap_or_else(|| panic!("{id}"));
            assert!(i.needs_validation, "{id}");
            assert_eq!(i.family, Family::Andean);
        }
        // El tiple se escribe una octava arriba, como la guitarra.
        let tiple = instrument("traditional.tiple").unwrap();
        assert_eq!(tiple.transposition, OCT_DOWN);
        assert_eq!(
            instrument("traditional.arpa_llanera")
                .unwrap()
                .new_part()
                .staves
                .len(),
            2
        );
        assert_eq!(CATALOG.len(), 63);
    }

    #[test]
    fn ranges_and_parts() {
        let quena = instrument("andean.quena").unwrap();
        assert!(quena.in_range(67) && !quena.in_range(60));
        let piano = instrument("keys.piano").unwrap().new_part();
        assert_eq!(piano.staves.len(), 2);
        assert_eq!(
            instrument("andean.bombo").unwrap().new_part().staves[0].lines,
            1
        );
        assert!(instrument("no.existe").is_none());
    }
}
