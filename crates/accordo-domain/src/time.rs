//! Tiempo musical: tics, mapa de tempo, mapa de compás y mapa de tonalidad.
//!
//! Todo evento simbólico se ubica en tics ([`PPQ`] por negra). Las
//! conversiones tic ↔ segundo ↔ muestra se hacen solo aquí, para que audio,
//! MIDI y partitura compartan exactamente la misma línea de tiempo.

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::pitch::KeySignature;

/// Resolución: tics por negra.
pub const PPQ: u32 = 960;

/// Posición o duración simbólica en tics.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Tick(pub u64);

impl Tick {
    pub const ZERO: Tick = Tick(0);

    /// Duración de `n` negras.
    pub const fn quarters(n: u64) -> Tick {
        Tick(n * PPQ as u64)
    }
}

/// Cambio de tempo, expresado en negras por minuto.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    pub at: Tick,
    pub bpm: f64,
}

fn validate_bpm(bpm: f64) -> Result<(), DomainError> {
    if bpm.is_finite() && (1.0..=1000.0).contains(&bpm) {
        Ok(())
    } else {
        Err(DomainError::InvalidTempo(bpm))
    }
}

/// Mapa de tempo con cambios instantáneos. Siempre existe un cambio en el tic 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoMap {
    changes: Vec<TempoChange>,
}

impl TempoMap {
    pub fn new(initial_bpm: f64) -> Result<Self, DomainError> {
        validate_bpm(initial_bpm)?;
        Ok(Self {
            changes: vec![TempoChange {
                at: Tick::ZERO,
                bpm: initial_bpm,
            }],
        })
    }

    /// Reconstruye un mapa a partir de cambios persistidos (los ordena y valida).
    pub fn from_changes(mut changes: Vec<TempoChange>) -> Result<Self, DomainError> {
        changes.sort_by_key(|c| c.at);
        changes.dedup_by_key(|c| c.at);
        for c in &changes {
            validate_bpm(c.bpm)?;
        }
        match changes.first() {
            Some(first) if first.at == Tick::ZERO => Ok(Self { changes }),
            _ => Err(DomainError::CannotRemoveInitialTempo),
        }
    }

    pub fn changes(&self) -> &[TempoChange] {
        &self.changes
    }

    /// Inserta o reemplaza un cambio de tempo. Devuelve el BPM anterior en
    /// ese tic exacto si existía.
    pub fn set(&mut self, at: Tick, bpm: f64) -> Result<Option<f64>, DomainError> {
        validate_bpm(bpm)?;
        match self.changes.binary_search_by_key(&at, |c| c.at) {
            Ok(i) => Ok(Some(std::mem::replace(&mut self.changes[i].bpm, bpm))),
            Err(i) => {
                self.changes.insert(i, TempoChange { at, bpm });
                Ok(None)
            }
        }
    }

    /// Elimina el cambio en `at`. El cambio inicial no se puede eliminar.
    pub fn remove(&mut self, at: Tick) -> Result<f64, DomainError> {
        if at == Tick::ZERO {
            return Err(DomainError::CannotRemoveInitialTempo);
        }
        let i = self
            .changes
            .binary_search_by_key(&at, |c| c.at)
            .map_err(|_| DomainError::TempoChangeNotFound(at.0))?;
        Ok(self.changes.remove(i).bpm)
    }

    fn index_at(&self, t: Tick) -> usize {
        match self.changes.binary_search_by_key(&t, |c| c.at) {
            Ok(i) => i,
            Err(i) => i - 1, // i >= 1 porque siempre hay un cambio en 0
        }
    }

    pub fn bpm_at(&self, t: Tick) -> f64 {
        self.changes[self.index_at(t)].bpm
    }

    fn seconds_per_tick(bpm: f64) -> f64 {
        60.0 / (bpm * PPQ as f64)
    }

