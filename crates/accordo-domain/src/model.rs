//! Proyecto musical: pistas, partes, notas, clips de audio y metadatos.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::DomainError;
use crate::pitch::{Interval, KeySignature, SpelledPitch};
use crate::rights::{Contributor, RightsRecord};
use crate::time::{KeyMap, MeterMap, TempoMap, Tick, TimeSignature};

/// Proyecto completo. Es la única fuente de verdad: UI, audio e IA leen de
/// aquí y solo lo modifican mediante [`crate::Command`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub format_version: u32,
    pub title: String,
    pub description: String,
    /// Milisegundos desde la época Unix.
    pub created_ms: i64,
    pub modified_ms: i64,
    /// Frecuencia de muestreo del proyecto (Hz).
    pub sample_rate: u32,
    pub contributors: Vec<Contributor>,
    pub tempo: TempoMap,
    pub meter: MeterMap,
    pub keys: KeyMap,
    pub tracks: Vec<Track>,
    pub assets: Vec<AssetRef>,
    pub rights: Vec<RightsRecord>,
}

impl Project {
    /// Proyecto vacío: 120 BPM, 4/4, Do mayor, 48 kHz.
    pub fn new(title: impl Into<String>, now_ms: i64) -> Result<Self, DomainError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(DomainError::EmptyTitle);
        }
        Ok(Self {
            id: Uuid::new_v4(),
            format_version: crate::FORMAT_VERSION,
            title,
            description: String::new(),
            created_ms: now_ms,
            modified_ms: now_ms,
            sample_rate: 48_000,
            contributors: Vec::new(),
            tempo: TempoMap::new(120.0)?,
            meter: MeterMap::new(TimeSignature::new(4, 4)?),
            keys: KeyMap::new(KeySignature::c_major()),
            tracks: Vec::new(),
            assets: Vec::new(),
            rights: Vec::new(),
        })
    }

    pub fn track(&self, id: Uuid) -> Result<&Track, DomainError> {
        self.tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or(DomainError::TrackNotFound(id))
    }

    pub fn track_mut(&mut self, id: Uuid) -> Result<&mut Track, DomainError> {
        self.tracks
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(DomainError::TrackNotFound(id))
    }

    pub fn track_index(&self, id: Uuid) -> Result<usize, DomainError> {
        self.tracks
            .iter()
            .position(|t| t.id == id)
            .ok_or(DomainError::TrackNotFound(id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Pista de audio con clips.
    Audio,
    /// Pista simbólica (MIDI/partitura) que suena con un instrumento virtual.
    Instrument,
}

/// Pista del proyecto. Una pista de instrumento tiene `part`; una de audio, `clips`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Uuid,
    pub name: String,
    pub kind: TrackKind,
    /// Índice en la paleta de colores de pista (0..8).
    pub color: u8,
    pub volume_db: f32,
    /// -1 izquierda … 0 centro … 1 derecha.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub part: Option<Part>,
    pub clips: Vec<Clip>,
    /// Pista de la que se derivó (p. ej. pista separada desde la mezcla original).
    pub derived_from: Option<Uuid>,
}

impl Track {
    pub fn new_instrument(name: impl Into<String>, part: Part) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind: TrackKind::Instrument,
            color: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            part: Some(part),
            clips: Vec::new(),
            derived_from: None,
        }
    }

    pub fn new_audio(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind: TrackKind::Audio,
            color: 0,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            part: None,
            clips: Vec::new(),
            derived_from: None,
        }
    }

    pub fn part_mut(&mut self) -> Result<&mut Part, DomainError> {
        let id = self.id;
        self.part.as_mut().ok_or(DomainError::TrackHasNoPart(id))
    }
}

/// Signo de clave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClefSign {
    G,
    F,
    C,
    Percussion,
    Tab,
}

/// Clave: signo, línea del pentagrama (1 = inferior) y desplazamiento de octava.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clef {
    pub sign: ClefSign,
    pub line: u8,
    /// -1 = 8va bassa (guitarra, tenor), +1 = 8va alta (flautín en algunas ediciones).
    pub octave_shift: i8,
}

