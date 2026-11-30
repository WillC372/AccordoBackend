//! Plantillas de borrador para los ritmos del catálogo.
//!
//! Son un punto de partida pedido por la persona usuaria mientras no haya
//! grabaciones de referencia: **no están validadas** y nunca se presentan
//! como el ritmo verdadero. Cada una explica en sus notas qué sale de la
//! descripción de la persona usuaria y qué es un supuesto de ACCORDO
//! (conocimiento musical general, no aprendido de una grabación).
//!
//! Si la descripción no da el compás y la mezcla es ambigua, no se inventa:
//! el ritmo queda sin borrador y se dice por qué.

use accordo_domain::TimeSignature;
use uuid::Uuid;

use crate::{BassDegree, BassHit, ChordHit, DrumHit, RhythmPattern};

/// Ritmos del catálogo sin borrador y el motivo.
pub const WITHOUT_DRAFT: &[(&str, &str)] = &[(
    "chicha_tonada",
    "Tu descripción no indica el compás y la mezcla es ambigua (la tonada suele ir en 6/8 y la chicha en 2/4): dime cuál usar o apréndelo de una grabación.",
)];

// Sonidos General MIDI usados.
const KICK: u8 = 36;
const SIDE_STICK: u8 = 37;
const SNARE: u8 = 38;
const CLAP: u8 = 39;
const LOW_TOM: u8 = 41;
const CLOSED_HAT: u8 = 42;
const OPEN_HAT: u8 = 46;
const CRASH: u8 = 49;
const HIGH_CONGA: u8 = 63;
const LOW_CONGA: u8 = 64;
const LONG_GUIRO: u8 = 74;
const SHAKER: u8 = 82;

struct Draft {
    /// Sufijo estable del identificador (no cambia entre versiones).
    n: u128,
    genre_id: &'static str,
    meter: (u8, u8),
    bass: &'static [(u32, BassDegree)],
    /// (inicio, fuerza).
    harmony: &'static [(u32, u8)],
    /// (inicio, sonido GM, fuerza).
    drums: &'static [(u32, u8, u8)],
    from_description: &'static str,
    assumptions: &'static str,
}

use BassDegree::{Fifth, LowFifth, Octave, Root};

