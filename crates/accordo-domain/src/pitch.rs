//! Alturas deletreadas, intervalos y tonalidades.
//!
//! Una altura se guarda con su nombre (letra + alteración + octava), no solo
//! como número MIDI, para conservar el deletreo enarmónico (Do♯ ≠ Re♭).
//! La transposición opera sobre intervalos diatónicos + cromáticos, de modo
//! que transponer y deshacer devuelve exactamente la misma escritura.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;

/// Nombre de nota (letra), de Do a Si.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Step {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

const NATURAL_SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const STEPS: [Step; 7] = [
    Step::C,
    Step::D,
    Step::E,
    Step::F,
    Step::G,
    Step::A,
    Step::B,
];

impl Step {
    pub fn index(self) -> i32 {
        self as i32
    }

    pub fn from_index(i: i32) -> Step {
        STEPS[i.rem_euclid(7) as usize]
    }

    pub fn natural_semitone(self) -> i32 {
        NATURAL_SEMITONES[self as usize]
    }

    pub fn name_en(self) -> &'static str {
        ["C", "D", "E", "F", "G", "A", "B"][self as usize]
    }

    pub fn name_es(self) -> &'static str {
        ["Do", "Re", "Mi", "Fa", "Sol", "La", "Si"][self as usize]
    }
}

/// Altura deletreada. `octave` sigue la convención científica (Do4 = Do central = MIDI 60).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpelledPitch {
    pub step: Step,
    /// Alteración en semitonos: -2 doble bemol … +2 doble sostenido.
    pub alter: i8,
    pub octave: i8,
}

fn alter_symbol_unicode(alter: i8) -> &'static str {
    match alter {
        -3 => "♭𝄫",
        -2 => "𝄫",
        -1 => "♭",
        1 => "♯",
        2 => "𝄪",
        3 => "♯𝄪",
        _ => "",
    }
}

impl SpelledPitch {
    pub fn new(step: Step, alter: i8, octave: i8) -> Result<Self, DomainError> {
        if !(-3..=3).contains(&alter) {
            return Err(DomainError::InvalidAlteration(alter));
        }
        let p = Self {
            step,
            alter,
            octave,
        };
        let midi = p.midi_i32();
        if !(0..=127).contains(&midi) {
            return Err(DomainError::PitchOutOfRange(midi));
        }
        Ok(p)
    }

    fn midi_i32(&self) -> i32 {
        (self.octave as i32 + 1) * 12 + self.step.natural_semitone() + self.alter as i32
    }

    /// Número de nota MIDI (garantizado en 0..=127 si se construyó con [`SpelledPitch::new`]).
    pub fn midi(&self) -> u8 {
        self.midi_i32() as u8
    }

    /// Posición diatónica absoluta (número de letras desde Do-1).
    fn diatonic_index(&self) -> i32 {
        self.octave as i32 * 7 + self.step.index()
    }

    /// Transpone por un intervalo, conservando la lógica de deletreo.
    pub fn transpose(&self, interval: Interval) -> Result<SpelledPitch, DomainError> {
        let total = self.diatonic_index() + interval.steps as i32;
        let step = Step::from_index(total);
        let octave = total.div_euclid(7);
        let target = self.midi_i32() + interval.semitones as i32;
        let natural = (octave + 1) * 12 + step.natural_semitone();
        let alter = target - natural;
        if !(-3..=3).contains(&alter) {
            return Err(DomainError::InvalidAlteration(alter as i8));
        }
        if !(-128..=127).contains(&octave) {
            return Err(DomainError::PitchOutOfRange(target));
        }
        SpelledPitch::new(step, alter as i8, octave as i8)
    }

    /// Nombre en español con símbolos (p. ej. "Do♯4").
    pub fn name_es(&self) -> String {
        format!(
            "{}{}{}",
            self.step.name_es(),
            alter_symbol_unicode(self.alter),
            self.octave
        )
    }