impl Clef {
    pub const TREBLE: Clef = Clef {
        sign: ClefSign::G,
        line: 2,
        octave_shift: 0,
    };
    pub const TREBLE_8VB: Clef = Clef {
        sign: ClefSign::G,
        line: 2,
        octave_shift: -1,
    };
    pub const BASS: Clef = Clef {
        sign: ClefSign::F,
        line: 4,
        octave_shift: 0,
    };
    pub const BASS_8VB: Clef = Clef {
        sign: ClefSign::F,
        line: 4,
        octave_shift: -1,
    };
    pub const SOPRANO: Clef = Clef {
        sign: ClefSign::C,
        line: 1,
        octave_shift: 0,
    };
    pub const MEZZO_SOPRANO: Clef = Clef {
        sign: ClefSign::C,
        line: 2,
        octave_shift: 0,
    };
    pub const ALTO: Clef = Clef {
        sign: ClefSign::C,
        line: 3,
        octave_shift: 0,
    };
    pub const TENOR: Clef = Clef {
        sign: ClefSign::C,
        line: 4,
        octave_shift: 0,
    };
    pub const BARITONE_C: Clef = Clef {
        sign: ClefSign::C,
        line: 5,
        octave_shift: 0,
    };
    pub const PERCUSSION: Clef = Clef {
        sign: ClefSign::Percussion,
        line: 3,
        octave_shift: 0,
    };
    pub const TAB: Clef = Clef {
        sign: ClefSign::Tab,
        line: 5,
        octave_shift: 0,
    };
}

/// Pentagrama de una parte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Staff {
    pub clef: Clef,
    /// Número de líneas (5 normal, 1 para percusión de una línea, 6 para tablatura).
    pub lines: u8,
}

/// Parte musical simbólica de un instrumento.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// Identificador en la biblioteca de instrumentos (p. ej. "andean.quena").
    pub instrument_id: String,
    /// Intervalo de lo escrito a lo que suena (Clarinete en Si♭: segunda mayor descendente).
    pub transposition: Interval,
    pub staves: Vec<Staff>,
    /// Notas ordenadas por inicio. Las alturas son las que SUENAN (tono de concierto).
    pub notes: Vec<NoteEvent>,
}

impl Part {
    pub fn new(instrument_id: impl Into<String>, staves: Vec<Staff>) -> Self {
        Self {
            instrument_id: instrument_id.into(),
            transposition: Interval::UNISON,
            staves,
            notes: Vec::new(),
        }
    }

    /// Inserta manteniendo el orden por inicio.
    pub fn insert_note(&mut self, note: NoteEvent) {
        let i = self
            .notes
            .partition_point(|n| (n.start, n.id) < (note.start, note.id));
        self.notes.insert(i, note);
    }

    pub fn note_index(&self, id: Uuid) -> Result<usize, DomainError> {
        self.notes
            .iter()
            .position(|n| n.id == id)
            .ok_or(DomainError::NoteNotFound(id))
    }

    /// Altura escrita para un músico que lee esta parte.
    pub fn written_pitch(&self, sounding: SpelledPitch) -> Result<SpelledPitch, DomainError> {
        sounding.transpose(self.transposition.inverse())
    }
}

/// Origen y revisión de una nota.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteStatus {
    /// Escrita por el usuario.
    Manual,
    /// Producida automáticamente (transcripción, IA), sin revisar.
    Automatic,
    /// Producida automáticamente y corregida por el usuario.
    Corrected,
    /// Revisada y aprobada por el usuario.
    Validated,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteEvent {
    pub id: Uuid,
    pub start: Tick,
    pub duration: Tick,
    pub pitch: SpelledPitch,
    pub velocity: u8,
    /// Voz dentro del pentagrama (1..4).
    pub voice: u8,
    /// Índice de pentagrama dentro de la parte.
    pub staff: u8,
    pub tie_to_next: bool,
    pub status: NoteStatus,
    /// Confianza 0..=1 si proviene de un modelo.
    pub confidence: Option<f32>,
    /// Articulaciones de la nota.
    #[serde(default)]
    pub articulations: Vec<Articulation>,
    /// Indicación dinámica que empieza en esta nota.
    #[serde(default)]
    pub dynamic: Option<Dynamic>,
    /// Sílaba de la letra (primera estrofa). Un guion final («Huay-») la une
    /// con la sílaba siguiente.
    #[serde(default)]
    pub lyric: Option<String>,
    /// Sílabas de las estrofas 2, 3…; una cadena vacía es «sin sílaba».
    #[serde(default)]
    pub more_verses: Vec<String>,
    /// Ligadura de expresión desde esta nota hasta la nota indicada (de la misma parte).
    #[serde(default)]
    pub slur_to: Option<Uuid>,
}