const DRAFTS: &[Draft] = &[
    Draft {
        n: 1,
        genre_id: "bambuco_sureno",
        meter: (6, 8),
        bass: &[(0, Root), (1440, Fifth)],
        harmony: &[(480, 80), (960, 95), (1920, 80), (2400, 95)],
        drums: &[(0, KICK, 110), (960, LOW_TOM, 80), (1440, KICK, 95)],
        from_description: "compás de 6/8, base sincopada, guitarra y tiple en la base, bombo.",
        assumptions: "bordones en el 1.º y 4.º octavo; rasgueo del tiple que evita los pulsos (2.º, 3.º, 5.º y 6.º octavo) para la síncopa; bombo en los pulsos con un golpe en el 3.º octavo. No refleja todavía la mezcla con albazo y currulao que describes.",
    },
    Draft {
        n: 2,
        genre_id: "sanjuanito",
        meter: (2, 4),
        bass: &[(0, Root), (960, Fifth)],
        harmony: &[
            (0, 95),
            (480, 75),
            (720, 75),
            (960, 90),
            (1440, 75),
            (1680, 75),
        ],
        drums: &[(0, KICK, 115), (960, KICK, 95), (1440, KICK, 70)],
        from_description: "compás binario 2/4 ágil, acento marcado para el zapateo, guitarra y bombo con golpe profundo.",
        assumptions: "figura de corchea y dos semicorcheas en cada pulso para el rasgueo; bombo fuerte en el 1, más suave en el 2 y un golpe en el contratiempo del 2.",
    },
    Draft {
        n: 3,
        genre_id: "pasillo",
        meter: (3, 4),
        bass: &[(0, Root), (1920, Fifth)],
        harmony: &[(960, 85), (1440, 70), (1920, 80)],
        drums: &[],
        from_description: "compás ternario 3/4 derivado del vals, guitarras y requintos (sin percusión).",
        assumptions: "acompañamiento de guitarra tipo vals con bajo en el 1 y en el 3, y acordes en el 2, su contratiempo y el 3. El pasillo suele desplazar acentos respecto al vals y varía mucho entre el lento y el fiestero: es el borrador más incierto.",
    },
    Draft {
        n: 4,
        genre_id: "pasacalle",
        meter: (2, 4),
        bass: &[(0, Root), (960, Fifth)],
        harmony: &[(480, 85), (1440, 85)],
        drums: &[
            (0, KICK, 115),
            (960, KICK, 105),
            (480, SNARE, 90),
            (1440, SNARE, 90),
            (1680, SNARE, 70),
            (480, CRASH, 70),
            (1440, CRASH, 70),
        ],
        from_description: "compás 2/4 de marcha viva y paso firme (del pasodoble); bombo, redoblante y platillos marcan el paso; guitarras, requintos o banda de pueblo.",
        assumptions: "bombo en cada pulso y redoblante y platillos en los contratiempos (el «um-pa» de marcha), con un golpe extra del redoblante antes del 1.",
    },
    Draft {
        n: 5,
        genre_id: "albazo",
        meter: (6, 8),
        bass: &[(0, Root), (1440, Fifth)],
        harmony: &[(0, 95), (960, 80), (1440, 90), (2400, 80)],
        drums: &[],
        from_description: "compás compuesto 6/8 con acentos vivos y alegres, requinto y guitarra (sin percusión).",
        assumptions: "rasgueo de negra y corchea en cada pulso (1.º, 3.º, 4.º y 6.º octavo) con bordones en los pulsos.",
    },
    Draft {
        n: 6,
        genre_id: "capishca",
        meter: (6, 8),
        bass: &[(0, Root), (1440, Fifth)],
        harmony: &[
            (0, 95),
            (720, 75),
            (960, 85),
            (1440, 95),
            (2160, 75),
            (2400, 85),
        ],
        drums: &[],
        from_description: "6/8 y tonalidad menor como el albazo, pero más picado y saltado; requinto y guitarra.",
        assumptions: "lo «picado y saltado» como corchea con puntillo, semicorchea y corchea en cada pulso, para distinguirlo del albazo.",
    },
    Draft {
        n: 7,
        genre_id: "bambuco_viejo",
        meter: (6, 8),
        bass: &[],
        harmony: &[],
        drums: &[
            (0, KICK, 110),
            (960, KICK, 90),
            (1920, KICK, 90),
            (0, LOW_CONGA, 90),
            (1440, LOW_CONGA, 100),
            (480, HIGH_CONGA, 70),
            (1920, HIGH_CONGA, 70),
            (0, SHAKER, 90),
            (480, SHAKER, 60),
            (960, SHAKER, 60),
            (1440, SHAKER, 90),
            (1920, SHAKER, 60),
            (2400, SHAKER, 60),
        ],
        from_description: "estructura polirrítmica en 6/8 con marimba de chonta, bombo golpeador, cununos y guasás.",
        assumptions: "la polirritmia como tres contra dos: el bombo golpeador en negras (sensación de 3/4) y los cununos en negras con puntillo (6/8); guasá en corcheas con acento en los pulsos. La marimba es la voz líder: no hay capa de acorde ni de bajo. Sonidos: bombo → bombo GM, cununos → congas, guasá → shaker.",
    },
    Draft {
        n: 8,
        genre_id: "currulao",
        meter: (6, 8),
        bass: &[],
        harmony: &[],
        drums: &[
            (0, KICK, 115),
            (1440, KICK, 100),
            (2400, KICK, 80),
            (960, LOW_TOM, 85),
            (480, HIGH_CONGA, 80),
            (960, HIGH_CONGA, 80),
            (1920, HIGH_CONGA, 80),
            (2400, HIGH_CONGA, 80),
            (0, LOW_CONGA, 95),
            (1440, LOW_CONGA, 95),
            (0, SHAKER, 90),
            (240, SHAKER, 50),
            (480, SHAKER, 70),
            (720, SHAKER, 50),
            (960, SHAKER, 70),
            (1200, SHAKER, 50),
            (1440, SHAKER, 90),
            (1680, SHAKER, 50),
            (1920, SHAKER, 70),
            (2160, SHAKER, 50),
            (2400, SHAKER, 70),
            (2640, SHAKER, 50),
        ],
        from_description: "6/8 intenso e hipnótico, diálogo de marimba y tambores (bombo golpeador y arrullador, cununos, guasá).",
        assumptions: "más densidad que el bambuco viejo: bombo golpeador en los pulsos con una anticipación al final, bombo arrullador (tom grave) en el 3.º octavo, cununos alternando y guasá en semicorcheas. Sonidos aproximados con General MIDI (tom grave, congas, shaker).",
    },
    Draft {
        n: 9,
        genre_id: "cumbia_caucana",
        meter: (2, 4),
        bass: &[(0, Root), (960, Fifth), (1440, Octave)],
        harmony: &[(480, 80), (1440, 80)],
        drums: &[
            (0, KICK, 110),
            (960, KICK, 100),
            (480, OPEN_HAT, 85),
            (1440, OPEN_HAT, 85),
            (0, LONG_GUIRO, 80),
            (480, LONG_GUIRO, 70),
            (720, LONG_GUIRO, 60),
            (960, LONG_GUIRO, 80),
            (1440, LONG_GUIRO, 70),
            (1680, LONG_GUIRO, 60),
            (1440, HIGH_CONGA, 75),
            (1680, LOW_CONGA, 75),
        ],
        from_description: "pulso binario de cumbia (2/4), bajo eléctrico con golpe grave continuo, batería con el plato abierto en el contratiempo, güira y congas, percusión suavizada.",
        assumptions: "bombo en cada pulso, güira con corchea y dos semicorcheas, congas al final del compás y teclado en los contratiempos. Se eligió 2/4 de las dos opciones que das (2/4 o 4/4).",
    },
    Draft {
        n: 10,
        genre_id: "merengue",
        meter: (2, 4),
        bass: &[(0, Root), (720, LowFifth), (960, Root), (1680, LowFifth)],
        harmony: &[(480, 80), (1440, 80)],
        drums: &[
            (0, SIDE_STICK, 85),
            (480, SIDE_STICK, 70),
            (960, LOW_CONGA, 110),
            (1440, SIDE_STICK, 70),
            (1680, LOW_CONGA, 90),
            (1800, LOW_CONGA, 80),
            (0, LONG_GUIRO, 90),
            (480, LONG_GUIRO, 70),
            (720, LONG_GUIRO, 60),
            (960, LONG_GUIRO, 90),
            (1440, LONG_GUIRO, 70),
            (1680, LONG_GUIRO, 60),
        ],
        from_description: "2/4 rápido con el golpe constante de la tambora y el raspado de la güira; metales, piano y bajo.",
        assumptions: "tambora con golpes en el aro (side stick) y en el parche (conga grave) acentuando el 2 y cerrando el compás; güira raspando en corchea y dos semicorcheas; bajo con anticipaciones antes de cada pulso.",
    },
    Draft {
        n: 11,
        genre_id: "tecnomerengue",
        meter: (2, 4),
        bass: &[(0, Root), (720, LowFifth), (960, Root), (1680, LowFifth)],
        harmony: &[(0, 70)],
        drums: &[
            (0, KICK, 115),
            (960, KICK, 115),
            (480, CLAP, 85),
            (1440, CLAP, 85),
            (0, SIDE_STICK, 80),
            (960, LOW_CONGA, 105),
            (1680, LOW_CONGA, 90),
            (1800, LOW_CONGA, 80),
            (0, CLOSED_HAT, 70),
            (240, CLOSED_HAT, 50),
            (480, CLOSED_HAT, 70),
            (720, CLOSED_HAT, 50),
            (960, CLOSED_HAT, 70),
            (1200, CLOSED_HAT, 50),
            (1440, CLOSED_HAT, 70),
            (1680, CLOSED_HAT, 50),
        ],
        from_description: "la velocidad y el patrón de tambora del merengue con sintetizadores y secuencias electrónicas.",
        assumptions: "la tambora del borrador de merengue más una caja de ritmos (bombo en cada pulso, palmas en los contratiempos, charles en semicorcheas) y un colchón de sintetizador sostenido.",
    },
    Draft {
        n: 12,
        genre_id: "ritmo_guaraca",
        meter: (2, 4),
        bass: &[(0, Root), (960, Fifth)],
        harmony: &[(480, 80), (1440, 80)],
        drums: &[
            (0, KICK, 115),
            (960, KICK, 105),
            (480, SNARE, 85),
            (1440, SNARE, 85),
            (0, CLOSED_HAT, 70),
            (480, CLOSED_HAT, 70),
            (720, CLOSED_HAT, 55),
            (960, CLOSED_HAT, 70),
            (1440, CLOSED_HAT, 70),
            (1680, CLOSED_HAT, 55),
        ],
        from_description: "bases aceleradas de percusión electrónica con sanjuanito y cumbia chicha, para baile continuo.",
        assumptions: "compás 2/4 inferido porque sanjuanito y cumbia son binarios (no lo indicas); caja de ritmos con bombo en cada pulso, caja en los contratiempos y charles con la figura de corchea y dos semicorcheas del sanjuanito.",
    },
    Draft {
        n: 13,
        genre_id: "tribal",
        meter: (4, 4),
        bass: &[(480, Root), (1440, Root), (2400, Root), (3360, Fifth)],
        harmony: &[(0, 70)],
        drums: &[
            (0, KICK, 120),
            (960, KICK, 120),
            (1920, KICK, 120),
            (2880, KICK, 120),
            (480, OPEN_HAT, 80),
            (1440, OPEN_HAT, 80),
            (2400, OPEN_HAT, 80),
            (3360, OPEN_HAT, 80),
            (960, CLAP, 90),
            (2880, CLAP, 90),
            (320, HIGH_CONGA, 80),
            (640, HIGH_CONGA, 70),
            (1280, LOW_CONGA, 80),
            (1600, LOW_CONGA, 70),
            (2240, HIGH_CONGA, 80),
            (2560, HIGH_CONGA, 70),
            (3200, LOW_CONGA, 80),
            (3520, LOW_CONGA, 70),
        ],
        from_description: "pulso electrónico de house (~128 BPM) con bombo en cada negra (four-on-the-floor), percusiones sintéticas en tresillos.",
        assumptions: "4/4 inferido de «four-on-the-floor»; charles abierto en los contratiempos y palmas en 2 y 4 (lo habitual en house); congas en tresillos de corchea entre los bombos; bajo en contratiempo y colchón sostenido. Los tresillos quedan fuera de la cuadrícula de semicorcheas del editor.",
    },
];