    /// Segundos transcurridos desde el inicio hasta el tic `t`.
    pub fn tick_to_seconds(&self, t: Tick) -> f64 {
        let mut seconds = 0.0;
        let last = self.index_at(t);
        for (i, c) in self.changes[..=last].iter().enumerate() {
            let end = if i == last { t } else { self.changes[i + 1].at };
            seconds += (end.0 - c.at.0) as f64 * Self::seconds_per_tick(c.bpm);
        }
        seconds
    }

    /// Tic más cercano a un instante en segundos (negativos se recortan a 0).
    pub fn seconds_to_tick(&self, seconds: f64) -> Tick {
        if seconds.is_nan() || seconds <= 0.0 {
            return Tick::ZERO;
        }
        let mut elapsed = 0.0;
        for (i, c) in self.changes.iter().enumerate() {
            let spt = Self::seconds_per_tick(c.bpm);
            if let Some(next) = self.changes.get(i + 1) {
                let segment = (next.at.0 - c.at.0) as f64 * spt;
                if seconds < elapsed + segment {
                    return Tick(c.at.0 + ((seconds - elapsed) / spt).round() as u64);
                }
                elapsed += segment;
            } else {
                return Tick(c.at.0 + ((seconds - elapsed) / spt).round() as u64);
            }
        }
        unreachable!("tempo map always has at least one change")
    }

    /// Muestra de audio (redondeada) correspondiente al tic `t`.
    pub fn tick_to_sample(&self, t: Tick, sample_rate: u32) -> u64 {
        (self.tick_to_seconds(t) * sample_rate as f64).round() as u64
    }

    pub fn sample_to_tick(&self, sample: u64, sample_rate: u32) -> Tick {
        self.seconds_to_tick(sample as f64 / sample_rate as f64)
    }
}

/// Indicación de compás. El denominador debe ser potencia de dos (1..=64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl TimeSignature {
    pub fn new(numerator: u8, denominator: u8) -> Result<Self, DomainError> {
        let valid_den = matches!(denominator, 1 | 2 | 4 | 8 | 16 | 32 | 64);
        if numerator == 0 || numerator > 64 || !valid_den {
            return Err(DomainError::InvalidTimeSignature(numerator, denominator));
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// Duración de un compás en tics.
    pub fn bar_ticks(&self) -> u64 {
        self.numerator as u64 * (PPQ as u64 * 4 / self.denominator as u64)
    }

    /// Duración de un pulso (unidad del denominador) en tics.
    pub fn beat_ticks(&self) -> u64 {
        PPQ as u64 * 4 / self.denominator as u64
    }
}

/// Cambio de compás al inicio del compás `bar` (contado desde 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterChange {
    pub bar: u32,
    pub signature: TimeSignature,
}

/// Mapa de compases. Siempre existe un cambio en el compás 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeterMap {
    changes: Vec<MeterChange>,
}

/// Posición musical legible: compás y pulso desde 1, más tics restantes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarBeat {
    pub bar: u32,
    pub beat: u32,
    pub tick: u64,
}

impl MeterMap {
    pub fn new(initial: TimeSignature) -> Self {
        Self {
            changes: vec![MeterChange {
                bar: 0,
                signature: initial,
            }],
        }
    }

    pub fn from_changes(mut changes: Vec<MeterChange>) -> Result<Self, DomainError> {
        changes.sort_by_key(|c| c.bar);
        changes.dedup_by_key(|c| c.bar);
        for c in &changes {
            TimeSignature::new(c.signature.numerator, c.signature.denominator)?;
        }
        match changes.first() {
            Some(first) if first.bar == 0 => Ok(Self { changes }),
            _ => Err(DomainError::InvalidTimeSignature(0, 0)),
        }
    }

    pub fn changes(&self) -> &[MeterChange] {
        &self.changes
    }

    /// Inserta o reemplaza el compás a partir de `bar`. Devuelve el anterior si existía.
    pub fn set(&mut self, bar: u32, signature: TimeSignature) -> Option<TimeSignature> {
        match self.changes.binary_search_by_key(&bar, |c| c.bar) {
            Ok(i) => Some(std::mem::replace(&mut self.changes[i].signature, signature)),
            Err(i) => {
                self.changes.insert(i, MeterChange { bar, signature });
                None
            }
        }
    }

