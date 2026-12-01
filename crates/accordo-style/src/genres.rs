//! Catálogo de ritmos tal como los describió la persona usuaria (30/11/2026).
//!
//! Son fichas informativas: compás, tempo e instrumentos típicos, y la
//! descripción con sus palabras. No contienen patrones: los patrones de cada
//! ritmo se aprenden de grabaciones de referencia y los revisa un músico.
//! Cuando la descripción no indicaba un dato, queda vacío en lugar de
//! suponerlo; lo inferido se señala con su motivo.
//!
//! Cambios del 01/12/2026, pedidos por la persona usuaria: se quitaron el
//! bambuco viejo, el pasillo y el tecnomerengue, y la «chicha tonada» se
//! separó en dos ritmos distintos, chicha y tonada.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GenreFamily {
    /// Andinos y mestizos de Nariño y la sierra de Ecuador.
    AndeanMestizo,
    /// Afrodescendientes del Pacífico sur.
    Pacific,
    /// Tropicales clásicos.
    Tropical,
    /// Fusiones modernas y electrónicas.
    Fusion,
}

/// Rasgo melódico que la descripción de la persona usuaria atribuye a un
/// ritmo (se comprueba en la melodía transcrita al identificar).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MelodicTrait {
    /// «escala pentatónica».
    Pentatonic,
    /// «escala diatónica (mayor o menor)».
    Diatonic,
    /// «ámbito acotado de una octava».
    NarrowRange,
    /// «intervalo predominante de unísono y segunda mayor».
    StepsAndUnisons,
    /// «contorno ondulado».
    Undulating,
    /// «línea melódica … descendente».
    Descending,
    /// «terceras paralelas».
    ParallelThirds,
    /// «ostinatos de guitarra».
    Ostinato,
    /// «tonalidad menor».
    MinorKey,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    pub id: &'static str,
    pub name: &'static str,
    pub family: GenreFamily,
    /// Compases indicados en la descripción ((numerador, denominador)).
    pub meters: &'static [(u8, u8)],
    /// Tempo indicado (negras por minuto), si la descripción lo da.
    pub tempo: Option<(u16, u16)>,
    /// Instrumentos líderes o melódicos (ids del catálogo).
    pub lead: &'static [&'static str],
    /// Base rítmica y armónica (ids del catálogo).
    pub base: &'static [&'static str],
    /// Descripción con las palabras de la persona usuaria.
    pub description: &'static str,
    /// Datos inferidos (no dichos literalmente) y por qué.
    pub inferred: Option<&'static str>,
    /// Rasgos melódicos que menciona la descripción.
    pub melodic: &'static [MelodicTrait],
}

/// Instrumentos líder y base de cada familia, según la tabla de la persona usuaria.
pub fn family_instruments(f: GenreFamily) -> (&'static [&'static str], &'static [&'static str]) {
    match f {
        GenreFamily::AndeanMestizo => (
            &[
                "andean.requinto",
                "andean.quena",
                "andean.zampona_malta",
                "brass.trumpet_bb",
            ],
            &["strings.guitar", "andean.bombo", "percussion.drums"],
        ),
        GenreFamily::Pacific => (
            &["traditional.marimba_chonta"],
            &[
                "traditional.bombo_golpeador",
                "traditional.cununo",
                "traditional.guasa",
            ],
        ),
        GenreFamily::Tropical => (
            &[
                "keys.accordion",
                "traditional.gaita_hembra",
                "brass.trumpet_bb",
                "woodwinds.alto_sax",
            ],
            &[
                "traditional.tambora",
                "traditional.alegre",
                "traditional.llamador",
                "traditional.guira",
            ],
        ),
        GenreFamily::Fusion => (
            &["keys.synth_lead", "strings.electric_guitar"],
            &[
                "percussion.drum_machine",
                "strings.electric_bass",
                "keys.synth_pad",
            ],
        ),
    }
}