    /// Posición de la clase de altura en la línea de quintas (Do = 0, Sol = 1, Fa = -1).
    pub fn line_of_fifths(&self) -> i32 {
        const BASE: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
        BASE[self.step as usize] + 7 * self.alter as i32
    }

    /// Deletrea un número MIDI según el contexto tonal, eligiendo la grafía
    /// más cercana al centro de la tonalidad en la línea de quintas.
    pub fn spell_midi(midi: u8, key: KeySignature) -> SpelledPitch {
        let pc = midi as i32 % 12;
        let base = (7 * pc).rem_euclid(12);
        let center = key.spelling_center();
        let mut best = base;
        for k in -2..=2 {
            let p = base + 12 * k;
            let dist = (p - center).abs();
            let best_dist = (best - center).abs();
            let prefer_up = key.fifths >= 0;
            if dist < best_dist || (dist == best_dist && ((p > best) == prefer_up)) {
                best = p;
            }
        }
        let (step, alter) = from_line_of_fifths(best);
        let octave = (midi as i32 - step.natural_semitone() - alter as i32).div_euclid(12) - 1;
        SpelledPitch {
            step,
            alter,
            octave: octave as i8,
        }
    }
}

/// Letra y alteración de una posición en la línea de quintas.
fn from_line_of_fifths(p: i32) -> (Step, i8) {
    let step = Step::from_index(4 * p);
    let alter = (p + 1).div_euclid(7);
    (step, alter as i8)
}

impl fmt::Display for SpelledPitch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let acc = match self.alter {
            a if a > 0 => "#".repeat(a as usize),
            a if a < 0 => "b".repeat((-a) as usize),
            _ => String::new(),
        };
        write!(f, "{}{}{}", self.step.name_en(), acc, self.octave)
    }
}

/// Intervalo con componente diatónica (letras) y cromática (semitonos).
///
/// Tercera mayor ascendente = `{ steps: 2, semitones: 4 }`;
/// tercera disminuida = `{ steps: 2, semitones: 2 }` (suena igual que una
/// segunda mayor pero se escribe distinto).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Interval {
    pub steps: i8,
    pub semitones: i8,
}

impl Interval {
    pub const UNISON: Interval = Interval::new(0, 0);
    pub const MAJOR_SECOND: Interval = Interval::new(1, 2);
    pub const MINOR_THIRD: Interval = Interval::new(2, 3);
    pub const MAJOR_THIRD: Interval = Interval::new(2, 4);
    pub const PERFECT_FOURTH: Interval = Interval::new(3, 5);
    pub const PERFECT_FIFTH: Interval = Interval::new(4, 7);
    pub const MAJOR_SIXTH: Interval = Interval::new(5, 9);
    pub const OCTAVE: Interval = Interval::new(7, 12);

    pub const fn new(steps: i8, semitones: i8) -> Self {
        Self { steps, semitones }
    }

    pub fn between(from: SpelledPitch, to: SpelledPitch) -> Interval {
        Interval {
            steps: (to.diatonic_index() - from.diatonic_index()) as i8,
            semitones: (to.midi_i32() - from.midi_i32()) as i8,
        }
    }

    pub const fn inverse(self) -> Interval {
        Interval {
            steps: -self.steps,
            semitones: -self.semitones,
        }
    }

    pub const fn up_octaves(self, n: i8) -> Interval {
        Interval {
            steps: self.steps + 7 * n,
            semitones: self.semitones + 12 * n,
        }
    }

    /// Desplazamiento del intervalo en la línea de quintas.
    pub fn fifths(self) -> i32 {
        const BASE_K: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
        let d = self.steps as i32;
        let d_mod = d.rem_euclid(7);
        let natural = NATURAL_SEMITONES[d_mod as usize] + 12 * d.div_euclid(7);
        BASE_K[d_mod as usize] + 7 * (self.semitones as i32 - natural)
    }

    /// Reescribe el intervalo enarmónicamente para que la tonalidad destino
    /// no supere 7 alteraciones (p. ej. Re♯ mayor → Mi♭ mayor).
    pub fn respell_for_key(self, key: KeySignature) -> Interval {
        let mut iv = self;
        let mut target = key.fifths as i32 + iv.fifths();
        while target > 7 {
            iv.steps += 1;
            target -= 12;
        }
        while target < -7 {
            iv.steps -= 1;
            target += 12;
        }
        iv
    }
}