    /// Elimina el cambio en `bar` (no el inicial).
    pub fn remove(&mut self, bar: u32) -> Option<TimeSignature> {
        if bar == 0 {
            return None;
        }
        let i = self.changes.binary_search_by_key(&bar, |c| c.bar).ok()?;
        Some(self.changes.remove(i).signature)
    }

    pub fn signature_at_bar(&self, bar: u32) -> TimeSignature {
        let i = match self.changes.binary_search_by_key(&bar, |c| c.bar) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        self.changes[i].signature
    }

    /// Tic en el que empieza el compás `bar` (desde 0).
    pub fn bar_start(&self, bar: u32) -> Tick {
        let mut tick = 0u64;
        for (i, c) in self.changes.iter().enumerate() {
            if c.bar >= bar {
                break;
            }
            let end = self.changes.get(i + 1).map_or(bar, |n| n.bar.min(bar));
            tick += (end - c.bar) as u64 * c.signature.bar_ticks();
        }
        Tick(tick)
    }

    /// Convierte un tic en compás/pulso/tic (compás y pulso desde 1).
    pub fn to_bar_beat(&self, t: Tick) -> BarBeat {
        let mut start = 0u64;
        for (i, c) in self.changes.iter().enumerate() {
            let bar_len = c.signature.bar_ticks();
            let segment_end = self
                .changes
                .get(i + 1)
                .map(|n| start + (n.bar - c.bar) as u64 * bar_len);
            if segment_end.is_none_or(|end| t.0 < end) {
                let offset = t.0 - start;
                let bars = offset / bar_len;
                let in_bar = offset % bar_len;
                let beat_len = c.signature.beat_ticks();
                return BarBeat {
                    bar: c.bar + bars as u32 + 1,
                    beat: (in_bar / beat_len) as u32 + 1,
                    tick: in_bar % beat_len,
                };
            }
            start = segment_end.unwrap_or(start);
        }
        unreachable!("meter map always has at least one change")
    }
}

/// Tonalidad vigente desde un tic, con confianza si proviene de un análisis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyChange {
    pub at: Tick,
    pub key: KeySignature,
    /// `None` si la indicó el usuario; `Some(0..=1)` si proviene de un análisis.
    pub confidence: Option<f32>,
}

/// Mapa de tonalidades: admite modulaciones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyMap {
    changes: Vec<KeyChange>,
}

impl KeyMap {
    pub fn new(initial: KeySignature) -> Self {
        Self {
            changes: vec![KeyChange {
                at: Tick::ZERO,
                key: initial,
                confidence: None,
            }],
        }
    }

    pub fn from_changes(mut changes: Vec<KeyChange>) -> Result<Self, DomainError> {
        changes.sort_by_key(|c| c.at);
        changes.dedup_by_key(|c| c.at);
        match changes.first() {
            Some(first) if first.at == Tick::ZERO => Ok(Self { changes }),
            _ => Err(DomainError::InvalidKeySignature(0)),
        }
    }

    pub fn changes(&self) -> &[KeyChange] {
        &self.changes
    }

    pub fn set(&mut self, change: KeyChange) -> Option<KeyChange> {
        match self.changes.binary_search_by_key(&change.at, |c| c.at) {
            Ok(i) => Some(std::mem::replace(&mut self.changes[i], change)),
            Err(i) => {
                self.changes.insert(i, change);
                None
            }
        }
    }

    pub fn remove(&mut self, at: Tick) -> Option<KeyChange> {
        if at == Tick::ZERO {
            return None;
        }
        let i = self.changes.binary_search_by_key(&at, |c| c.at).ok()?;
        Some(self.changes.remove(i))
    }