pub const GENRES: &[Genre] = &[
    Genre {
        id: "bambuco_sureno",
        name: "Bambuco sureño (son sureño)",
        family: GenreFamily::AndeanMestizo,
        meters: &[(6, 8)],
        tempo: None,
        lead: &[
            "andean.requinto",
            "andean.charango",
            "andean.quena",
            "andean.zampona_malta",
        ],
        base: &["strings.guitar", "traditional.tiple", "andean.bombo"],
        description: "Combina un compás de 6/8 con una base rítmica sincopada que fusiona el bambuco andino con influencias del albazo ecuatoriano y el currulao; destaca por el uso de cuerdas (guitarras, requintos, charangos), vientos andinos y una cadencia alegre muy bailable. El tiple está muy presente en el bambuco sureño nariñense.",
        inferred: None,
        melodic: &[],
    },
    Genre {
        id: "sanjuanito",
        name: "San Juan (sanjuanito)",
        family: GenreFamily::AndeanMestizo,
        meters: &[(2, 4)],
        tempo: None,
        lead: &["andean.quena", "andean.zampona_malta", "andean.rondador"],
        base: &["strings.guitar", "andean.bombo"],
        description: "Tiene un compás binario (2/4) ágil y festivo, melodías construidas sobre escalas pentatónicas andinas y un acento marcado que invita al zapateo continuo en grupo o pareja. Vientos andinos fundamentales; el bombo da el golpe profundo.",
        inferred: None,
        melodic: &[MelodicTrait::Pentatonic],
    },
    Genre {
        id: "pasacalle",
        name: "Pasacalle",
        family: GenreFamily::AndeanMestizo,
        meters: &[(2, 4)],
        tempo: None,
        lead: &["brass.trumpet_bb", "andean.requinto"],
        base: &[
            "strings.guitar",
            "andean.bombo",
            "percussion.drums",
            "brass.tuba",
        ],
        description: "Posee un compás binario (2/4) de marcha viva y paso firme (heredado del pasodoble español), acompañado de bandas de pueblo, guitarras o requintos, con letras que suelen exaltar el orgullo regional. Bombo, redoblante y platillos marcan el paso de marcha.",
        inferred: None,
        melodic: &[],
    },
    Genre {
        id: "albazo",
        name: "Albazo",
        family: GenreFamily::AndeanMestizo,
        meters: &[(6, 8)],
        tempo: None,
        lead: &["andean.requinto"],
        base: &["strings.guitar"],
        description: "Presenta un compás compuesto de 6/8 con acentos vivos y alegres, protagonismo del requinto y la guitarra, y una estructura pensada originalmente para animar las fiestas al amanecer (alboradas).",
        inferred: Some(
            "La tonalidad menor sale de tu descripción del capishca («comparte el compás de 6/8 y la tonalidad menor con el albazo»).",
        ),
        melodic: &[MelodicTrait::MinorKey],
    },
    Genre {
        id: "capishca",
        name: "Capishca",
        family: GenreFamily::AndeanMestizo,
        meters: &[(6, 8)],
        tempo: None,
        lead: &["andean.requinto"],
        base: &["strings.guitar"],
        description: "Comparte el compás de 6/8 y la tonalidad menor con el albazo, pero se distingue por un ritmo más picado y saltado que exige pasos rápidos, giros y zapateo picaresco en pareja suelta.",
        inferred: None,
        melodic: &[MelodicTrait::MinorKey],
    },
    Genre {
        id: "currulao",
        name: "Currulao",
        family: GenreFamily::Pacific,
        meters: &[(6, 8)],
        tempo: None,
        lead: &["traditional.marimba_chonta"],
        base: &[
            "traditional.bombo_golpeador",
            "traditional.bombo_arrullador",
            "traditional.cununo",
            "traditional.guasa",
        ],
        description: "Mantiene un compás binario compuesto (6/8) intenso e hipnótico donde dialogan la marimba de chonta y los tambores con voces solistas y coros, traduciéndose en una danza de cortejo con pañuelos y zapateo.",
        inferred: None,
        melodic: &[],
    },
    Genre {
        id: "cumbia_caucana",
        name: "Cumbia caucana",
        family: GenreFamily::Tropical,
        meters: &[(2, 4), (4, 4)],
        tempo: None,
        lead: &["keys.synth_lead", "strings.electric_guitar"],
        base: &[
            "strings.electric_bass",
            "percussion.drums",
            "traditional.guira",
        ],
        description: "Mantiene el pulso binario bailable de la cumbia (2/4 o 4/4) con un tempo ágil, pero suaviza la percusión folclórica del Caribe para darle protagonismo a las melodías sentimentales de la región andina del sur. Teclados y sintetizadores (punteos y vientos), guitarra eléctrica limpia o con delay, bajo eléctrico con golpe grave continuo; batería con el plato abierto en el contratiempo, güira, congas y timbales.",
        inferred: None,
        melodic: &[],
    },
    Genre {
        id: "merengue",
        name: "Merengue",
        family: GenreFamily::Tropical,
        meters: &[(2, 4)],
        tempo: None,
        lead: &[
            "keys.accordion",
            "brass.trumpet_bb",
            "woodwinds.alto_sax",
            "keys.piano",
        ],
        base: &[
            "traditional.tambora_dominicana",
            "traditional.guira",
            "strings.electric_bass",
        ],
        description: "Destaca por su compás rápido de 2/4 marcado por el golpe constante de la tambora y el raspado de la güira, acompañado de secciones de metales (trompetas y saxofones) y un paso básico lateral de gran energía. Acordeón en el merengue típico; metales, piano y bajo en el de orquesta.",
        inferred: None,
        melodic: &[],
    },
    Genre {
        id: "chicha",
        name: "Chicha",
        family: GenreFamily::Fusion,
        meters: &[],
        tempo: None,
        lead: &["strings.electric_guitar", "keys.synth_lead"],
        base: &["strings.electric_bass", "percussion.drum_machine"],
        description: "Se construye sobre escala pentatónica (mayor o menor), heredada del huayno andino. Su línea melódica es más «quejumbrosa» y descendente, y se apoya en terceras paralelas y ostinatos de guitarra que imitan el diálogo arpa-guitarra del huayno. Guitarra eléctrica con efectos (delay, reverb o wah-wah) que imita los fraseos andinos; sintetizadores y teclados muy marcados.",
        inferred: Some(
            "Sin compás en la descripción. En tu grabación «chicha.m4a» se midió 6/8 con claridad (pulso ≈98 negras con puntillo por minuto); está en su plantilla de referencia.",
        ),
        melodic: &[
            MelodicTrait::Pentatonic,
            MelodicTrait::Descending,
            MelodicTrait::ParallelThirds,
            MelodicTrait::Ostinato,
        ],
    },
    Genre {
        id: "tonada",
        name: "Tonada",
        family: GenreFamily::AndeanMestizo,
        meters: &[],
        tempo: None,
        lead: &[],
        base: &[],
        description: "Se mueve en escala diatónica (mayor o menor), con un ámbito acotado de una octava y un intervalo predominante de unísono y segunda mayor. Su contorno es ondulado, pausado y casi monótono.",
        inferred: Some(
            "La familia andina y mestiza es inferida: la descripción habla solo de la melodía. Sin compás ni instrumentos indicados; en tu grabación «tonada.m4a» el compás más claro fue 3/4, pero por poco frente a 4/4 (dudoso).",
        ),
        melodic: &[
            MelodicTrait::Diatonic,
            MelodicTrait::NarrowRange,
            MelodicTrait::StepsAndUnisons,
            MelodicTrait::Undulating,
        ],
    },
    Genre {
        id: "ritmo_guaraca",
        name: "Ritmo guaraca",
        family: GenreFamily::Fusion,
        meters: &[],
        tempo: None,
        lead: &["strings.electric_guitar", "keys.synth_lead"],
        base: &["percussion.drum_machine", "strings.electric_bass"],
        description: "Estilo creado por Ángel Guaraca que mezcla el canto tradicional kichwa y mestizo de la sierra con bases aceleradas de percusión electrónica, sanjuanito y cumbia chicha para baile continuo.",
        inferred: Some(
            "Sin compás en la descripción. En tu grabación «ritmo_guaraca.m4a» 6/8 y 4/4 quedaron empatados (dudoso); su plantilla de referencia usa 6/8.",
        ),
        melodic: &[],
    },
    Genre {
        id: "tribal",
        name: "Tribal (tribal guarachero / andino)",
        family: GenreFamily::Fusion,
        meters: &[(4, 4)],
        tempo: Some((126, 130)),
        lead: &["keys.synth_lead"],
        base: &["percussion.drum_machine", "keys.synth_pad"],
        description: "Se caracteriza por un pulso electrónico de house (alrededor de 128 BPM) superpuesto con patrones de percusión en tresillos y muestras de melodías andinas o guarachas para baile en discoteca. Sin instrumentos acústicos en vivo: bombos electrónicos de house (four-on-the-floor), percusiones sintéticas en tresillos y samples de vientos o voces andinas.",
        inferred: Some(
            "Compás 4/4 inferido de «four-on-the-floor» (bombo en cada negra); el rango 126–130 rodea los ~128 BPM indicados.",
        ),
        melodic: &[],
    },
];

pub fn genre(id: &str) -> Option<&'static Genre> {
    GENRES.iter().find(|g| g.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_consistent() {
        let mut ids = std::collections::HashSet::new();
        for g in GENRES {
            assert!(ids.insert(g.id), "{}", g.id);
            for m in g.meters {
                assert!(
                    accordo_domain::TimeSignature::new(m.0, m.1).is_ok(),
                    "{}",
                    g.id
                );
            }
            let (lead, base) = family_instruments(g.family);
            for id in g.lead.iter().chain(g.base).chain(lead).chain(base) {
                assert!(
                    accordo_domain::instruments::instrument(id).is_some(),
                    "{} usa un instrumento que no existe: {id}",
                    g.id
                );
            }
        }
        assert_eq!(GENRES.len(), 12);
        for gone in ["pasillo", "bambuco_viejo", "tecnomerengue", "chicha_tonada"] {
            assert!(genre(gone).is_none(), "{gone}");
        }
        assert_eq!(genre("albazo").unwrap().meters, &[(6, 8)]);
        // Chicha y tonada son ritmos distintos; sin compás indicado.
        assert!(genre("chicha").unwrap().meters.is_empty());
        assert!(genre("tonada").unwrap().meters.is_empty());
    }
}