/// Modo de la tonalidad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
}

impl Mode {
    /// Posición de la tónica respecto a la armadura en la línea de quintas.
    fn tonic_offset(self) -> i32 {
        match self {
            Mode::Lydian => -1,
            Mode::Major => 0,
            Mode::Mixolydian => 1,
            Mode::Dorian => 2,
            Mode::Minor => 3,
            Mode::Phrygian => 4,
            Mode::Locrian => 5,
        }
    }

    pub fn is_minor_type(self) -> bool {
        matches!(
            self,
            Mode::Minor | Mode::Dorian | Mode::Phrygian | Mode::Locrian
        )
    }
}

/// Armadura + modo. `fifths`: positivo = sostenidos, negativo = bemoles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeySignature {
    pub fifths: i8,
    pub mode: Mode,
}

const SHARP_ORDER: [Step; 7] = [
    Step::F,
    Step::C,
    Step::G,
    Step::D,
    Step::A,
    Step::E,
    Step::B,
];

impl KeySignature {
    pub fn new(fifths: i8, mode: Mode) -> Result<Self, DomainError> {
        if !(-7..=7).contains(&fifths) {
            return Err(DomainError::InvalidKeySignature(fifths));
        }
        Ok(Self { fifths, mode })
    }

    pub fn c_major() -> Self {
        Self {
            fifths: 0,
            mode: Mode::Major,
        }
    }

    /// Alteración que la armadura aplica a una letra.
    pub fn alter_for(&self, step: Step) -> i8 {
        let n = self.fifths.unsigned_abs() as usize;
        if self.fifths > 0 && SHARP_ORDER[..n].contains(&step) {
            1
        } else if self.fifths < 0 && SHARP_ORDER[7 - n..].contains(&step) {
            -1
        } else {
            0
        }
    }

    /// Tónica (letra y alteración).
    pub fn tonic(&self) -> (Step, i8) {
        from_line_of_fifths(self.fifths as i32 + self.mode.tonic_offset())
    }

    /// Nombre en español («Mi menor», «Si♭ mayor», «Re dórico»).
    pub fn name_es(&self) -> String {
        let (step, alter) = self.tonic();
        let mode = match self.mode {
            Mode::Major => "mayor",
            Mode::Minor => "menor",
            Mode::Dorian => "dórico",
            Mode::Phrygian => "frigio",
            Mode::Lydian => "lidio",
            Mode::Mixolydian => "mixolidio",
            Mode::Locrian => "locrio",
        };
        format!("{}{} {mode}", step.name_es(), alter_symbol_unicode(alter))
    }

    fn spelling_center(&self) -> i32 {
        self.fifths as i32 + if self.mode.is_minor_type() { 3 } else { 2 }
    }