    pub fn key_at(&self, t: Tick) -> KeySignature {
        let i = match self.changes.binary_search_by_key(&t, |c| c.at) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        self.changes[i].key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn constant_tempo_conversion() {
        let map = TempoMap::new(120.0).unwrap();
        // A 120 BPM una negra dura 0,5 s.
        assert!((map.tick_to_seconds(Tick::quarters(1)) - 0.5).abs() < 1e-12);
        assert_eq!(map.tick_to_sample(Tick::quarters(2), 48_000), 48_000);
        assert_eq!(map.seconds_to_tick(1.5), Tick::quarters(3));
    }

    #[test]
    fn tempo_change_mid_piece() {
        let mut map = TempoMap::new(60.0).unwrap();
        map.set(Tick::quarters(4), 120.0).unwrap();
        // 4 negras a 60 = 4 s; 2 negras más a 120 = 1 s.
        assert!((map.tick_to_seconds(Tick::quarters(6)) - 5.0).abs() < 1e-12);
        assert_eq!(map.seconds_to_tick(4.5), Tick::quarters(5));
        assert_eq!(map.bpm_at(Tick::quarters(3)), 60.0);
        assert_eq!(map.bpm_at(Tick::quarters(4)), 120.0);
    }

    #[test]
    fn invalid_tempo_rejected() {
        assert!(TempoMap::new(0.0).is_err());
        assert!(TempoMap::new(f64::NAN).is_err());
        let mut map = TempoMap::new(100.0).unwrap();
        assert_eq!(
            map.remove(Tick::ZERO),
            Err(DomainError::CannotRemoveInitialTempo)
        );
    }

    #[test]
    fn meter_positions() {
        let mut meter = MeterMap::new(TimeSignature::new(4, 4).unwrap());
        meter.set(2, TimeSignature::new(3, 4).unwrap());
        meter.set(4, TimeSignature::new(6, 8).unwrap());
        // Compases 0-1 en 4/4 (3840 tics c/u), 2-3 en 3/4 (2880), luego 6/8 (2880).
        assert_eq!(meter.bar_start(2), Tick(7680));
        assert_eq!(meter.bar_start(4), Tick(7680 + 5760));
        assert_eq!(meter.bar_start(5), Tick(7680 + 5760 + 2880));
        let pos = meter.to_bar_beat(Tick(7680 + 960 + 10));
        assert_eq!(
            pos,
            BarBeat {
                bar: 3,
                beat: 2,
                tick: 10
            }
        );
        // En 6/8 el pulso es la corchea (480 tics).
        let pos = meter.to_bar_beat(Tick(7680 + 5760 + 480 * 5));
        assert_eq!(
            pos,
            BarBeat {
                bar: 5,
                beat: 6,
                tick: 0
            }
        );
    }

    #[test]
    fn invalid_time_signature() {
        assert!(TimeSignature::new(3, 3).is_err());
        assert!(TimeSignature::new(0, 4).is_err());
        assert!(TimeSignature::new(7, 8).is_ok());
    }

    proptest! {
        #[test]
        fn tick_seconds_roundtrip(
            bpm1 in 20.0f64..300.0,
            bpm2 in 20.0f64..300.0,
            change in 1u64..100_000,
            t in 0u64..1_000_000,
        ) {
            let mut map = TempoMap::new(bpm1).unwrap();
            map.set(Tick(change), bpm2).unwrap();
            let back = map.seconds_to_tick(map.tick_to_seconds(Tick(t)));
            prop_assert_eq!(back, Tick(t));
        }

        #[test]
        fn bar_start_matches_bar_beat(n in 1u8..13, den_pow in 0u32..5, bar in 0u32..500) {
            let sig = TimeSignature::new(n, 1u8 << den_pow).unwrap();
            let mut meter = MeterMap::new(TimeSignature::new(4, 4).unwrap());
            meter.set(7, sig);
            let pos = meter.to_bar_beat(meter.bar_start(bar));
            prop_assert_eq!(pos, BarBeat { bar: bar + 1, beat: 1, tick: 0 });
        }
    }
}