/// Articulaciones admitidas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Articulation {
    Staccato,
    Accent,
    Tenuto,
    Marcato,
    Fermata,
}

/// Indicaciones dinámicas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dynamic {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
    Sfz,
}

impl Dynamic {
    /// Texto de la indicación ("mf").
    pub fn symbol(self) -> &'static str {
        match self {
            Dynamic::Ppp => "ppp",
            Dynamic::Pp => "pp",
            Dynamic::P => "p",
            Dynamic::Mp => "mp",
            Dynamic::Mf => "mf",
            Dynamic::F => "f",
            Dynamic::Ff => "ff",
            Dynamic::Fff => "fff",
            Dynamic::Sfz => "sfz",
        }
    }

    pub fn from_symbol(s: &str) -> Option<Self> {
        Some(match s {
            "ppp" => Dynamic::Ppp,
            "pp" => Dynamic::Pp,
            "p" => Dynamic::P,
            "mp" => Dynamic::Mp,
            "mf" => Dynamic::Mf,
            "f" => Dynamic::F,
            "ff" => Dynamic::Ff,
            "fff" => Dynamic::Fff,
            "sfz" => Dynamic::Sfz,
            _ => return None,
        })
    }

    /// Velocidad MIDI equivalente para la reproducción.
    pub fn velocity(self) -> u8 {
        match self {
            Dynamic::Ppp => 20,
            Dynamic::Pp => 33,
            Dynamic::P => 49,
            Dynamic::Mp => 64,
            Dynamic::Mf => 80,
            Dynamic::F => 96,
            Dynamic::Ff => 112,
            Dynamic::Fff => 127,
            Dynamic::Sfz => 120,
        }
    }
}

impl NoteEvent {
    /// Sílaba de la estrofa `n` (desde 1), si la hay.
    pub fn verse(&self, n: usize) -> Option<&str> {
        match n {
            0 => None,
            1 => self.lyric.as_deref(),
            _ => self.more_verses.get(n - 2).map(String::as_str),
        }
        .filter(|t| !t.is_empty())
    }

    /// Número de estrofas con sílaba en esta nota (la mayor estrofa usada).
    pub fn verse_count(&self) -> usize {
        (1..=self.more_verses.len() + 1)
            .rev()
            .find(|&n| self.verse(n).is_some())
            .unwrap_or(0)
    }

    pub fn new(start: Tick, duration: Tick, pitch: SpelledPitch) -> Result<Self, DomainError> {
        if duration.0 == 0 {
            return Err(DomainError::ZeroDuration);
        }
        Ok(Self {
            id: Uuid::new_v4(),
            start,
            duration,
            pitch,
            velocity: 80,
            voice: 1,
            staff: 0,
            tie_to_next: false,
            status: NoteStatus::Manual,
            confidence: None,
            articulations: Vec::new(),
            dynamic: None,
            lyric: None,
            more_verses: Vec::new(),
            slur_to: None,
        })
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.duration.0 == 0 {
            return Err(DomainError::ZeroDuration);
        }
        if !(1..=127).contains(&self.velocity) {
            return Err(DomainError::InvalidVelocity(self.velocity));
        }
        Ok(())
    }
}

/// Fragmento de audio colocado en una pista (edición no destructiva).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Uuid,
    pub asset_id: Uuid,
    /// Inicio en la línea de tiempo, en muestras a la frecuencia del proyecto.
    pub start_frame: u64,
    /// Desplazamiento dentro del archivo de origen, en muestras.
    pub source_offset_frame: u64,
    pub length_frames: u64,
    pub gain_db: f32,
}

/// Archivo de medios almacenado en `media/` y direccionado por su hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRef {
    pub id: Uuid,
    /// SHA-256 en hexadecimal del contenido.
    pub sha256: String,
    /// Nombre original del archivo importado.
    pub original_name: String,
    /// Ruta relativa dentro del paquete (p. ej. "media/ab12….wav").
    pub relative_path: String,
    pub byte_len: u64,
    pub format: String,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub frames: Option<u64>,
}