    /// Transpone la tonalidad; el intervalo debe venir ya ajustado con
    /// [`Interval::respell_for_key`] si la armadura resultante excede 7.
    pub fn transpose(&self, interval: Interval) -> Result<KeySignature, DomainError> {
        let f = self.fifths as i32 + interval.fifths();
        if !(-7..=7).contains(&f) {
            return Err(DomainError::InvalidKeySignature(f.clamp(-128, 127) as i8));
        }
        Ok(KeySignature {
            fifths: f as i8,
            mode: self.mode,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn p(step: Step, alter: i8, octave: i8) -> SpelledPitch {
        SpelledPitch::new(step, alter, octave).unwrap()
    }

    #[test]
    fn midi_numbers() {
        assert_eq!(p(Step::C, 0, 4).midi(), 60);
        assert_eq!(p(Step::A, 0, 4).midi(), 69);
        assert_eq!(p(Step::B, 1, 3).midi(), 60); // Si♯3 = Do4
        assert_eq!(p(Step::C, -1, 4).midi(), 59); // Do♭4 = Si3
        assert_eq!(p(Step::G, 0, 9).midi(), 127);
        assert!(SpelledPitch::new(Step::G, 1, 9).is_err()); // MIDI 128
    }

    #[test]
    fn transposition_keeps_spelling() {
        // Mi4 + tercera mayor = Sol♯4 (no La♭4).
        assert_eq!(
            p(Step::E, 0, 4).transpose(Interval::MAJOR_THIRD).unwrap(),
            p(Step::G, 1, 4)
        );
        // Si♭3 + segunda mayor = Do4 (cruza octava).
        assert_eq!(
            p(Step::B, -1, 3).transpose(Interval::MAJOR_SECOND).unwrap(),
            p(Step::C, 0, 4)
        );
        // Fa4 - quinta justa = Si♭3.
        assert_eq!(
            p(Step::F, 0, 4)
                .transpose(Interval::PERFECT_FIFTH.inverse())
                .unwrap(),
            p(Step::B, -1, 3)
        );
        // Clarinete en Si♭: suena una segunda mayor por debajo de lo escrito.
        assert_eq!(
            p(Step::D, 0, 5)
                .transpose(Interval::MAJOR_SECOND.inverse())
                .unwrap(),
            p(Step::C, 0, 5)
        );
    }

    #[test]
    fn interval_fifths() {
        assert_eq!(Interval::PERFECT_FIFTH.fifths(), 1);
        assert_eq!(Interval::MAJOR_SECOND.fifths(), 2);
        assert_eq!(Interval::MINOR_THIRD.fifths(), -3);
        assert_eq!(Interval::PERFECT_FOURTH.inverse().fifths(), 1);
        assert_eq!(Interval::MAJOR_SECOND.inverse().fifths(), -2);
        assert_eq!(Interval::OCTAVE.fifths(), 0);
    }

    #[test]
    fn key_signatures() {
        let d_major = KeySignature::new(2, Mode::Major).unwrap();
        assert_eq!(d_major.tonic(), (Step::D, 0));
        assert_eq!(d_major.alter_for(Step::F), 1);
        assert_eq!(d_major.alter_for(Step::C), 1);
        assert_eq!(d_major.alter_for(Step::G), 0);
        let f_minor = KeySignature::new(-4, Mode::Minor).unwrap();
        assert_eq!(f_minor.tonic(), (Step::F, 0));
        assert_eq!(f_minor.alter_for(Step::D), -1);
        assert_eq!(f_minor.alter_for(Step::G), 0);
        let e_minor = KeySignature::new(1, Mode::Minor).unwrap();
        assert_eq!(e_minor.tonic(), (Step::E, 0));
        // Sol mayor + segunda mayor = La mayor (3 sostenidos).
        let g = KeySignature::new(1, Mode::Major).unwrap();
        assert_eq!(g.transpose(Interval::MAJOR_SECOND).unwrap().fifths, 3);
    }

    #[test]
    fn respell_avoids_theoretical_keys() {
        // Do♯ mayor (7♯) + segunda mayor → Re♯ (9♯) inválida → Mi♭ mayor (3♭).
        let cs = KeySignature::new(7, Mode::Major).unwrap();
        assert!(cs.transpose(Interval::MAJOR_SECOND).is_err());
        let iv = Interval::MAJOR_SECOND.respell_for_key(cs);
        assert_eq!(iv, Interval::new(2, 2)); // tercera disminuida
        let k = cs.transpose(iv).unwrap();
        assert_eq!(k.fifths, -3);
        assert_eq!(k.tonic(), (Step::E, -1));
    }

    #[test]
    fn spelling_by_context() {
        let c = KeySignature::c_major();
        assert_eq!(SpelledPitch::spell_midi(61, c), p(Step::C, 1, 4));
        assert_eq!(SpelledPitch::spell_midi(63, c), p(Step::E, -1, 4));
        assert_eq!(SpelledPitch::spell_midi(70, c), p(Step::B, -1, 4));
        assert_eq!(SpelledPitch::spell_midi(66, c), p(Step::F, 1, 4));
        // La menor: sensible Sol♯.
        let am = KeySignature::new(0, Mode::Minor).unwrap();
        assert_eq!(SpelledPitch::spell_midi(68, am), p(Step::G, 1, 4));
        // Re menor: sensible Do♯ aunque la armadura tenga bemol.
        let dm = KeySignature::new(-1, Mode::Minor).unwrap();
        assert_eq!(SpelledPitch::spell_midi(61, dm), p(Step::C, 1, 4));
        // Mi♭ mayor: notas diatónicas con bemoles.
        let eb = KeySignature::new(-3, Mode::Major).unwrap();
        assert_eq!(SpelledPitch::spell_midi(68, eb), p(Step::A, -1, 4));
        // Si mayor: La♯.
        let b = KeySignature::new(5, Mode::Major).unwrap();
        assert_eq!(SpelledPitch::spell_midi(70, b), p(Step::A, 1, 4));
        // Do♭ al borde de la octava: Si3 en Do mayor.
        assert_eq!(SpelledPitch::spell_midi(59, c), p(Step::B, 0, 3));
    }

    #[test]
    fn diatonic_notes_follow_signature() {
        for fifths in -7..=7i8 {
            let key = KeySignature::new(fifths, Mode::Major).unwrap();
            let (tonic_step, tonic_alter) = key.tonic();
            let tonic = SpelledPitch::new(tonic_step, tonic_alter, 4).unwrap();
            for (steps, semis) in [(0, 0), (1, 2), (2, 4), (3, 5), (4, 7), (5, 9), (6, 11)] {
                let note = tonic.transpose(Interval::new(steps, semis)).unwrap();
                assert_eq!(
                    note.alter,
                    key.alter_for(note.step),
                    "key {fifths}, degree {steps}"
                );
                assert_eq!(SpelledPitch::spell_midi(note.midi(), key), note);
            }
        }
    }

    #[test]
    fn names() {
        assert_eq!(p(Step::C, 1, 4).name_es(), "Do♯4");
        assert_eq!(p(Step::B, -1, 3).to_string(), "Bb3");
    }

    fn arb_pitch() -> impl Strategy<Value = SpelledPitch> {
        (0usize..7, -1i8..=1, 2i8..=7)
            .prop_map(|(s, a, o)| SpelledPitch::new(STEPS[s], a, o).unwrap())
    }

    proptest! {
        #[test]
        fn transpose_then_inverse_is_identity(
            pitch in arb_pitch(),
            steps in -9i8..=9,
            extra in -1i8..=1,
        ) {
            let d = steps as i32;
            let natural = NATURAL_SEMITONES[d.rem_euclid(7) as usize] + 12 * d.div_euclid(7);
            let iv = Interval::new(steps, (natural + extra as i32) as i8);
            if let Ok(up) = pitch.transpose(iv) {
                prop_assert_eq!(up.midi() as i32 - pitch.midi() as i32, iv.semitones as i32);
                prop_assert_eq!(up.transpose(iv.inverse()).unwrap(), pitch);
                prop_assert_eq!(Interval::between(pitch, up), iv);
            }
        }

        #[test]
        fn spelling_preserves_midi(midi in 12u8..=115, fifths in -7i8..=7, minor in any::<bool>()) {
            let key = KeySignature::new(fifths, if minor { Mode::Minor } else { Mode::Major }).unwrap();
            let s = SpelledPitch::spell_midi(midi, key);
            prop_assert_eq!(s.midi(), midi);
            prop_assert!(s.alter.abs() <= 2);
        }
    }

    #[test]
    fn key_names_in_spanish() {
        let k = |f, m| KeySignature::new(f, m).unwrap().name_es();
        assert_eq!(k(1, Mode::Minor), "Mi menor");
        assert_eq!(k(-2, Mode::Major), "Si♭ mayor");
        assert_eq!(k(3, Mode::Minor), "Fa♯ menor");
        assert_eq!(k(0, Mode::Dorian), "Re dórico");
    }
}