fn build(d: &Draft) -> RhythmPattern {
    let g = crate::genres::genre(d.genre_id).expect("draft of a catalog rhythm");
    let meter = TimeSignature::new(d.meter.0, d.meter.1).expect("valid meter");
    let mut p = RhythmPattern::new("Borrador ACCORDO", g.name, meter, 1);
    p.id = Uuid::from_u128(0x0acc_0d0a_0000_4000_8000_0000_0000_0000 | d.n);
    p.genre_id = Some(d.genre_id.to_owned());
    let len = p.len_ticks() as u32;
    let until = |starts: &[u32], i: usize| starts.get(i + 1).copied().unwrap_or(len);
    let bass_at: Vec<u32> = d.bass.iter().map(|b| b.0).collect();
    p.bass = d
        .bass
        .iter()
        .enumerate()
        .map(|(i, &(at, degree))| BassHit {
            at,
            dur: until(&bass_at, i) - at,
            degree,
            velocity: 90,
        })
        .collect();
    let harm_at: Vec<u32> = d.harmony.iter().map(|h| h.0).collect();
    p.harmony = d
        .harmony
        .iter()
        .enumerate()
        .map(|(i, &(at, velocity))| ChordHit {
            at,
            dur: until(&harm_at, i) - at,
            velocity,
        })
        .collect();
    p.percussion = d
        .drums
        .iter()
        .map(|&(at, key, velocity)| DrumHit {
            at,
            dur: 120,
            key,
            velocity,
        })
        .collect();
    p.notes = format!(
        "Borrador de ACCORDO, sin validar (no se aprendió de una grabación). De tu descripción: {} Supuestos de ACCORDO (conocimiento musical general, a verificar): {} Corrígelo en la cuadrícula o reemplázalo por uno aprendido de una grabación, y márcalo como validado cuando un músico lo revise.",
        d.from_description, d.assumptions
    );
    p
}

/// Borradores de todos los ritmos del catálogo que tienen uno.
pub fn drafts() -> Vec<RhythmPattern> {
    DRAFTS.iter().map(build).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genres::GENRES;
    use crate::identify::{AudioLayers, drum_band, identify};
    use crate::learn::Onset;

    #[test]
    fn drafts_are_valid_unvalidated_and_explained() {
        let all = drafts();
        let mut ids = std::collections::HashSet::new();
        for p in &all {
            p.validate().unwrap();
            assert!(!p.validated);
            assert!(ids.insert(p.id));
            assert!(p.notes.contains("sin validar") && p.notes.contains("Supuestos"));
            let g = crate::genres::genre(p.genre_id.as_deref().unwrap()).unwrap();
            if !g.meters.is_empty() {
                assert!(
                    g.meters.contains(&(p.meter.numerator, p.meter.denominator)),
                    "{}",
                    g.id
                );
            }
            assert!(!p.bass.is_empty() || !p.harmony.is_empty() || !p.percussion.is_empty());
        }
        // Cada ritmo del catálogo tiene borrador o un motivo para no tenerlo.
        for g in GENRES {
            let has = all.iter().any(|p| p.genre_id.as_deref() == Some(g.id));
            let reason = WITHOUT_DRAFT.iter().any(|(id, _)| *id == g.id);
            assert!(has != reason, "{}", g.id);
        }
        // Identificadores estables entre llamadas.
        assert_eq!(drafts()[0].id, all[0].id);
    }

    /// Cada borrador, tocado tal cual, se reconoce a sí mismo entre todos:
    /// los borradores se pueden distinguir entre sí.
    #[test]
    fn each_draft_identifies_itself() {
        let all = drafts();
        for p in &all {
            let mut o: [Vec<Onset>; 5] = Default::default();
            let tempo = 120.0;
            let tick = 60.0 / tempo / 960.0;
            let len = p.len_ticks() as f64;
            for bar in 0..20 {
                let t0 = 0.2 + bar as f64 * len * tick;
                for h in &p.percussion {
                    o[drum_band(h.key)].push((t0 + h.at as f64 * tick, h.velocity as f32 / 127.0));
                }
                for h in &p.bass {
                    o[3].push((t0 + h.at as f64 * tick, 0.7));
                }
                for h in &p.harmony {
                    o[4].push((t0 + h.at as f64 * tick, h.velocity as f32 / 127.0));
                }
            }
            for v in &mut o {
                v.sort_by(|a, b| a.0.total_cmp(&b.0));
                v.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
            }
            let seconds = 0.4 + 20.0 * len * tick;
            let r = identify(
                &AudioLayers {
                    drums: [&o[0], &o[1], &o[2]],
                    bass: &o[3],
                    harmony: &o[4],
                    seconds,
                },
                &all,
            );
            assert_eq!(
                r.candidates[0].pattern_id,
                p.id,
                "{}: {:?}",
                p.genre,
                r.candidates
                    .iter()
                    .take(3)
                    .map(|c| (&c.genre, c.score))
                    .collect::<Vec<_>>()
            );
        }
    }
}
