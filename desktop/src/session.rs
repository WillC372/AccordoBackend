//! Estado de la aplicación: proyecto abierto, historial y proyectos recientes.
//!
//! No depende de Tauri, para poder probarlo directamente.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accordo_audio::{
    AudioBuffer, AudioEngine, AudioError, FRAMES_PER_PEAK, MixClip, MixGraph, MixTrack, Peaks,
    SynthNote, Timbre, db_to_gain,
};
use accordo_domain::{
    Clip, Command, DomainError, History, Project, RightsLayer, RightsRecord, RightsStatus,
    RightsSubject, SpelledPitch, Step, Tick, Track, TrackKind,
};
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

impl From<AudioError> for ApiError {
    fn from(e: AudioError) -> Self {
        Self::new(e.code(), e.to_string())
    }
}

impl From<accordo_interop::InteropError> for ApiError {
    fn from(e: accordo_interop::InteropError) -> Self {
        Self::new(e.code(), e.to_string())
    }
}

impl From<accordo_ai::AiError> for ApiError {
    fn from(e: accordo_ai::AiError) -> Self {
        match e {
            accordo_ai::AiError::Audio(a) => a.into(),
            accordo_ai::AiError::Cancelled => Self::new("ai.cancelled", "cancelled"),
            accordo_ai::AiError::Model(m) => Self::new("ai.model", m),
        }
    }
}

impl From<accordo_style::StyleError> for ApiError {
    fn from(e: accordo_style::StyleError) -> Self {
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
    pub clips: Vec<ClipView>,
}

/// Clip de audio; posiciones en muestras a la frecuencia del proyecto.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClipView {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub start_frame: u64,
    pub source_offset_frame: u64,
    pub length_frames: u64,
    pub gain_db: f32,
}

/// Instrumento del catálogo, para elegirlo en la interfaz.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentView {
    pub id: String,
    pub name: String,
    pub family: accordo_domain::instruments::Family,
    pub low: u8,
    pub high: u8,
    pub notes: String,
    pub staves: usize,
    pub transposing: bool,
    pub needs_validation: bool,
}

/// Partitura grabada de una pista y las notas del modelo que la componen.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScoreView {
    pub track_id: Uuid,
    pub instrument_id: String,
    pub mei: String,
    /// Tic de inicio de cada compás y final del último.
    pub measure_bounds: Vec<u64>,
    pub ppq: u32,
    pub staves: usize,
    pub low: Option<u8>,
    pub high: Option<u8>,
    /// Intervalo de lo escrito a lo que suena.
    pub transposition: accordo_domain::Interval,
    /// Armadura escrita al inicio (sostenidos positivos, bemoles negativos).
    pub written_key_fifths: i8,
    /// Notas tal como están en el modelo (se devuelven modificadas en los comandos).
    pub notes: Vec<accordo_domain::NoteEvent>,
}

/// Resultado del análisis de una fuente (notas del proyecto o una pista de audio).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisSource {
    /// `None` para el análisis de todas las partes escritas.
    pub track_id: Option<Uuid>,
    pub name: String,
    pub keys: Vec<accordo_analysis::KeyCandidate>,
    pub tempos: Vec<accordo_analysis::TempoCandidate>,
    /// Segundos analizados (el audio se limita a los primeros 90 s).
    pub seconds: f64,
}

/// Picos de un medio para dibujar su forma de onda (valores −127..127).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PeaksView {
    pub sample_rate: u32,
    pub frames_per_peak: u32,
    pub min: Vec<i8>,
    pub max: Vec<i8>,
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
    /// Frecuencia del proyecto: base de las posiciones de los clips.
    pub sample_rate: u32,
    /// Obra registrada: propietarios bloqueados.
    pub registered: bool,
    /// Hay un arreglo (de la persona usuaria o generado por ACCORDO).
    pub has_arrangement: bool,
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
    audio: Option<AudioEngine>,
    /// Audio decodificado por (sha256, frecuencia).
    buffers: HashMap<(String, u32), Arc<AudioBuffer>>,
    /// Picos por sha256.
    peaks: HashMap<String, Arc<Peaks>>,
    /// Modelo de transcripción, cargado la primera vez que se usa.
    transcriber: Option<Arc<accordo_ai::transcribe::Transcriber>>,
    /// Modelo de separación, cargado la primera vez que se usa.
    separator: Option<Arc<accordo_ai::separate::Separator>>,
    /// Grabación en curso y el instante (s) de la línea de tiempo donde empezó.
    recording: Option<(accordo_audio::Recorder, f64)>,
    /// Sonido de las partes (banco SoundFont).
    parts: PartRenderer,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordingView {
    pub recording: bool,
    pub seconds: f64,
    /// Pico de entrada (0..1) desde la consulta anterior.
    pub peak: f32,
    pub device: Option<String>,
}

/// Separación de un clip, preparada con la sesión bloqueada y ejecutada sin bloquearla.
pub struct SeparationJob {
    project_id: Uuid,
    track: Uuid,
    audio: AudioBuffer,
    start_frame: u64,
    source: accordo_domain::AssetRef,
    track_name: String,
    mode: accordo_ai::separate::Mode,
    separator: Arc<accordo_ai::separate::Separator>,
}

impl SeparationJob {
    pub fn run(&self) -> ApiResult<Vec<accordo_ai::separate::Stem>> {
        Ok(self
            .separator
            .separate(&self.audio, self.mode, &mut |_| true)?)
    }
}

/// Nombre en español de cada fuente separada.
fn stem_label(name: &str) -> &'static str {
    match name {
        "vocals" => "Voz",
        "accompaniment" => "Acompañamiento",
        "drums" => "Batería",
        "bass" => "Bajo",
        _ => "Otros",
    }
}

/// Trabajo de transcripción preparado con la sesión bloqueada y ejecutado sin
/// bloquearla (la interfaz y el transporte siguen respondiendo).
pub struct TranscriptionJob {
    project_id: Uuid,
    audio: AudioBuffer,
    /// Inicio del clip en la línea de tiempo, en segundos.
    offset_seconds: f64,
    source_name: String,
    source_asset: Uuid,
    source_track: Uuid,
    track_name: String,
    transcriber: Arc<accordo_ai::transcribe::Transcriber>,
}

/// Opciones de transcripción para un instrumento de destino.
/// `ignore_weak`: descarta notas con activación < 0,4 (suelen ser armónicos).
/// `instrument_range`: solo alturas dentro del registro del instrumento.
pub fn transcription_options(
    instrument_id: &str,
    ignore_weak: bool,
    instrument_range: bool,
) -> ApiResult<accordo_ai::transcribe::Options> {
    let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
        ApiError::new(
            "session.unknown_instrument",
            format!("unknown instrument {instrument_id}"),
        )
    })?;
    let mut o = accordo_ai::transcribe::Options::default();
    if ignore_weak {
        o.min_amplitude = 0.4;
    }
    if instrument_range {
        o.min_midi = def.low.max(o.min_midi);
        o.max_midi = def.high.min(o.max_midi);
    }
    Ok(o)
}

impl TranscriptionJob {
    pub fn run(
        &self,
        options: &accordo_ai::transcribe::Options,
    ) -> ApiResult<Vec<accordo_ai::transcribe::DetectedNote>> {
        Ok(self
            .transcriber
            .transcribe(&self.audio, options, &mut |_| true)?)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionResult {
    pub project: ProjectView,
    pub track_id: Option<Uuid>,
    pub note_count: usize,
}

/// Armonización sugerida: un acorde por segmento y las 7 opciones diatónicas de cada uno.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarmonyView {
    pub chords: Vec<accordo_analysis::harmony::ChordChoice>,
    pub options: Vec<Vec<accordo_analysis::harmony::ChordChoice>>,
}

/// Acorde elegido por el usuario para un segmento.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChordPick {
    pub start: u64,
    pub end: u64,
    pub degree: u8,
}

/// Aprendizaje de un patrón desde un clip, preparado con la sesión bloqueada.
pub struct LearnJob {
    audio: AudioBuffer,
    /// Inicio de cada compás analizado respecto al inicio del audio (s).
    bar_seconds: Vec<f64>,
    meter: accordo_domain::TimeSignature,
    name: String,
    genre: String,
    pattern_bars: u8,
    threshold: f32,
    source: String,
    separator: Arc<accordo_ai::separate::Separator>,
    transcriber: Arc<accordo_ai::transcribe::Transcriber>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnResult {
    pub pattern: accordo_style::RhythmPattern,
    pub report: accordo_style::learn::LearnReport,
}

impl LearnJob {
    pub fn run(&self) -> ApiResult<LearnResult> {
        use accordo_ai::separate::Mode;
        use accordo_ai::transcribe::Options;
        let stems = self
            .separator
            .separate(&self.audio, Mode::FourStems, &mut |_| true)?;
        let get = |name: &str| stems.iter().find(|s| s.name == name).map(|s| &s.audio);
        let mono = |b: &AudioBuffer| -> Vec<f32> {
            b.left
                .iter()
                .zip(&b.right)
                .map(|(l, r)| 0.5 * (l + r))
                .collect()
        };
        let sr = accordo_ai::separate::SAMPLE_RATE;
        let (drums, bass, other) = (get("drums"), get("bass"), get("other"));
        let drum_onsets = drums
            .map(|d| accordo_style::learn::drum_onsets(&mono(d), sr))
            .unwrap_or_default();
        let harmony = other
            .map(|o| accordo_style::learn::onsets(&mono(o), sr, 100.0, 8000.0))
            .unwrap_or_default();
        let notes = |b: Option<&AudioBuffer>, lo: u8, hi: u8| -> ApiResult<Vec<(f64, f64, u8)>> {
            let Some(b) = b else { return Ok(Vec::new()) };
            let opts = Options {
                min_midi: lo,
                max_midi: hi,
                min_amplitude: 0.3,
                ..Options::default()
            };
            Ok(self
                .transcriber
                .transcribe(b, &opts, &mut |_| true)?
                .into_iter()
                .map(|n| (n.start_seconds, n.end_seconds, n.midi))
                .collect())
        };
        let bass_notes = notes(bass, 28, 67)?;
        let other_notes = notes(other, 40, 96)?;
        let input = accordo_style::learn::LearnInput {
            name: &self.name,
            genre: &self.genre,
            source: Some(self.source.clone()),
            meter: self.meter,
            pattern_bars: self.pattern_bars,
            bar_seconds: &self.bar_seconds,
            drums: [&drum_onsets[0], &drum_onsets[1], &drum_onsets[2]],
            harmony: &harmony,
            bass: &bass_notes,
            other: &other_notes,
            threshold: self.threshold,
        };
        let (pattern, report) = accordo_style::learn::learn(&input);
        Ok(LearnResult { pattern, report })
    }
}

/// Resultado de añadir los borradores de ritmos a la biblioteca.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftsInstalled {
    /// Ritmos cuyo borrador se añadió.
    pub added: Vec<String>,
    /// Ritmos cuyo borrador ya estaba (quizá editado): no se toca.
    pub kept: Vec<String>,
    /// Ritmos sin borrador y por qué.
    pub without: Vec<(String, String)>,
}

/// Segundos máximos analizados al identificar un ritmo.
pub const IDENTIFY_MAX_SECONDS: f64 = 120.0;

/// Identificación del ritmo de un clip frente a las plantillas de la
/// biblioteca (separación en un hilo aparte).
pub struct IdentifyJob {
    audio: AudioBuffer,
    patterns: Vec<accordo_style::RhythmPattern>,
    source: String,
    trimmed: bool,
    separator: Arc<accordo_ai::separate::Separator>,
    transcriber: Arc<accordo_ai::transcribe::Transcriber>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentifyResult {
    #[serde(flatten)]
    pub identification: accordo_style::identify::Identification,
    pub source: String,
    /// Tonalidad con su explicación (si hubo notas suficientes).
    pub key: Option<accordo_analysis::key::KeyReport>,
    /// Rasgos de la melodía medidos (si hubo notas suficientes).
    pub melody: Option<accordo_analysis::melody::MelodyFeatures>,
    /// De dónde se tomó la melodía («voz» o «instrumentos»).
    pub melody_source: Option<String>,
}

impl IdentifyJob {
    pub fn run(&self) -> ApiResult<IdentifyResult> {
        use accordo_ai::separate::Mode;
        use accordo_style::learn::{drum_onsets, onsets};
        let stems = self
            .separator
            .separate(&self.audio, Mode::FourStems, &mut |_| true)?;
        let mono = |name: &str| -> Vec<f32> {
            stems
                .iter()
                .find(|s| s.name == name)
                .map(|s| {
                    s.audio
                        .left
                        .iter()
                        .zip(&s.audio.right)
                        .map(|(l, r)| 0.5 * (l + r))
                        .collect()
                })
                .unwrap_or_default()
        };
        let sr = accordo_ai::separate::SAMPLE_RATE;
        let drums = drum_onsets(&mono("drums"), sr);
        let bass = onsets(&mono("bass"), sr, 30.0, 400.0);
        let harmony = onsets(&mono("other"), sr, 100.0, 8000.0);
        let seconds = self.audio.duration_seconds();
        let layers = accordo_style::identify::AudioLayers {
            drums: [&drums[0], &drums[1], &drums[2]],
            bass: &bass,
            harmony: &harmony,
            seconds,
        };
        // Notas de voz, bajo y resto para la tonalidad y la melodía.
        let stem = |name: &str| stems.iter().find(|s| s.name == name).map(|s| &s.audio);
        let notes =
            |name: &str, lo: u8, hi: u8| -> ApiResult<Vec<accordo_analysis::melody::Note>> {
                let Some(b) = stem(name) else {
                    return Ok(Vec::new());
                };
                let o = accordo_ai::transcribe::Options {
                    min_midi: lo,
                    max_midi: hi,
                    min_amplitude: 0.3,
                    ..Default::default()
                };
                Ok(self
                    .transcriber
                    .transcribe(b, &o, &mut |_| true)?
                    .into_iter()
                    .map(|n| (n.start_seconds, n.end_seconds, n.midi, n.amplitude))
                    .collect())
            };
        let vocals_n = notes("vocals", 40, 96)?;
        let other_n = notes("other", 40, 100)?;
        let bass_n = notes("bass", 28, 67)?;
        let (vm, bm, om) = (mono("vocals"), mono("bass"), mono("other"));
        let harmonic: Vec<f32> = vm
            .iter()
            .zip(&bm)
            .zip(&om)
            .map(|((v, b), o)| v + b + o)
            .collect();
        let cents = accordo_analysis::tuning_cents(&harmonic, sr);
        let chroma = accordo_analysis::audio_profile_tuned(&harmonic, sr, cents);
        let mut profile = [0.0f64; 12];
        for &(st, e, m, a) in vocals_n.iter().chain(&other_n).chain(&bass_n) {
            profile[(m % 12) as usize] += (e - st) * a as f64;
        }
        let bass_t: Vec<(f64, f64, u8)> = bass_n.iter().map(|n| (n.0, n.1, n.2)).collect();
        let key = accordo_analysis::key::key_report(
            &chroma,
            cents,
            (profile.iter().sum::<f64>() > 0.0).then_some(&profile),
            accordo_analysis::key::final_bass_pc(&bass_t, 10.0),
        );
        // La melodía es la voz si se oye; si no, el instrumento líder.
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
        let voice = rms(&vm) > 0.03;
        let (mel, acc) = if voice {
            (&vocals_n, &other_n)
        } else {
            (&other_n, &vocals_n)
        };
        let melody = accordo_analysis::melody::melody_features(mel, acc);
        let mut identification = accordo_style::identify::identify_with(
            &layers,
            &self.patterns,
            &accordo_style::identify::Melodic {
                key: key.as_ref().map(|k| &k.key),
                melody: melody.as_ref(),
            },
        );
        if self.trimmed {
            identification.summary.insert(
                1,
                format!(
                    "Solo se analizaron los primeros {} s del clip.",
                    IDENTIFY_MAX_SECONDS as u32
                ),
            );
        }
        Ok(IdentifyResult {
            identification,
            source: self.source.clone(),
            melody_source: melody
                .as_ref()
                .map(|_| if voice { "voz" } else { "instrumentos" }.to_owned()),
            key,
            melody,
        })
    }
}

/// Ritmo del catálogo y sus plantillas.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenreView {
    #[serde(flatten)]
    pub genre: accordo_style::genres::Genre,
    pub family_lead: Vec<String>,
    pub family_base: Vec<String>,
    pub patterns: usize,
    pub validated: usize,
}

/// Resultado de un arreglo: el proyecto y la explicación de qué se hizo y por qué.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArrangeResult {
    pub project: ProjectView,
    pub report: Vec<String>,
}

/// Petición de arreglo automático.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoArrangeRequest {
    pub melody: Uuid,
    pub pattern: Uuid,
    pub second_voice: Option<accordo_style::arrange::VoiceInterval>,
}

fn interval_es(i: accordo_style::arrange::VoiceInterval) -> &'static str {
    use accordo_style::arrange::VoiceInterval::*;
    match i {
        ThirdBelow => "terceras por debajo",
        SixthBelow => "sextas por debajo",
        ThirdAbove => "terceras por encima",
    }
}

fn instrument_name(id: &str) -> String {
    accordo_domain::instruments::instrument(id)
        .map_or_else(|| id.to_owned(), |d| d.name_es.to_owned())
}

/// Cambio de ritmo preparado: comandos y datos para añadir más pistas.
struct RhythmPlan {
    commands: Vec<Command>,
    melody_notes: Vec<accordo_domain::NoteEvent>,
    keys: Vec<accordo_domain::KeyChange>,
    chords: Vec<accordo_analysis::harmony::ChordChoice>,
    label: String,
    next_index: usize,
}

/// Petición de cambio de ritmo desde la interfaz.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhythmRequest {
    pub melody: Uuid,
    pub sections: Vec<accordo_style::Section>,
    pub quantize: accordo_style::Quantize,
    pub keep_beat_duration: bool,
    pub chords_per_bar: u8,
    pub bass_instrument: String,
    pub harmony_instrument: String,
    pub percussion_instrument: String,
}

/// Comandos que fijan el propietario de una obra registrada en material
/// derivado (`subject`): copias bloqueadas de sus registros de composición y
/// letra y, si faltan, los créditos bloqueados de compositor o letrista.
fn owner_commands(
    project: &Project,
    from: &[RightsSubject],
    subject: RightsSubject,
    note: &str,
    pending_contributors: &mut Vec<String>,
) -> Vec<Command> {
    let mut out = Vec::new();
    for r in accordo_domain::rights::derived_owner_records(&project.rights, from, subject, note) {
        let role = if r.layer == RightsLayer::Lyrics {
            accordo_domain::Role::Lyricist
        } else {
            accordo_domain::Role::Composer
        };
        if let Some(name) = r.attribution.clone() {
            let key = format!("{role:?}:{name}");
            let exists = project
                .contributors
                .iter()
                .any(|c| c.locked && c.role == role && c.name == name);
            if !exists && !pending_contributors.contains(&key) {
                pending_contributors.push(key);
                out.push(Command::AddContributor {
                    contributor: accordo_domain::Contributor {
                        id: Uuid::new_v4(),
                        name,
                        role,
                        declared_by_user: false,
                        locked: true,
                    },
                });
            }
        }
        out.push(Command::AddRights { record: r });
    }
    out
}

/// Rejilla de cuantización de la transcripción: semicorchea.
pub const TRANSCRIPTION_GRID: u64 = accordo_domain::PPQ as u64 / 4;

/// Convierte notas detectadas (segundos) en notas del modelo: cuantiza a la
/// rejilla con el mapa de tempo, deletrea según la tonalidad vigente, reparte
/// en pentagramas y resuelve solapamientos de la misma altura.
pub fn detected_to_notes(
    project: &Project,
    part: &accordo_domain::Part,
    detected: &[accordo_ai::transcribe::DetectedNote],
    offset_seconds: f64,
) -> Vec<accordo_domain::NoteEvent> {
    let g = TRANSCRIPTION_GRID;
    let q = |s: f64| {
        let t = project.tempo.seconds_to_tick(offset_seconds + s).0;
        (t + g / 2) / g * g
    };
    let mut out: Vec<accordo_domain::NoteEvent> = Vec::new();
    let mut sorted: Vec<_> = detected.iter().collect();
    sorted.sort_by(|a, b| {
        a.start_seconds
            .total_cmp(&b.start_seconds)
            .then(a.midi.cmp(&b.midi))
    });
    for d in sorted {
        let start = q(d.start_seconds);
        let end = q(d.end_seconds).max(start + g);
        // Misma altura: la anterior termina donde empieza la nueva; si empiezan
        // juntas, se conserva la primera.
        if let Some(prev) = out
            .iter_mut()
            .rev()
            .find(|n| n.pitch.midi() == d.midi && n.start.0 + n.duration.0 > start)
        {
            if prev.start.0 >= start {
                continue;
            }
            prev.duration = Tick(start - prev.start.0);
        }
        let key = project.keys.key_at(Tick(start));
        let pitch = SpelledPitch::spell_midi(d.midi, key);
        let Ok(mut n) = accordo_domain::NoteEvent::new(Tick(start), Tick(end - start), pitch)
        else {
            continue;
        };
        n.velocity = ((d.amplitude * 127.0).round() as u8).clamp(1, 127);
        n.status = accordo_domain::NoteStatus::Automatic;
        n.confidence = Some(d.amplitude.clamp(0.0, 1.0));
        n.staff = u8::from(part.staves.len() > 1 && d.midi < 60);
        out.push(n);
    }
    out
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

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TransportView {
    /// `false` mientras no se haya abierto el dispositivo de audio.
    pub available: bool,
    pub playing: bool,
    pub position_seconds: f64,
    pub length_seconds: f64,
    pub device: Option<String>,
}

/// Notas tal como se interpretan: la dinámica vigente fija la intensidad,
/// acento y marcato la refuerzan, staccato acorta a la mitad y el calderón
/// alarga la nota.
pub fn performed_notes(
    project: &Project,
    part: &accordo_domain::Part,
    rate: u32,
) -> Vec<SynthNote> {
    performed_midi(project, part, rate)
        .into_iter()
        .map(|n| SynthNote {
            start: n.start,
            length: n.length,
            freq: accordo_audio::midi_to_freq(n.key),
            velocity: n.velocity as f32 / 127.0,
        })
        .collect()
}

/// Igual que [`performed_notes`], como notas MIDI (para el banco SoundFont).
pub fn performed_midi(
    project: &Project,
    part: &accordo_domain::Part,
    rate: u32,
) -> Vec<accordo_audio::MidiNote> {
    use accordo_domain::Articulation as A;
    let mut ordered: Vec<&accordo_domain::NoteEvent> = part.notes.iter().collect();
    ordered.sort_by_key(|n| n.start);
    let mut current: Option<accordo_domain::Dynamic> = None;
    let mut out: Vec<accordo_audio::MidiNote> = ordered
        .into_iter()
        .map(|n| {
            if n.dynamic.is_some() {
                current = n.dynamic;
            }
            let mut velocity = current.map_or(n.velocity, |d| d.velocity()) as u32;
            if n.articulations
                .iter()
                .any(|a| matches!(a, A::Accent | A::Marcato))
            {
                velocity += 16;
            }
            let mut ticks = n.duration.0 as f64;
            if n.articulations.contains(&A::Staccato) {
                ticks *= 0.5;
            }
            if n.articulations.contains(&A::Fermata) {
                ticks *= 1.5;
            }
            let start = project.tempo.tick_to_sample(n.start, rate);
            let end = project
                .tempo
                .tick_to_sample(accordo_domain::Tick(n.start.0 + ticks.round() as u64), rate);
            accordo_audio::MidiNote {
                start,
                length: end.saturating_sub(start).max(1),
                key: n.pitch.midi(),
                velocity: velocity.clamp(1, 127) as u8,
            }
        })
        .collect();
    out.sort_by_key(|n| n.start);
    out
}

/// Timbre provisional según el instrumento.
pub fn timbre_for(instrument_id: &str) -> Timbre {
    use accordo_domain::instruments::{Family, instrument};
    match instrument_id {
        "strings.guitar"
        | "strings.harp"
        | "strings.electric_bass"
        | "andean.charango"
        | "andean.requinto" => Timbre::Pluck,
        "andean.bombo" => Timbre::Percussive,
        _ => match instrument(instrument_id).map(|d| d.family) {
            Some(Family::Keyboards) => Timbre::Keys,
            Some(Family::Strings) => Timbre::Bowed,
            Some(Family::Brass) => Timbre::Brass,
            Some(Family::Percussion) => Timbre::Percussive,
            _ => Timbre::Wind,
        },
    }
}

/// Renderiza las partes con el banco SoundFont, con caché por contenido:
/// al editar una parte solo se vuelve a renderizar esa parte.
pub struct PartRenderer {
    path: Option<PathBuf>,
    bank: Option<Arc<accordo_audio::SoundFontBank>>,
    tried: bool,
    cache: HashMap<u64, Arc<AudioBuffer>>,
}

impl PartRenderer {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            bank: None,
            tried: false,
            cache: HashMap::new(),
        }
    }

    /// El banco se carga la primera vez que se necesita; si falta o no se
    /// puede leer, las partes usan el sintetizador interno.
    fn bank(&mut self) -> Option<Arc<accordo_audio::SoundFontBank>> {
        if !self.tried {
            self.tried = true;
            self.bank = self
                .path
                .as_deref()
                .and_then(|p| accordo_audio::SoundFontBank::load(p).ok())
                .map(Arc::new);
        }
        self.bank.clone()
    }

    pub fn available(&mut self) -> bool {
        self.bank().is_some()
    }

    fn render(
        &mut self,
        notes: &[accordo_audio::MidiNote],
        program: u8,
        percussion: bool,
        rate: u32,
    ) -> Option<Arc<AudioBuffer>> {
        use std::hash::{Hash, Hasher};
        let bank = self.bank()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (notes, program, percussion, rate).hash(&mut h);
        let key = h.finish();
        if let Some(b) = self.cache.get(&key) {
            return Some(b.clone());
        }
        let buffer = Arc::new(bank.render(notes, program, percussion, rate).ok()?);
        if self.cache.len() >= 64 {
            self.cache.clear();
        }
        self.cache.insert(key, buffer.clone());
        Some(buffer)
    }
}

/// Construye el grafo de mezcla a la frecuencia del motor. Los clips cuyo
/// medio falta se omiten (la interfaz ya avisa de los archivos faltantes).
/// Las partes suenan con el sintetizador interno.
pub fn build_graph(
    project: &Project,
    root: &Path,
    rate: u32,
    cache: &mut HashMap<(String, u32), Arc<AudioBuffer>>,
) -> MixGraph {
    build_graph_with(project, root, rate, cache, None)
}

/// Como [`build_graph`], con las partes renderizadas por `parts` (SoundFont)
/// cuando está disponible.
pub fn build_graph_with(
    project: &Project,
    root: &Path,
    rate: u32,
    cache: &mut HashMap<(String, u32), Arc<AudioBuffer>>,
    mut parts: Option<&mut PartRenderer>,
) -> MixGraph {
    let ratio = rate as f64 / project.sample_rate as f64;
    let convert = |frames: u64| (frames as f64 * ratio).round() as u64;
    let mut tracks = Vec::new();
    for t in &project.tracks {
        let mut clips = Vec::new();
        for c in &t.clips {
            let Some(asset) = project.assets.iter().find(|a| a.id == c.asset_id) else {
                continue;
            };
            let key = (asset.sha256.clone(), rate);
            let buffer = match cache.get(&key) {
                Some(b) => b.clone(),
                None => {
                    let native = cache
                        .iter()
                        .find(|((sha, _), _)| *sha == asset.sha256)
                        .map(|(_, b)| b.clone());
                    let native = match native {
                        Some(b) => b,
                        None => match accordo_audio::decode_file(root.join(&asset.relative_path)) {
                            Ok(b) => Arc::new(b),
                            Err(_) => continue,
                        },
                    };
                    let Ok(resampled) = accordo_audio::resample::resample(&native, rate) else {
                        continue;
                    };
                    let b = Arc::new(resampled);
                    cache.insert(key, b.clone());
                    b
                }
            };
            clips.push(MixClip {
                buffer,
                start: convert(c.start_frame),
                offset: convert(c.source_offset_frame),
                length: convert(c.length_frames),
                gain: db_to_gain(c.gain_db),
            });
        }
        let (notes, timbre) = match &t.part {
            Some(part) => {
                let def = accordo_domain::instruments::instrument(&part.instrument_id);
                let percussion = part
                    .staves
                    .first()
                    .is_some_and(|s| s.clef.sign == accordo_domain::ClefSign::Percussion);
                let rendered = parts.as_deref_mut().and_then(|r| {
                    let midi = performed_midi(project, part, rate);
                    if midi.is_empty() {
                        return None;
                    }
                    r.render(&midi, def.map_or(0, |d| d.gm_program), percussion, rate)
                });
                match rendered {
                    Some(buffer) => {
                        clips.push(MixClip {
                            length: buffer.frames() as u64,
                            buffer,
                            start: 0,
                            offset: 0,
                            gain: 1.0,
                        });
                        (Vec::new(), Timbre::Wind)
                    }
                    None => (
                        performed_notes(project, part, rate),
                        timbre_for(&part.instrument_id),
                    ),
                }
            }
            None => (Vec::new(), Timbre::Wind),
        };
        tracks.push(MixTrack {
            clips,
            notes,
            timbre,
            gain: db_to_gain(t.volume_db),
            pan: t.pan,
            mute: t.mute,
            solo: t.solo,
        });
    }
    MixGraph {
        sample_rate: rate,
        tracks,
    }
}

impl Session {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            open: None,
            data_dir,
            audio: None,
            buffers: HashMap::new(),
            peaks: HashMap::new(),
            transcriber: None,
            separator: None,
            recording: None,
            parts: PartRenderer::new(None),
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
                    clips: t
                        .clips
                        .iter()
                        .map(|c| ClipView {
                            id: c.id,
                            asset_id: c.asset_id,
                            start_frame: c.start_frame,
                            source_offset_frame: c.source_offset_frame,
                            length_frames: c.length_frames,
                            gain_db: c.gain_db,
                        })
                        .collect(),
                })
                .collect(),
            contributors: p.contributors.clone(),
            rights: p.rights.clone(),
            missing_media: o.pkg.missing_media(p),
            sample_rate: p.sample_rate,
            registered: accordo_domain::rights::project_is_registered(p),
            has_arrangement: accordo_domain::rights::project_has_arrangement(p),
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
        self.sync_audio();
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
        self.sync_audio();
        self.view()
    }

    pub fn discard_recovery(&mut self) -> ApiResult<()> {
        self.current()?.pkg.clear_recovery()?;
        Ok(())
    }

    pub fn close_project(&mut self) -> ApiResult<()> {
        self.recording = None;
        if let Some(o) = self.open.take() {
            // Cerrar sin guardar descarta también el autoguardado: la interfaz
            // pide confirmación antes de llamar aquí si hay cambios.
            o.pkg.clear_recovery()?;
        }
        if let Some(engine) = &self.audio {
            engine.stop();
            engine.set_graph(MixGraph {
                sample_rate: engine.sample_rate(),
                tracks: Vec::new(),
            });
        }
        self.buffers.clear();
        self.peaks.clear();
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
        // Reglas de derechos para lo que pide el usuario (deshacer y rehacer no pasan por aquí).
        accordo_domain::rights::check_user_command(&o.project, &command)?;
        o.history.execute(&mut o.project, command)?;
        self.sync_audio();
        self.view()
    }

    pub fn undo(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.history.undo(&mut o.project)?;
        self.sync_audio();
        self.view()
    }

    pub fn redo(&mut self) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        o.history.redo(&mut o.project)?;
        self.sync_audio();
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
        self.sync_audio();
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
                    locked: false,
                }],
                purpose,
            ));
        }
        Ok(accordo_domain::evaluate_export(&p.rights, purpose))
    }

    // ---------- Audio ----------

    /// Importa un archivo de audio como pista nueva. El material queda
    /// registrado con procedencia desconocida hasta que el usuario lo clasifique.
    pub fn import_audio(&mut self, path: &Path) -> ApiResult<ProjectView> {
        const ALLOWED: [&str; 9] = [
            "wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "mp4", "aac",
        ];
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !ALLOWED.contains(&ext.as_str()) {
            return Err(ApiError::new(
                "audio.unsupported",
                format!("unsupported audio extension: {ext}"),
            ));
        }
        // Decodificar antes de copiar: un archivo inválido nunca entra al proyecto.
        let decoded = accordo_audio::decode_file(path)?;
        let info = accordo_audio::probe_file(path)?;
        let o = self.current_mut()?;
        let mut asset = o.pkg.import_media(path)?;
        asset.sample_rate = Some(decoded.sample_rate);
        asset.channels = Some(info.channels);
        asset.frames = Some(decoded.frames() as u64);
        let project_frames = (decoded.frames() as u64 * o.project.sample_rate as u64)
            .div_ceil(decoded.sample_rate as u64);
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Audio".into());
        let mut track = Track::new_audio(name);
        track.color = (o.project.tracks.len() % 8) as u8;
        track.clips.push(Clip {
            id: Uuid::new_v4(),
            asset_id: asset.id,
            start_frame: 0,
            source_offset_frame: 0,
            length_frames: project_frames,
            gain_db: 0.0,
        });
        let rights = RightsRecord {
            id: Uuid::new_v4(),
            subject: RightsSubject::Asset(asset.id),
            layer: RightsLayer::Recording,
            status: RightsStatus::Unknown,
            attribution: None,
            source: Some(asset.original_name.clone()),
            notes: None,
            locked: false,
        };
        let index = o.project.tracks.len();
        let sha = asset.sha256.clone();
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.import_audio".into(),
                commands: vec![
                    Command::AddAsset { asset },
                    Command::AddTrack {
                        index,
                        track: Box::new(track),
                    },
                    Command::AddRights { record: rights },
                ],
            },
        )?;
        let rate = decoded.sample_rate;
        self.buffers.insert((sha, rate), Arc::new(decoded));
        self.sync_audio();
        self.view()
    }

    pub fn instrument_catalog(&self) -> Vec<InstrumentView> {
        accordo_domain::instruments::CATALOG
            .iter()
            .map(|d| InstrumentView {
                id: d.id.into(),
                name: d.name_es.into(),
                family: d.family,
                low: d.low,
                high: d.high,
                notes: d.notes_es.into(),
                staves: d.staves.len(),
                transposing: d.transposition != accordo_domain::Interval::UNISON,
                needs_validation: d.needs_validation,
            })
            .collect()
    }

    /// Añade una pista de instrumento con las claves y transposición del catálogo.
    pub fn add_instrument_track(&mut self, instrument_id: &str) -> ApiResult<ProjectView> {
        let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
            ApiError::new(
                "session.unknown_instrument",
                format!("unknown instrument {instrument_id}"),
            )
        })?;
        let o = self.current_mut()?;
        let mut track = Track::new_instrument(def.name_es, def.new_part());
        track.color = (o.project.tracks.len() % 8) as u8;
        let index = o.project.tracks.len();
        o.history.execute(
            &mut o.project,
            Command::AddTrack {
                index,
                track: Box::new(track),
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Transporta todas las partes y las tonalidades del proyecto (una sola acción).
    /// El audio no se transporta (eso es un cambio de tono del audio).
    pub fn transpose_project(
        &mut self,
        interval: accordo_domain::Interval,
    ) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        let p = &o.project;
        let first = p.keys.changes()[0].key;
        let iv = interval.respell_for_key(first);
        let mut commands = Vec::new();
        for c in p.keys.changes() {
            let key = c
                .key
                .transpose(iv)
                .or_else(|_| c.key.transpose(interval.respell_for_key(c.key)))?;
            commands.push(Command::SetKey {
                change: accordo_domain::KeyChange { key, ..*c },
            });
        }
        for t in &p.tracks {
            let Some(part) = &t.part else { continue };
            let unpitched = part
                .staves
                .iter()
                .all(|st| st.clef == accordo_domain::Clef::PERCUSSION);
            if !unpitched && !part.notes.is_empty() {
                commands.push(Command::TransposePart {
                    track: t.id,
                    interval: iv,
                });
            }
        }
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.transpose_project".into(),
                commands,
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Cambia el instrumento de una pista, opcionalmente moviendo octavas.
    pub fn change_instrument(
        &mut self,
        track: Uuid,
        instrument_id: &str,
        octaves: i8,
    ) -> ApiResult<ProjectView> {
        let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
            ApiError::new(
                "session.unknown_instrument",
                format!("unknown instrument {instrument_id}"),
            )
        })?;
        if !(-3..=3).contains(&octaves) {
            return Err(ApiError::new(
                "session.invalid_octaves",
                "octave shift out of range",
            ));
        }
        let template = def.new_part();
        let mut commands = vec![Command::SetPartInstrument {
            track,
            instrument_id: def.id.to_owned(),
            transposition: template.transposition,
            staves: template.staves,
        }];
        if octaves != 0 {
            commands.push(Command::TransposePart {
                track,
                interval: accordo_domain::Interval::new(7 * octaves, 12 * octaves),
            });
        }
        let o = self.current_mut()?;
        let current_name = o.project.track(track)?.name.clone();
        if accordo_domain::instruments::CATALOG
            .iter()
            .any(|d| d.name_es == current_name)
        {
            // El nombre automático sigue al instrumento, dentro de la misma acción.
            commands.push(Command::RenameTrack {
                id: track,
                name: def.name_es.to_owned(),
            });
        }
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.change_instrument".into(),
                commands,
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Analiza tonalidad (partes escritas y audio) y tempo (audio).
    pub fn analyze(&mut self) -> ApiResult<Vec<AnalysisSource>> {
        const MAX_SECONDS: usize = 90;
        let o = self
            .open
            .as_ref()
            .ok_or_else(|| ApiError::new("session.no_project", "no project is open"))?;
        let mut out = Vec::new();
        let pitched = o
            .project
            .tracks
            .iter()
            .filter_map(|t| t.part.as_ref())
            .filter(|p| {
                !p.staves
                    .iter()
                    .all(|st| st.clef == accordo_domain::Clef::PERCUSSION)
            })
            .flat_map(|p| &p.notes);
        let profile = accordo_analysis::notes_profile(pitched);
        if profile.iter().sum::<f64>() > 0.0 {
            out.push(AnalysisSource {
                track_id: None,
                name: String::new(),
                keys: accordo_analysis::estimate_key(&profile)
                    .into_iter()
                    .take(3)
                    .collect(),
                tempos: Vec::new(),
                seconds: 0.0,
            });
        }
        let root = o.pkg.root().to_path_buf();
        let audio: Vec<(Uuid, String, accordo_domain::AssetRef)> = o
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .filter_map(|t| {
                let clip = t.clips.first()?;
                let asset = o.project.assets.iter().find(|a| a.id == clip.asset_id)?;
                Some((t.id, t.name.clone(), asset.clone()))
            })
            .collect();
        for (track_id, name, asset) in audio {
            let cached = self
                .buffers
                .iter()
                .find(|((sha, rate), _)| *sha == asset.sha256 && Some(*rate) == asset.sample_rate)
                .map(|(_, b)| b.clone());
            let buffer = match cached {
                Some(b) => b,
                None => match accordo_audio::decode_file(root.join(&asset.relative_path)) {
                    Ok(b) => Arc::new(b),
                    Err(_) => continue,
                },
            };
            let n = buffer
                .frames()
                .min(MAX_SECONDS * buffer.sample_rate as usize);
            let mono: Vec<f32> = buffer.left[..n]
                .iter()
                .zip(&buffer.right[..n])
                .map(|(l, r)| (l + r) * 0.5)
                .collect();
            out.push(AnalysisSource {
                track_id: Some(track_id),
                name,
                keys: accordo_analysis::estimate_key(&accordo_analysis::audio_profile(
                    &mono,
                    buffer.sample_rate,
                ))
                .into_iter()
                .take(3)
                .collect(),
                tempos: accordo_analysis::estimate_tempo(&mono, buffer.sample_rate),
                seconds: n as f64 / buffer.sample_rate as f64,
            });
        }
        Ok(out)
    }

    /// Partitura de una pista de instrumento.
    /// Sugiere acordes (algorítmicamente) para la melodía de una parte.
    pub fn suggest_chords(&self, track_id: Uuid, per_bar: u8) -> ApiResult<HarmonyView> {
        let o = self.current()?;
        let track = o.project.track(track_id)?;
        let part = track
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(track_id))?;
        let p = &o.project;
        let chords = accordo_analysis::harmony::harmonize(part, &p.keys, &p.meter, per_bar);
        let options = chords
            .iter()
            .map(|c| {
                let key = p.keys.key_at(c.start);
                (0..7)
                    .map(|d| accordo_analysis::harmony::chord_choice(key, d, c.start, c.end))
                    .collect()
            })
            .collect();
        Ok(HarmonyView { chords, options })
    }

    /// Crea una pista de acompañamiento con los acordes elegidos (una acción deshacible).
    pub fn apply_accompaniment(
        &mut self,
        melody: Uuid,
        chords: &[ChordPick],
        instrument_id: &str,
        style: accordo_analysis::harmony::Style,
    ) -> ApiResult<ProjectView> {
        let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
            ApiError::new(
                "session.unknown_instrument",
                format!("unknown instrument {instrument_id}"),
            )
        })?;
        if chords.is_empty() || chords.iter().any(|c| c.degree > 6 || c.end <= c.start) {
            return Err(ApiError::new("harmony.invalid", "invalid chord list"));
        }
        let o = self.current_mut()?;
        let melody_name = o.project.track(melody)?.name.clone();
        let p = &o.project;
        let choices: Vec<_> = chords
            .iter()
            .map(|c| {
                accordo_analysis::harmony::chord_choice(
                    p.keys.key_at(Tick(c.start)),
                    c.degree,
                    Tick(c.start),
                    Tick(c.end),
                )
            })
            .collect();
        let mut part = def.new_part();
        let notes = accordo_analysis::harmony::accompaniment(
            &choices,
            &p.keys,
            &p.meter,
            style,
            def.low,
            def.high,
            part.staves.len() > 1,
        );
        for n in notes {
            part.insert_note(n);
        }
        let mut track = Track::new_instrument(format!("Acompañamiento ({})", def.name_es), part);
        track.color = (p.tracks.len() % 8) as u8;
        let track_id = track.id;
        let index = p.tracks.len();
        let owners = owner_commands(
            p,
            &[RightsSubject::Track(melody), RightsSubject::Project],
            RightsSubject::Track(track_id),
            "Acompañamiento de una obra registrada: el propietario de la obra no se puede cambiar",
            &mut Vec::new(),
        );
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.accompaniment".into(),
                commands: owners.into_iter().chain([
                    Command::AddTrack {
                        index,
                        track: Box::new(track),
                    },
                    Command::AddRights {
                        record: RightsRecord {
                            id: Uuid::new_v4(),
                            subject: RightsSubject::Track(track_id),
                            layer: RightsLayer::Arrangement,
                            status: RightsStatus::Original,
                            attribution: None,
                            source: None,
                            notes: Some(format!(
                                "Acompañamiento generado algorítmicamente por ACCORDO a partir de «{melody_name}»; la melodía conserva sus propios derechos"
                            )), locked: false,
                        },
                    },
                ]).collect(),
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Catálogo de ritmos con cuántas plantillas tiene cada uno.
    pub fn list_genres(&self) -> Vec<GenreView> {
        let patterns = self.list_patterns();
        accordo_style::genres::GENRES
            .iter()
            .map(|g| {
                let mine: Vec<_> = patterns
                    .iter()
                    .filter(|p| p.genre_id.as_deref() == Some(g.id))
                    .collect();
                let (lead, base) = accordo_style::genres::family_instruments(g.family);
                GenreView {
                    genre: g.clone(),
                    family_lead: lead.iter().map(|s| s.to_string()).collect(),
                    family_base: base.iter().map(|s| s.to_string()).collect(),
                    patterns: mine.len(),
                    validated: mine.iter().filter(|p| p.validated).count(),
                }
            })
            .collect()
    }

    fn patterns_dir(&self) -> PathBuf {
        self.data_dir.join("patterns")
    }

    /// Plantillas de ritmo guardadas (por género y nombre).
    pub fn list_patterns(&self) -> Vec<accordo_style::RhythmPattern> {
        let mut out: Vec<accordo_style::RhythmPattern> = fs::read_dir(self.patterns_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<accordo_style::RhythmPattern>(&b).ok())
            .filter(|p| !accordo_style::drafts::RETIRED.contains(&p.id))
            .map(|mut p| {
                p.forget_unknown_genre();
                p
            })
            .filter(|p| p.validate().is_ok())
            .collect();
        out.sort_by(|a, b| {
            (a.genre.to_lowercase(), a.name.to_lowercase())
                .cmp(&(b.genre.to_lowercase(), b.name.to_lowercase()))
        });
        out
    }

    /// Guarda (o reemplaza) una plantilla de ritmo.
    pub fn save_pattern(&self, pattern: &accordo_style::RhythmPattern) -> ApiResult<()> {
        pattern.validate()?;
        let dir = self.patterns_dir();
        fs::create_dir_all(&dir).map_err(StoreError::from)?;
        let path = dir.join(format!("{}.json", pattern.id));
        let tmp = dir.join(format!("{}.json.tmp", pattern.id));
        let json = serde_json::to_vec_pretty(pattern)
            .map_err(|e| ApiError::new("style.invalid_pattern", e.to_string()))?;
        fs::write(&tmp, json).map_err(StoreError::from)?;
        fs::rename(&tmp, &path).map_err(StoreError::from)?;
        Ok(())
    }

    /// Añade a la biblioteca los borradores (sin validar) de los ritmos del
    /// catálogo. Un borrador que ya está, aunque se haya editado, se conserva.
    pub fn install_drafts(&self) -> ApiResult<DraftsInstalled> {
        // Los borradores escritos a mano (sustituidos por las plantillas
        // aprendidas de grabaciones) y los de ritmos quitados se borran.
        for id in accordo_style::drafts::RETIRED {
            self.delete_pattern(*id)?;
        }
        let existing: Vec<Uuid> = self.list_patterns().iter().map(|p| p.id).collect();
        let mut out = DraftsInstalled {
            added: Vec::new(),
            kept: Vec::new(),
            without: Vec::new(),
        };
        for p in accordo_style::drafts::references() {
            if existing.contains(&p.id) {
                out.kept.push(p.genre.clone());
            } else {
                self.save_pattern(p)?;
                out.added.push(p.genre.clone());
            }
        }
        for (id, reason) in accordo_style::drafts::without_reference() {
            let name = accordo_style::genres::genre(id).map_or(id, |g| g.name);
            out.without.push((name.to_owned(), reason.to_owned()));
        }
        Ok(out)
    }

    pub fn delete_pattern(&self, id: Uuid) -> ApiResult<()> {
        let path = self.patterns_dir().join(format!("{id}.json"));
        if path.exists() {
            fs::remove_file(path).map_err(StoreError::from)?;
        }
        Ok(())
    }

    /// Importa una plantilla (.json). Si ya existe una con el mismo id, se
    /// guarda como copia con un id nuevo.
    pub fn import_pattern(&self, path: &Path) -> ApiResult<accordo_style::RhythmPattern> {
        let bytes = fs::read(path).map_err(StoreError::from)?;
        if bytes.len() > 1024 * 1024 {
            return Err(ApiError::new(
                "style.invalid_pattern",
                "file larger than 1 MB",
            ));
        }
        let mut p: accordo_style::RhythmPattern = serde_json::from_slice(&bytes)
            .map_err(|e| ApiError::new("style.invalid_pattern", e.to_string()))?;
        p.forget_unknown_genre();
        if self.list_patterns().iter().any(|q| q.id == p.id) {
            p.id = Uuid::new_v4();
        }
        self.save_pattern(&p)?;
        Ok(p)
    }

    pub fn export_pattern(&self, id: Uuid, path: &Path) -> ApiResult<()> {
        let p = self
            .list_patterns()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(accordo_style::StyleError::PatternNotFound(id))?;
        let json = serde_json::to_vec_pretty(&p)
            .map_err(|e| ApiError::new("style.invalid_pattern", e.to_string()))?;
        fs::write(path, json).map_err(StoreError::from)?;
        Ok(())
    }

    /// Prepara el aprendizaje de un patrón desde un clip: se analizan los
    /// compases completos que caen dentro del clip según el tempo y el compás
    /// del proyecto (el clip debe estar colocado con su primer tiempo fuerte
    /// en una barra).
    pub fn prepare_learning(
        &mut self,
        track: Uuid,
        clip: Uuid,
        name: &str,
        genre: &str,
        pattern_bars: u8,
        threshold: f32,
    ) -> ApiResult<LearnJob> {
        let (c, asset, audio, _) = self.clip_segment(track, clip)?;
        let o = self.current()?;
        let p = &o.project;
        let clip_start = c.start_frame as f64 / p.sample_rate as f64;
        let clip_len = audio.frames() as f64 / audio.sample_rate as f64;
        let mut bars = Vec::new();
        let mut meter = None;
        for b in 0..10_000u32 {
            let s = p.tempo.tick_to_seconds(p.meter.bar_start(b)) - clip_start;
            let e = p.tempo.tick_to_seconds(p.meter.bar_start(b + 1)) - clip_start;
            if e > clip_len + 1e-6 || bars.len() > 64 {
                break;
            }
            if s < -1e-6 {
                continue;
            }
            let sig = p.meter.signature_at_bar(b);
            if *meter.get_or_insert(sig) != sig {
                break;
            }
            if bars.is_empty() {
                bars.push(s.max(0.0));
            }
            bars.push(e);
        }
        if bars.len() < 3 {
            return Err(ApiError::new(
                "style.too_short",
                "the clip must contain at least two whole bars",
            ));
        }
        let separator = match &self.separator {
            Some(s) => s.clone(),
            None => {
                let s = Arc::new(accordo_ai::separate::Separator::new()?);
                self.separator = Some(s.clone());
                s
            }
        };
        let transcriber = match &self.transcriber {
            Some(t) => t.clone(),
            None => {
                let t = Arc::new(accordo_ai::transcribe::Transcriber::new()?);
                self.transcriber = Some(t.clone());
                t
            }
        };
        Ok(LearnJob {
            audio,
            bar_seconds: bars,
            meter: meter.expect("at least one bar"),
            name: name.trim().chars().take(80).collect(),
            genre: genre.trim().chars().take(80).collect(),
            pattern_bars: pattern_bars.clamp(1, 4),
            threshold: threshold.clamp(0.2, 1.0),
            source: asset.original_name,
            separator,
            transcriber,
        })
    }

    /// Prepara la identificación del ritmo de un clip con las plantillas guardadas.
    pub fn prepare_identification(&mut self, track: Uuid, clip: Uuid) -> ApiResult<IdentifyJob> {
        let patterns = self.list_patterns();
        if patterns.is_empty() {
            return Err(ApiError::new(
                "style.no_patterns",
                "there are no rhythm patterns to compare with",
            ));
        }
        let (_, asset, mut audio, _) = self.clip_segment(track, clip)?;
        if audio.duration_seconds() < 4.0 {
            return Err(ApiError::new(
                "style.too_short",
                "the clip must last at least 4 seconds",
            ));
        }
        let max = (IDENTIFY_MAX_SECONDS * audio.sample_rate as f64) as usize;
        let trimmed = audio.frames() > max;
        audio.left.truncate(max);
        audio.right.truncate(max);
        let separator = match &self.separator {
            Some(s) => s.clone(),
            None => {
                let s = Arc::new(accordo_ai::separate::Separator::new()?);
                self.separator = Some(s.clone());
                s
            }
        };
        let transcriber = match &self.transcriber {
            Some(t) => t.clone(),
            None => {
                let t = Arc::new(accordo_ai::transcribe::Transcriber::new()?);
                self.transcriber = Some(t.clone());
                t
            }
        };
        Ok(IdentifyJob {
            audio,
            patterns,
            source: asset.original_name,
            trimmed,
            separator,
            transcriber,
        })
    }

    /// Cambia el ritmo de la canción según las secciones (una sola acción):
    /// nuevo mapa de compases, tempo y tonalidades, la melodía reacomodada en
    /// una pista nueva, las pistas de bajo, acorde y percusión, y las pistas
    /// de instrumento anteriores silenciadas (quedan en la línea de tiempo
    /// anterior). El audio no se modifica.
    pub fn convert_rhythm(&mut self, req: &RhythmRequest) -> ApiResult<ProjectView> {
        let plan = self.rhythm_plan(req, None)?;
        let o = self.current_mut()?;
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.change_rhythm".into(),
                commands: plan.commands,
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Comandos del cambio de ritmo (sin ejecutarlos). `melody_instrument`
    /// cambia el instrumento de la melodía nueva.
    fn rhythm_plan(
        &self,
        req: &RhythmRequest,
        melody_instrument: Option<&str>,
    ) -> ApiResult<RhythmPlan> {
        use accordo_domain::instruments::instrument;
        let patterns = self.list_patterns();
        let def = |id: &str| {
            instrument(id).ok_or_else(|| {
                ApiError::new(
                    "session.unknown_instrument",
                    format!("unknown instrument {id}"),
                )
            })
        };
        let (bass_def, harm_def, perc_def) = (
            def(&req.bass_instrument)?,
            def(&req.harmony_instrument)?,
            def(&req.percussion_instrument)?,
        );
        let o = self.current()?;
        let p = &o.project;
        let melody_track = p.track(req.melody)?;
        let melody = melody_track
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(req.melody))?;
        let harm_lo = harm_def.low.max(48);
        let options = accordo_style::ConvertOptions {
            quantize: req.quantize,
            keep_beat_duration: req.keep_beat_duration,
            chords_per_bar: req.chords_per_bar,
            bass_range: (bass_def.low, bass_def.high.min(bass_def.low + 27)),
            harmony_range: (harm_lo, harm_def.high.min(harm_lo + 28)),
        };
        let conv = accordo_style::convert(p, melody, &req.sections, &patterns, &options)?;
        let names: Vec<String> = req
            .sections
            .iter()
            .flat_map(|s| [s.bass, s.harmony, s.percussion])
            .flatten()
            .filter_map(|id| patterns.iter().find(|p| p.id == id))
            .map(|p| p.genre.clone())
            .fold(Vec::new(), |mut v, g| {
                if !v.contains(&g) {
                    v.push(g);
                }
                v
            });
        let label = names.join(" + ");
        let mut commands = Vec::new();
        for c in p.meter.changes().iter().filter(|c| c.bar != 0) {
            commands.push(Command::RemoveMeter { bar: c.bar });
        }
        for &(bar, signature) in &conv.meter {
            commands.push(Command::SetMeter { bar, signature });
        }
        for c in p.tempo.changes().iter().filter(|c| c.at.0 != 0) {
            commands.push(Command::RemoveTempo { at: c.at });
        }
        for &(at, bpm) in &conv.tempo {
            commands.push(Command::SetTempo { at, bpm });
        }
        for c in p.keys.changes().iter().filter(|c| c.at.0 != 0) {
            commands.push(Command::RemoveKey { at: c.at });
        }
        for k in &conv.keys {
            commands.push(Command::SetKey { change: *k });
        }
        for t in p.tracks.iter().filter(|t| t.part.is_some() && !t.mute) {
            commands.push(Command::SetTrackMix {
                id: t.id,
                mix: accordo_domain::TrackMix {
                    volume_db: t.volume_db,
                    pan: t.pan,
                    mute: true,
                    solo: t.solo,
                },
            });
        }
        let mut index = p.tracks.len();
        let mut new_tracks = Vec::new();
        let melody_notes = conv.melody.clone();
        let mut melody_part = match melody_instrument {
            Some(id) => def(id)?.new_part(),
            None => melody.clone(),
        };
        melody_part.notes.clear();
        let two = melody_part.staves.len() > 1;
        for mut n in conv.melody {
            n.staff = if two {
                u8::from(n.pitch.midi() < 60)
            } else {
                0
            };
            melody_part.insert_note(n);
        }
        new_tracks.push(Track::new_instrument(
            format!("{} ({label})", melody_track.name),
            melody_part,
        ));
        for (notes, d, name) in [
            (conv.bass, bass_def, "Bajo"),
            (conv.harmony, harm_def, "Acordes"),
            (conv.percussion, perc_def, "Percusión"),
        ] {
            if notes.is_empty() {
                continue;
            }
            let mut part = d.new_part();
            let two_staves = part.staves.len() > 1;
            for mut n in notes {
                n.staff = u8::from(two_staves && n.pitch.midi() < 60);
                part.insert_note(n);
            }
            new_tracks.push(Track::new_instrument(
                format!("{name} — {} ({label})", d.name_es),
                part,
            ));
        }
        let mut pending = Vec::new();
        for mut t in new_tracks {
            t.color = (index % 8) as u8;
            let id = t.id;
            commands.push(Command::AddTrack {
                index,
                track: Box::new(t),
            });
            commands.extend(owner_commands(
                p,
                &[RightsSubject::Track(req.melody), RightsSubject::Project],
                RightsSubject::Track(id),
                "Cambio de ritmo de una obra registrada: el propietario de la obra no se puede cambiar",
                &mut pending,
            ));
            commands.push(Command::AddRights {
                record: RightsRecord {
                    id: Uuid::new_v4(),
                    subject: RightsSubject::Track(id),
                    layer: RightsLayer::Arrangement,
                    status: RightsStatus::Original,
                    attribution: None,
                    source: None,
                    notes: Some(format!(
                        "Cambio de ritmo ({label}) generado por ACCORDO; la obra original conserva sus derechos"
                    )), locked: false,
                },
            });
            index += 1;
        }
        Ok(RhythmPlan {
            commands,
            melody_notes,
            keys: conv.keys,
            chords: conv.chords,
            label,
            next_index: index,
        })
    }

    /// Pista de segunda voz para la melodía de `track` (una acción deshacible).
    pub fn second_voice(
        &mut self,
        track: Uuid,
        interval: accordo_style::arrange::VoiceInterval,
        instrument_id: &str,
    ) -> ApiResult<ArrangeResult> {
        let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
            ApiError::new(
                "session.unknown_instrument",
                format!("unknown instrument {instrument_id}"),
            )
        })?;
        let o = self.current_mut()?;
        let p = &o.project;
        let source = p.track(track)?;
        let part = source
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(track))?;
        let chords = accordo_analysis::harmony::harmonize(part, &p.keys, &p.meter, 1);
        let (notes, r) = accordo_style::arrange::second_voice(
            &part.notes,
            &p.keys,
            &chords,
            interval,
            (def.low, def.high),
        );
        if notes.is_empty() {
            return Err(ApiError::new(
                "arrange.empty",
                "no second voice fits the instrument range",
            ));
        }
        let mut new_part = def.new_part();
        let two = new_part.staves.len() > 1;
        for mut n in notes {
            n.staff = u8::from(two && n.pitch.midi() < 60);
            new_part.insert_note(n);
        }
        let mut t = Track::new_instrument(
            format!("Segunda voz — {} ({})", def.name_es, interval_es(interval)),
            new_part,
        );
        t.color = (p.tracks.len() % 8) as u8;
        let id = t.id;
        let mut commands = vec![
            Command::AddTrack {
                index: p.tracks.len(),
                track: Box::new(t),
            },
            Command::AddRights {
                record: RightsRecord {
                    id: Uuid::new_v4(),
                    subject: RightsSubject::Track(id),
                    layer: RightsLayer::Arrangement,
                    status: RightsStatus::Original,
                    attribution: None,
                    source: None,
                    notes: Some(format!(
                        "Segunda voz en {} generada por ACCORDO a partir de «{}»",
                        interval_es(interval),
                        source.name
                    )),
                    locked: false,
                },
            },
        ];
        commands.extend(owner_commands(
            p,
            &[RightsSubject::Track(track), RightsSubject::Project],
            RightsSubject::Track(id),
            "Segunda voz de una obra registrada: el propietario de la obra no se puede cambiar",
            &mut Vec::new(),
        ));
        let report = vec![
            format!(
                "Segunda voz en {} para «{}», tocada por {}.",
                interval_es(interval),
                source.name,
                def.name_es
            ),
            format!(
                "{} notas en el intervalo pedido; {} cambiadas a otra nota del acorde (en notas largas o al empezar un acorde, cuando la nota no pertenecía al acorde: primero la sexta, luego la cuarta o la quinta); {} sin segunda voz por quedar fuera del registro del instrumento o cruzar la melodía.",
                r.parallel, r.adjusted, r.skipped
            ),
            "Los acordes se calcularon de la melodía (uno por compás). Las notas se mueven por la escala de la tonalidad vigente, como en los dúos de requinto o de voces.".to_owned(),
        ];
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.second_voice".into(),
                commands,
            },
        )?;
        self.sync_audio();
        Ok(ArrangeResult {
            project: self.view()?,
            report,
        })
    }

    /// Arreglo automático con una plantilla de ritmo: la instrumentación sale
    /// de la ficha del ritmo en el catálogo (descripción de la persona
    /// usuaria); devuelve la explicación de cada decisión.
    pub fn auto_arrange(&mut self, req: &AutoArrangeRequest) -> ApiResult<ArrangeResult> {
        use accordo_domain::instruments::{Family, instrument};
        let pattern = self
            .list_patterns()
            .into_iter()
            .find(|p| p.id == req.pattern)
            .ok_or(accordo_style::StyleError::PatternNotFound(req.pattern))?;
        let genre = pattern
            .genre_id
            .as_deref()
            .and_then(accordo_style::genres::genre);
        let o = self.current()?;
        let p = &o.project;
        let source = p.track(req.melody)?;
        let part = source
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(req.melody))?;
        let mut report = Vec::new();
        let rhythm_name = genre.map_or(pattern.genre.clone(), |g| g.name.to_owned());
        report.push(format!(
            "Ritmo: {rhythm_name}, con la plantilla «{}» ({}/{}, {} compás(es)){}.",
            pattern.name,
            pattern.meter.numerator,
            pattern.meter.denominator,
            pattern.bars,
            if pattern.validated {
                ", revisada por un músico"
            } else {
                ". Atención: la plantilla no está validada por un músico"
            }
        ));
        // Instrumentación: de la ficha del ritmo o, si no hay ficha, una general.
        let (lead, base): (Vec<&str>, Vec<&str>) = match genre {
            Some(g) => {
                report.push(format!(
                    "Instrumentos tomados de tu descripción de «{}»: melodía en {}; base en {}.",
                    g.name,
                    g.lead
                        .iter()
                        .map(|i| instrument_name(i))
                        .collect::<Vec<_>>()
                        .join(", "),
                    g.base
                        .iter()
                        .map(|i| instrument_name(i))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                (g.lead.to_vec(), g.base.to_vec())
            }
            None => {
                report.push("La plantilla no está asociada a un ritmo del catálogo: se usa guitarra, bajo eléctrico y batería.".to_owned());
                (
                    Vec::new(),
                    vec![
                        "strings.guitar",
                        "strings.electric_bass",
                        "percussion.drums",
                    ],
                )
            }
        };
        let in_range = |id: &str| {
            instrument(id).is_some_and(|d| {
                let ok = part
                    .notes
                    .iter()
                    .filter(|n| d.in_range(n.pitch.midi()))
                    .count();
                ok * 10 >= part.notes.len() * 9
            })
        };
        let melody_inst = lead.iter().copied().find(|id| in_range(id));
        match melody_inst {
            Some(id) => report.push(format!(
                "La melodía la toca {} (primer instrumento líder del ritmo en cuyo registro cabe al menos el 90 % de las notas).",
                instrument_name(id)
            )),
            None if !lead.is_empty() => report.push(format!(
                "La melodía no cabe en el registro de {}: se conserva en {}.",
                lead.iter().map(|i| instrument_name(i)).collect::<Vec<_>>().join(" ni "),
                part.instrument_id
            )),
            None => {}
        }
        const HARMONY: [&str; 8] = [
            "strings.guitar",
            "traditional.tiple",
            "keys.piano",
            "keys.accordion",
            "keys.synth_pad",
            "strings.electric_guitar",
            "traditional.marimba_chonta",
            "traditional.bandola",
        ];
        const BASS: [&str; 4] = [
            "strings.electric_bass",
            "brass.tuba",
            "traditional.bombardino",
            "strings.contrabass",
        ];
        let harmony = base
            .iter()
            .copied()
            .find(|id| HARMONY.contains(id))
            .or_else(|| lead.iter().copied().find(|id| HARMONY.contains(id)))
            .unwrap_or("strings.guitar");
        let bass = base.iter().copied().find(|id| BASS.contains(id));
        let percussion_named = base.iter().copied().find(|id| {
            instrument(id).is_some_and(|d| {
                d.family == Family::Percussion
                    || d.staves
                        .first()
                        .is_some_and(|c| c.sign == accordo_domain::ClefSign::Percussion)
            })
        });
        let percussion = percussion_named.unwrap_or("percussion.drums");
        report.push(format!("Acordes en {}.", instrument_name(harmony)));
        match bass {
            Some(b) => report.push(format!("Bajo en {}.", instrument_name(b))),
            None => report.push(format!(
                "Tu descripción no menciona un instrumento de bajo: los bajos (bordones) los toca {} en su registro grave.",
                instrument_name(harmony)
            )),
        }
        match (pattern.percussion.is_empty(), percussion_named) {
            (true, _) => report.push("Sin percusión: la plantilla no tiene golpes de percusión.".to_owned()),
            (false, Some(id)) => report.push(format!(
                "Percusión en {} con los golpes de la plantilla.",
                instrument_name(id)
            )),
            (false, None) => report.push(
                "Tu descripción del ritmo no menciona percusión, pero la plantilla sí tiene golpes: se escriben en batería. Quítala si no corresponde.".to_owned(),
            ),
        }
        let bars = {
            let end = part
                .notes
                .iter()
                .map(|n| n.start.0 + n.duration.0)
                .max()
                .unwrap_or(0);
            let mut b = 0u32;
            while p.meter.bar_start(b).0 < end {
                b += 1;
            }
            b.max(1)
        };
        let old = p.meter.signature_at_bar(0);
        if old != pattern.meter {
            report.push(format!(
                "Compás: de {}/{} a {}/{}; la melodía se reacomodó {} y el pulso dura lo mismo.",
                old.numerator,
                old.denominator,
                pattern.meter.numerator,
                pattern.meter.denominator,
                if accordo_style::is_compound(old) == accordo_style::is_compound(pattern.meter)
                    || old.bar_ticks() / old.beat_ticks()
                        == pattern.meter.bar_ticks() / pattern.meter.beat_ticks()
                {
                    "pulso a pulso"
                } else {
                    "compás a compás (cambia el número de pulsos)"
                }
            ));
        }
        let rreq = RhythmRequest {
            melody: req.melody,
            sections: vec![accordo_style::Section {
                start_bar: 0,
                end_bar: bars,
                bass: Some(pattern.id),
                harmony: Some(pattern.id),
                percussion: Some(pattern.id),
            }],
            quantize: accordo_style::Quantize::Exact,
            keep_beat_duration: true,
            chords_per_bar: 1,
            bass_instrument: bass.unwrap_or(harmony).to_owned(),
            harmony_instrument: harmony.to_owned(),
            percussion_instrument: percussion.to_owned(),
        };
        let mut plan = self.rhythm_plan(&rreq, melody_inst)?;
        let romans: Vec<String> = plan
            .chords
            .iter()
            .take(8)
            .map(|c| c.roman.clone())
            .collect();
        report.push(format!(
            "Acordes calculados de la melodía, uno por compás: {}{}.",
            romans.join(" – "),
            if plan.chords.len() > 8 { " …" } else { "" }
        ));
        if let Some(interval) = req.second_voice {
            let o = self.current()?;
            let p = &o.project;
            let voice_inst = lead
                .get(1)
                .copied()
                .filter(|id| instrument(id).is_some())
                .or(melody_inst)
                .unwrap_or(part.instrument_id.as_str())
                .to_owned();
            let d = instrument(&voice_inst).expect("instrumento del catálogo");
            let keys = accordo_domain::KeyMap::from_changes(plan.keys.clone())?;
            let (notes, r) = accordo_style::arrange::second_voice(
                &plan.melody_notes,
                &keys,
                &plan.chords,
                interval,
                (d.low, d.high),
            );
            if !notes.is_empty() {
                let mut vp = d.new_part();
                let two = vp.staves.len() > 1;
                for mut n in notes {
                    n.staff = u8::from(two && n.pitch.midi() < 60);
                    vp.insert_note(n);
                }
                let mut t = Track::new_instrument(
                    format!("Segunda voz — {} ({})", d.name_es, plan.label),
                    vp,
                );
                t.color = (plan.next_index % 8) as u8;
                let id = t.id;
                plan.commands.push(Command::AddTrack {
                    index: plan.next_index,
                    track: Box::new(t),
                });
                plan.commands.push(Command::AddRights {
                    record: RightsRecord {
                        id: Uuid::new_v4(),
                        subject: RightsSubject::Track(id),
                        layer: RightsLayer::Arrangement,
                        status: RightsStatus::Original,
                        attribution: None,
                        source: None,
                        notes: Some(format!(
                            "Segunda voz en {} del arreglo automático ({})",
                            interval_es(interval),
                            plan.label
                        )),
                        locked: false,
                    },
                });
                plan.commands.extend(owner_commands(
                    p,
                    &[RightsSubject::Track(req.melody), RightsSubject::Project],
                    RightsSubject::Track(id),
                    "Arreglo de una obra registrada: el propietario de la obra no se puede cambiar",
                    // Créditos de propietario que el plan ya añade.
                    &mut plan
                        .commands
                        .iter()
                        .filter_map(|c| match c {
                            Command::AddContributor { contributor } if contributor.locked => {
                                Some(format!("{:?}:{}", contributor.role, contributor.name))
                            }
                            _ => None,
                        })
                        .collect(),
                ));
                report.push(format!(
                    "Segunda voz en {} tocada por {}: {} notas en el intervalo, {} ajustadas al acorde, {} sin segunda voz.",
                    interval_es(interval),
                    d.name_es,
                    r.parallel,
                    r.adjusted,
                    r.skipped
                ));
            }
        }
        if accordo_domain::rights::project_is_registered(p) {
            report.push("Es una obra registrada: el propietario se mantiene fijo en todas las pistas nuevas; puedes acreditarte como arreglista.".to_owned());
        }
        report.push("Las pistas anteriores quedan silenciadas (no se borran) y todo se deshace con un solo Deshacer.".to_owned());
        let o = self.current_mut()?;
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.auto_arrange".into(),
                commands: plan.commands,
            },
        )?;
        self.sync_audio();
        Ok(ArrangeResult {
            project: self.view()?,
            report,
        })
    }

    /// Informe de estudio (módulo Aprender) de una parte.
    pub fn practice_report(
        &self,
        track_id: Uuid,
    ) -> ApiResult<accordo_analysis::practice::PracticeReport> {
        let o = self.current()?;
        let track = o.project.track(track_id)?;
        let part = track
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(track_id))?;
        Ok(accordo_analysis::practice::practice_report(
            part,
            &o.project.tempo,
            &o.project.meter,
        ))
    }

    pub fn score_view(&self, track_id: Uuid) -> ApiResult<ScoreView> {
        let o = self.current()?;
        let track = o.project.track(track_id)?;
        let part = track
            .part
            .as_ref()
            .ok_or(DomainError::TrackHasNoPart(track_id))?;
        let render = accordo_notation::render_track(&o.project, track)
            .ok_or(DomainError::TrackHasNoPart(track_id))?;
        let def = accordo_domain::instruments::instrument(&part.instrument_id);
        Ok(ScoreView {
            track_id,
            instrument_id: part.instrument_id.clone(),
            mei: render.mei,
            measure_bounds: render.measure_bounds,
            ppq: accordo_domain::PPQ,
            staves: part.staves.len(),
            low: def.map(|d| d.low),
            high: def.map(|d| d.high),
            transposition: part.transposition,
            written_key_fifths: {
                let key = o.project.keys.key_at(accordo_domain::Tick(0));
                let iv = part.transposition.inverse().respell_for_key(key);
                key.transpose(iv).map_or(key.fifths, |k| k.fifths)
            },
            notes: part.notes.clone(),
        })
    }

    /// Importa un MIDI como pistas nuevas (una sola acción deshacible).
    /// Reemplaza tempo, compases y tonalidad por los del archivo.
    pub fn import_midi(&mut self, path: &Path) -> ApiResult<ProjectView> {
        self.import_score(path)
    }

    /// Importa MIDI (.mid/.midi) o MusicXML (.musicxml/.xml/.mxl) según la extensión.
    pub fn import_score(&mut self, path: &Path) -> ApiResult<ProjectView> {
        let bytes = fs::read(path).map_err(StoreError::from)?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(ApiError::new("interop.too_large", "file larger than 32 MB"));
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let (imported, label) = match ext.as_str() {
            "mid" | "midi" => (accordo_interop::import_midi(&bytes)?, "cmd.import_midi"),
            "musicxml" | "xml" | "mxl" => (
                accordo_interop::musicxml::import_musicxml(&bytes)?,
                "cmd.import_musicxml",
            ),
            _ => {
                return Err(ApiError::new(
                    "interop.unsupported",
                    format!("unsupported extension {ext}"),
                ));
            }
        };
        let source = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let o = self.current_mut()?;
        let p = &o.project;
        let mut commands = Vec::new();
        for c in p.tempo.changes().iter().filter(|c| c.at.0 != 0) {
            commands.push(Command::RemoveTempo { at: c.at });
        }
        for c in p.meter.changes().iter().filter(|c| c.bar != 0) {
            commands.push(Command::RemoveMeter { bar: c.bar });
        }
        for c in p.keys.changes().iter().filter(|c| c.at.0 != 0) {
            commands.push(Command::RemoveKey { at: c.at });
        }
        for c in &imported.tempo {
            commands.push(Command::SetTempo {
                at: c.at,
                bpm: c.bpm,
            });
        }
        for c in &imported.meter {
            commands.push(Command::SetMeter {
                bar: c.bar,
                signature: c.signature,
            });
        }
        for c in &imported.keys {
            commands.push(Command::SetKey { change: *c });
        }
        let base = p.tracks.len();
        // Autores declarados en el archivo: la obra queda registrada con su
        // propietario bloqueado (el estado de derechos lo clasifica el usuario).
        let owner = |kind: &str| {
            imported
                .creators
                .iter()
                .filter(|(t, _)| t == kind)
                .map(|(_, n)| n.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (composer, lyricist) = (owner("composer"), owner("lyricist"));
        for (name, role) in [
            (&composer, accordo_domain::Role::Composer),
            (&lyricist, accordo_domain::Role::Lyricist),
        ] {
            if !name.is_empty()
                && !p
                    .contributors
                    .iter()
                    .any(|c| c.locked && c.role == role && &c.name == name)
            {
                commands.push(Command::AddContributor {
                    contributor: accordo_domain::Contributor {
                        id: Uuid::new_v4(),
                        name: name.clone(),
                        role,
                        declared_by_user: false,
                        locked: true,
                    },
                });
            }
        }
        for (i, mut t) in imported.tracks.into_iter().enumerate() {
            t.color = ((base + i) % 8) as u8;
            let registered = !composer.is_empty();
            commands.push(Command::AddRights {
                record: RightsRecord {
                    id: Uuid::new_v4(),
                    subject: RightsSubject::Track(t.id),
                    layer: RightsLayer::Composition,
                    status: RightsStatus::Unknown,
                    attribution: registered.then(|| composer.clone()),
                    source: source.clone(),
                    notes: registered.then(|| {
                        "Autor declarado en el archivo importado: el propietario no se puede cambiar"
                            .to_owned()
                    }),
                    locked: registered,
                },
            });
            if !lyricist.is_empty() {
                commands.push(Command::AddRights {
                    record: RightsRecord {
                        id: Uuid::new_v4(),
                        subject: RightsSubject::Track(t.id),
                        layer: RightsLayer::Lyrics,
                        status: RightsStatus::Unknown,
                        attribution: Some(lyricist.clone()),
                        source: source.clone(),
                        notes: Some(
                            "Letrista declarado en el archivo importado: el propietario no se puede cambiar"
                                .to_owned(),
                        ),
                        locked: true,
                    },
                });
            }
            commands.push(Command::AddTrack {
                index: base + i,
                track: Box::new(t),
            });
        }
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: label.into(),
                commands,
            },
        )?;
        self.sync_audio();
        self.view()
    }

    /// Clip, medio y audio del segmento que suena (a la frecuencia del medio).
    fn clip_segment(
        &self,
        track: Uuid,
        clip_id: Uuid,
    ) -> ApiResult<(Clip, accordo_domain::AssetRef, AudioBuffer, f64)> {
        let o = self.current()?;
        let t = o.project.track(track)?;
        let clip = t
            .clips
            .iter()
            .find(|c| c.id == clip_id)
            .ok_or(DomainError::ClipNotFound(clip_id))?
            .clone();
        let asset = o
            .project
            .assets
            .iter()
            .find(|a| a.id == clip.asset_id)
            .ok_or(DomainError::AssetNotFound(clip.asset_id))?
            .clone();
        let project_rate = o.project.sample_rate as f64;
        let root = o.pkg.root().to_path_buf();
        let native = match self
            .buffers
            .iter()
            .find(|((sha, rate), _)| *sha == asset.sha256 && Some(*rate) == asset.sample_rate)
            .map(|(_, b)| b.clone())
        {
            Some(b) => b,
            None => Arc::new(accordo_audio::decode_file(root.join(&asset.relative_path))?),
        };
        let ratio = native.sample_rate as f64 / project_rate;
        let from = ((clip.source_offset_frame as f64) * ratio).round() as usize;
        let to =
            (((clip.source_offset_frame + clip.length_frames) as f64) * ratio).round() as usize;
        let (from, to) = (from.min(native.frames()), to.min(native.frames()));
        if to <= from {
            return Err(ApiError::new("audio.empty_clip", "clip has no audio"));
        }
        let segment = AudioBuffer {
            sample_rate: native.sample_rate,
            left: native.left[from..to].to_vec(),
            right: native.right[from..to].to_vec(),
        };
        Ok((clip, asset, segment, ratio))
    }

    /// Prepara la transcripción de un clip (rápido; con la sesión bloqueada).
    pub fn prepare_transcription(
        &mut self,
        track: Uuid,
        clip: Uuid,
    ) -> ApiResult<TranscriptionJob> {
        let (c, asset, audio, _) = self.clip_segment(track, clip)?;
        let o = self.current()?;
        let track_name = o.project.track(track)?.name.clone();
        let offset_seconds = c.start_frame as f64 / o.project.sample_rate as f64;
        let project_id = o.project.id;
        let transcriber = match &self.transcriber {
            Some(t) => t.clone(),
            None => {
                let t = Arc::new(accordo_ai::transcribe::Transcriber::new()?);
                self.transcriber = Some(t.clone());
                t
            }
        };
        Ok(TranscriptionJob {
            project_id,
            audio,
            offset_seconds,
            source_name: asset.original_name,
            source_asset: asset.id,
            source_track: track,
            track_name,
            transcriber,
        })
    }

    /// Prepara la separación de un clip (dos o cuatro fuentes).
    pub fn prepare_separation(
        &mut self,
        track: Uuid,
        clip: Uuid,
        mode: accordo_ai::separate::Mode,
    ) -> ApiResult<SeparationJob> {
        let (c, source, audio, _) = self.clip_segment(track, clip)?;
        let o = self.current()?;
        let track_name = o.project.track(track)?.name.clone();
        let project_id = o.project.id;
        let separator = match &self.separator {
            Some(s) => s.clone(),
            None => {
                let s = Arc::new(accordo_ai::separate::Separator::new()?);
                self.separator = Some(s.clone());
                s
            }
        };
        Ok(SeparationJob {
            project_id,
            track,
            audio,
            start_frame: c.start_frame,
            source,
            track_name,
            mode,
            separator,
        })
    }

    /// Añade cada fuente separada como pista de audio nueva alineada con el
    /// clip, silencia la pista original y copia sus derechos (una acción).
    pub fn apply_separation(
        &mut self,
        job: &SeparationJob,
        stems: Vec<accordo_ai::separate::Stem>,
    ) -> ApiResult<ProjectView> {
        let o = self.current_mut()?;
        if o.project.id != job.project_id {
            return Err(ApiError::new("session.project_changed", "project changed"));
        }
        let root = o.pkg.root().to_path_buf();
        let project_rate = o.project.sample_rate as u64;
        let mut commands = Vec::new();
        let mut buffers = Vec::new();
        let base = o.project.tracks.len();
        for (i, (label, stem)) in stems
            .into_iter()
            .map(|s| (stem_label(s.name), s.audio))
            .enumerate()
        {
            let tmp = root
                .join("cache")
                .join(format!("sep-{}.wav", Uuid::new_v4().simple()));
            accordo_interop::write_wav(&tmp, &stem.left, &stem.right, stem.sample_rate)?;
            let imported = o.pkg.import_media(&tmp);
            let _ = fs::remove_file(&tmp);
            let mut asset = imported?;
            asset.original_name = format!("{label} de {}", job.source.original_name);
            asset.sample_rate = Some(stem.sample_rate);
            asset.channels = Some(2);
            asset.frames = Some(stem.frames() as u64);
            let mut track = Track::new_audio(format!("{label} ({})", job.track_name));
            track.color = ((base + i) % 8) as u8;
            track.clips.push(Clip {
                id: Uuid::new_v4(),
                asset_id: asset.id,
                start_frame: job.start_frame,
                source_offset_frame: 0,
                length_frames: (stem.frames() as u64 * project_rate)
                    .div_ceil(stem.sample_rate as u64),
                gain_db: 0.0,
            });
            for r in o
                .project
                .rights
                .iter()
                .filter(|r| r.subject == RightsSubject::Asset(job.source.id))
            {
                commands.push(Command::AddRights {
                    record: RightsRecord {
                        id: Uuid::new_v4(),
                        subject: RightsSubject::Asset(asset.id),
                        notes: Some(format!(
                            "Separado con Spleeter de «{}»",
                            job.source.original_name
                        )),
                        // El propietario de una obra registrada queda fijo.
                        locked: r.locked || accordo_domain::rights::is_registered_source(r),
                        ..r.clone()
                    },
                });
            }
            buffers.push((asset.sha256.clone(), stem));
            commands.push(Command::AddAsset { asset });
            commands.push(Command::AddTrack {
                index: base + i,
                track: Box::new(track),
            });
        }
        if let Ok(t) = o.project.track(job.track) {
            commands.push(Command::SetTrackMix {
                id: job.track,
                mix: accordo_domain::TrackMix {
                    volume_db: t.volume_db,
                    pan: t.pan,
                    mute: true,
                    solo: t.solo,
                },
            });
        }
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.separate".into(),
                commands,
            },
        )?;
        for (sha, b) in buffers {
            let rate = b.sample_rate;
            self.buffers.insert((sha, rate), Arc::new(b));
        }
        self.sync_audio();
        self.view()
    }

    /// Añade el resultado como pista nueva de `instrument_id` (una acción deshacible).
    pub fn apply_transcription(
        &mut self,
        job: &TranscriptionJob,
        detected: &[accordo_ai::transcribe::DetectedNote],
        instrument_id: &str,
    ) -> ApiResult<TranscriptionResult> {
        let def = accordo_domain::instruments::instrument(instrument_id).ok_or_else(|| {
            ApiError::new(
                "session.unknown_instrument",
                format!("unknown instrument {instrument_id}"),
            )
        })?;
        let o = self.current_mut()?;
        if o.project.id != job.project_id {
            return Err(ApiError::new("session.project_changed", "project changed"));
        }
        let mut part = def.new_part();
        let notes = detected_to_notes(&o.project, &part, detected, job.offset_seconds);
        let note_count = notes.len();
        if note_count == 0 {
            return Ok(TranscriptionResult {
                project: self.view()?,
                track_id: None,
                note_count: 0,
            });
        }
        for n in notes {
            part.insert_note(n);
        }
        let mut track = Track::new_instrument(
            format!("{} (transcripción de {})", def.name_es, job.track_name),
            part,
        );
        track.color = (o.project.tracks.len() % 8) as u8;
        let track_id = track.id;
        let index = o.project.tracks.len();
        // Obra registrada: el propietario pasa bloqueado a la partitura.
        let mut owners = owner_commands(
            &o.project,
            &[
                RightsSubject::Asset(job.source_asset),
                RightsSubject::Track(job.source_track),
                RightsSubject::Project,
            ],
            RightsSubject::Track(track_id),
            &format!(
                "Transcrito automáticamente (Basic Pitch) de «{}», obra registrada: el propietario no se puede cambiar",
                job.source_name
            ),
            &mut Vec::new(),
        );
        let mut commands = vec![Command::AddTrack {
            index,
            track: Box::new(track),
        }];
        if owners.is_empty() {
            commands.push(Command::AddRights {
                record: RightsRecord {
                    id: Uuid::new_v4(),
                    subject: RightsSubject::Track(track_id),
                    layer: RightsLayer::Composition,
                    status: RightsStatus::Unknown,
                    attribution: None,
                    source: Some(job.source_name.clone()),
                    notes: Some(format!(
                        "Transcrito automáticamente (Basic Pitch) de «{}»",
                        job.source_name
                    )),
                    locked: false,
                },
            });
        } else {
            commands.append(&mut owners);
        }
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.transcribe".into(),
                commands,
            },
        )?;
        self.sync_audio();
        Ok(TranscriptionResult {
            project: self.view()?,
            track_id: Some(track_id),
            note_count,
        })
    }

    /// Procesa un clip de audio: tempo y/o tono independientes (`stretch`) o
    /// velocidad tipo cinta (`varispeed`). No destructivo: crea un medio nuevo,
    /// conserva el original y copia sus registros de derechos (una sola acción).
    pub fn process_clip(
        &mut self,
        track: Uuid,
        clip_id: Uuid,
        mode: &str,
        tempo_ratio: f64,
        semitones: f32,
    ) -> ApiResult<ProjectView> {
        let (clip, asset, segment, ratio) = self.clip_segment(track, clip_id)?;
        let o = self.current()?;
        let root = o.pkg.root().to_path_buf();
        let processed = match mode {
            "stretch" => accordo_audio::stretch::stretch(&segment, tempo_ratio, semitones)?,
            "varispeed" => accordo_audio::stretch::varispeed(&segment, tempo_ratio)?,
            _ => {
                return Err(ApiError::new(
                    "audio.invalid_mode",
                    format!("unknown mode {mode}"),
                ));
            }
        };
        // Escribir el resultado y copiarlo a media/ por su hash.
        let tmp = root
            .join("cache")
            .join(format!("proc-{}.wav", Uuid::new_v4().simple()));
        accordo_interop::write_wav(
            &tmp,
            &processed.left,
            &processed.right,
            processed.sample_rate,
        )?;
        let imported = o.pkg.import_media(&tmp);
        let _ = fs::remove_file(&tmp);
        let mut new_asset = imported?;
        new_asset.original_name = format!(
            "{} ({})",
            asset.original_name,
            if mode == "varispeed" {
                format!("velocidad ×{tempo_ratio:.2}")
            } else {
                format!("tempo ×{tempo_ratio:.2}, {semitones:+.1} st")
            }
        );
        new_asset.sample_rate = Some(processed.sample_rate);
        new_asset.channels = asset.channels;
        new_asset.frames = Some(processed.frames() as u64);
        let new_clip = Clip {
            id: clip.id,
            asset_id: new_asset.id,
            start_frame: clip.start_frame,
            source_offset_frame: 0,
            length_frames: ((processed.frames() as f64) / ratio).round().max(1.0) as u64,
            gain_db: clip.gain_db,
        };
        let mut commands = vec![Command::AddAsset {
            asset: new_asset.clone(),
        }];
        for r in o
            .project
            .rights
            .iter()
            .filter(|r| r.subject == RightsSubject::Asset(asset.id))
        {
            commands.push(Command::AddRights {
                record: RightsRecord {
                    id: Uuid::new_v4(),
                    subject: RightsSubject::Asset(new_asset.id),
                    notes: Some(format!("Derivado de «{}»", asset.original_name)),
                    ..r.clone()
                },
            });
        }
        commands.push(Command::ReplaceClips {
            label: "cmd.process_clip".into(),
            track,
            remove: vec![clip.id],
            add: vec![new_clip],
        });
        let sha = new_asset.sha256.clone();
        let o = self.current_mut()?;
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.process_clip".into(),
                commands,
            },
        )?;
        self.buffers
            .insert((sha, processed.sample_rate), Arc::new(processed));
        self.sync_audio();
        self.view()
    }

    /// Exporta las pistas de instrumento a MusicXML 4.0.
    pub fn export_musicxml(&self, path: &Path) -> ApiResult<()> {
        let xml = accordo_notation::musicxml::export_project(&self.current()?.project)
            .ok_or_else(|| ApiError::new("export.empty", "no instrument tracks"))?;
        let tmp = path.with_extension("musicxml.partial");
        fs::write(&tmp, xml).map_err(StoreError::from)?;
        fs::rename(&tmp, path).map_err(StoreError::from)?;
        Ok(())
    }

    /// Exporta las pistas de instrumento a MIDI estándar.
    pub fn export_midi(&self, path: &Path) -> ApiResult<()> {
        let bytes = accordo_interop::export_midi(&self.current()?.project)?;
        let tmp = path.with_extension("mid.partial");
        fs::write(&tmp, bytes).map_err(StoreError::from)?;
        fs::rename(&tmp, path).map_err(StoreError::from)?;
        Ok(())
    }

    /// Renderiza la mezcla completa (audio y notas) a WAV de 24 bits. Devuelve los segundos.
    pub fn export_wav(&mut self, path: &Path) -> ApiResult<f64> {
        let o = self
            .open
            .as_ref()
            .ok_or_else(|| ApiError::new("session.no_project", "no project is open"))?;
        let rate = o.project.sample_rate;
        let graph = build_graph_with(
            &o.project,
            o.pkg.root(),
            rate,
            &mut self.buffers,
            Some(&mut self.parts),
        );
        if graph.length() == 0 {
            return Err(ApiError::new("export.empty", "nothing to export"));
        }
        let out = graph.render_all();
        accordo_interop::write_wav(path, &out.left, &out.right, rate)?;
        Ok(out.frames() as f64 / rate as f64)
    }

    /// Picos de forma de onda de un medio: memoria → `cache/` → cálculo.
    pub fn asset_peaks(&mut self, asset_id: Uuid) -> ApiResult<PeaksView> {
        let o = self.current()?;
        let asset = o
            .project
            .assets
            .iter()
            .find(|a| a.id == asset_id)
            .ok_or(DomainError::AssetNotFound(asset_id))?
            .clone();
        let cache_file = o
            .pkg
            .root()
            .join("cache")
            .join(format!("peaks-{}.bin", asset.sha256));
        let media = o.pkg.root().join(&asset.relative_path);
        let peaks = match self.peaks.get(&asset.sha256) {
            Some(p) => p.clone(),
            None => {
                let from_disk = fs::read(&cache_file)
                    .ok()
                    .and_then(|b| Peaks::from_bytes(&b).ok());
                let peaks = match from_disk {
                    Some(p) => p,
                    None => {
                        let native = self
                            .buffers
                            .iter()
                            .find(|((sha, rate), _)| {
                                *sha == asset.sha256 && Some(*rate) == asset.sample_rate
                            })
                            .map(|(_, b)| b.clone());
                        let buffer = match native {
                            Some(b) => b,
                            None => Arc::new(accordo_audio::decode_file(&media)?),
                        };
                        let p = Peaks::compute(&buffer, FRAMES_PER_PEAK);
                        // La caché es regenerable: un fallo al escribirla no es un error.
                        let tmp = cache_file.with_extension("tmp");
                        if fs::write(&tmp, p.to_bytes()).is_ok() {
                            let _ = fs::rename(&tmp, &cache_file);
                        }
                        p
                    }
                };
                let p = Arc::new(peaks);
                self.peaks.insert(asset.sha256.clone(), p.clone());
                p
            }
        };
        Ok(PeaksView {
            sample_rate: peaks.sample_rate,
            frames_per_peak: peaks.frames_per_peak,
            min: peaks.min.clone(),
            max: peaks.max.clone(),
        })
    }

    fn engine(&mut self) -> ApiResult<&AudioEngine> {
        if self.audio.is_none() {
            self.audio = Some(AudioEngine::start()?);
            self.sync_audio();
        }
        Ok(self.audio.as_ref().expect("engine just started"))
    }

    /// Reconstruye el grafo de mezcla si el motor está activo.
    fn sync_audio(&mut self) {
        let Some(rate) = self.audio.as_ref().map(AudioEngine::sample_rate) else {
            return;
        };
        let graph = match &self.open {
            Some(o) => build_graph_with(
                &o.project,
                o.pkg.root(),
                rate,
                &mut self.buffers,
                Some(&mut self.parts),
            ),
            None => MixGraph {
                sample_rate: rate,
                tracks: Vec::new(),
            },
        };
        if let Some(engine) = &self.audio {
            engine.set_graph(graph);
        }
    }

    /// Banco SoundFont para el sonido de las partes (sin él se usa el sintetizador interno).
    pub fn set_soundfont(&mut self, path: Option<PathBuf>) {
        self.parts = PartRenderer::new(path);
        self.sync_audio();
    }

    /// Empieza a grabar desde la entrada predeterminada en la posición del
    /// cursor. Con `play_along`, reproduce el proyecto a la vez (sin
    /// compensación de latencia: puede haber un desfase de algunos ms).
    pub fn start_recording(&mut self, play_along: bool) -> ApiResult<RecordingView> {
        self.current()?;
        if self.recording.is_some() {
            return Err(ApiError::new(
                "audio.already_recording",
                "already recording",
            ));
        }
        let start = self
            .audio
            .as_ref()
            .map(|e| {
                let s = e.state();
                s.position_frames as f64 / s.sample_rate as f64
            })
            .unwrap_or(0.0);
        let recorder = accordo_audio::Recorder::start()?;
        self.recording = Some((recorder, start));
        if play_along {
            // Sin salida de audio se graba igualmente.
            if let Ok(e) = self.engine() {
                e.play();
            }
        }
        Ok(self.recording_status())
    }

    pub fn recording_status(&self) -> RecordingView {
        match &self.recording {
            Some((r, _)) => {
                let st = r.status();
                RecordingView {
                    recording: true,
                    seconds: st.seconds,
                    peak: st.peak,
                    device: Some(r.device_name().to_owned()),
                }
            }
            None => RecordingView {
                recording: false,
                seconds: 0.0,
                peak: 0.0,
                device: None,
            },
        }
    }

    /// Detiene la grabación y la añade como pista nueva.
    pub fn stop_recording(&mut self) -> ApiResult<ProjectView> {
        let (recorder, start) = self
            .recording
            .take()
            .ok_or_else(|| ApiError::new("audio.not_recording", "not recording"))?;
        let device = recorder.device_name().to_owned();
        let audio = recorder.finish();
        if let Some(e) = &self.audio {
            e.pause();
        }
        self.add_recording(audio, start, &device)
    }

    pub fn cancel_recording(&mut self) {
        self.recording = None;
        if let Some(e) = &self.audio {
            e.pause();
        }
    }

    /// Añade una toma como pista de audio nueva que empieza en `start_seconds`.
    /// Sus derechos quedan como «desconocidos» hasta que el usuario los clasifique.
    pub fn add_recording(
        &mut self,
        audio: AudioBuffer,
        start_seconds: f64,
        device: &str,
    ) -> ApiResult<ProjectView> {
        if audio.frames() == 0 {
            return Err(ApiError::new(
                "audio.empty_recording",
                "nothing was recorded",
            ));
        }
        let o = self.current_mut()?;
        let n = o
            .project
            .tracks
            .iter()
            .filter(|t| t.name.starts_with("Grabación"))
            .count()
            + 1;
        let name = format!("Grabación {n}");
        let tmp = o.pkg.root().join("cache").join(format!("{name}.wav"));
        accordo_interop::write_wav(&tmp, &audio.left, &audio.right, audio.sample_rate)?;
        let imported = o.pkg.import_media(&tmp);
        let _ = fs::remove_file(&tmp);
        let mut asset = imported?;
        asset.sample_rate = Some(audio.sample_rate);
        asset.channels = Some(2);
        asset.frames = Some(audio.frames() as u64);
        let rate = o.project.sample_rate as u64;
        let mut track = Track::new_audio(name);
        track.color = (o.project.tracks.len() % 8) as u8;
        track.clips.push(Clip {
            id: Uuid::new_v4(),
            asset_id: asset.id,
            start_frame: (start_seconds.max(0.0) * rate as f64).round() as u64,
            source_offset_frame: 0,
            length_frames: (audio.frames() as u64 * rate).div_ceil(audio.sample_rate as u64),
            gain_db: 0.0,
        });
        let rights = RightsRecord {
            id: Uuid::new_v4(),
            subject: RightsSubject::Asset(asset.id),
            layer: RightsLayer::Recording,
            status: RightsStatus::Unknown,
            attribution: None,
            source: Some(format!("Grabación con {device}")),
            notes: None,
            locked: false,
        };
        let index = o.project.tracks.len();
        let sha = asset.sha256.clone();
        o.history.execute(
            &mut o.project,
            Command::Batch {
                label: "cmd.record".into(),
                commands: vec![
                    Command::AddAsset { asset },
                    Command::AddTrack {
                        index,
                        track: Box::new(track),
                    },
                    Command::AddRights { record: rights },
                ],
            },
        )?;
        let rate = audio.sample_rate;
        self.buffers.insert((sha, rate), Arc::new(audio));
        self.sync_audio();
        self.view()
    }

    pub fn play(&mut self) -> ApiResult<TransportView> {
        self.current()?;
        self.engine()?.play();
        self.transport()
    }

    pub fn pause(&mut self) -> ApiResult<TransportView> {
        if let Some(e) = &self.audio {
            e.pause();
        }
        self.transport()
    }

    pub fn stop(&mut self) -> ApiResult<TransportView> {
        if let Some(e) = &self.audio {
            e.stop();
        }
        self.transport()
    }

    pub fn seek(&mut self, seconds: f64) -> ApiResult<TransportView> {
        let e = self.engine()?;
        e.seek((seconds.max(0.0) * e.sample_rate() as f64) as u64);
        self.transport()
    }

    pub fn transport(&self) -> ApiResult<TransportView> {
        Ok(match &self.audio {
            Some(e) => {
                let s = e.state();
                TransportView {
                    available: true,
                    playing: s.playing,
                    position_seconds: s.position_frames as f64 / s.sample_rate as f64,
                    length_seconds: s.length_frames as f64 / s.sample_rate as f64,
                    device: Some(e.device_name().to_owned()),
                }
            }
            None => TransportView {
                available: false,
                playing: false,
                position_seconds: 0.0,
                length_seconds: self.open.as_ref().map_or(0.0, |o| {
                    let note_end = o
                        .project
                        .tracks
                        .iter()
                        .filter_map(|t| t.part.as_ref())
                        .flat_map(|p| &p.notes)
                        .map(|n| n.start.0 + n.duration.0)
                        .max()
                        .map_or(0.0, |t| {
                            o.project.tempo.tick_to_seconds(accordo_domain::Tick(t))
                        });
                    let end = o
                        .project
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .flat_map(|t| &t.clips)
                        .map(|c| c.start_frame + c.length_frames)
                        .max()
                        .unwrap_or(0);
                    (end as f64 / o.project.sample_rate as f64).max(note_end)
                }),
                device: None,
            },
        })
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

    fn write_sine(path: &Path, sr: u32, seconds: f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(sr as f32 * seconds) as u32 {
            let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin() * 0.5;
            w.write_sample((v * i16::MAX as f32) as i16).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn import_audio_adds_track_asset_and_unknown_rights() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Audio").unwrap();
        let wav = dir.path().join("Toma quena.wav");
        write_sine(&wav, 44_100, 1.0);
        let v = s.import_audio(&wav).unwrap();
        assert_eq!(v.tracks.len(), 1);
        assert_eq!(v.tracks[0].name, "Toma quena");
        assert_eq!(v.tracks[0].kind, TrackKind::Audio);
        assert_eq!(v.tracks[0].clip_count, 1);
        assert_eq!(v.rights.len(), 1);
        assert_eq!(v.rights[0].status, RightsStatus::Unknown);
        assert!(v.missing_media.is_empty());
        assert_eq!(v.undo_label.as_deref(), Some("cmd.import_audio"));

        // El clip dura 1 s también a la frecuencia del proyecto (48 kHz).
        let o = s.open.as_ref().unwrap();
        assert_eq!(o.project.tracks[0].clips[0].length_frames, 48_000);

        // El grafo reproduce el seno remuestreado, centrado a -3 dB.
        let graph = build_graph(&o.project, o.pkg.root(), 48_000, &mut HashMap::new());
        let out = graph.render_all();
        assert_eq!(out.frames(), 48_000);
        assert!(
            (out.peak() - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02,
            "{}",
            out.peak()
        );

        // Un solo deshacer quita pista, medio y registro de derechos.
        let v = s.undo().unwrap();
        assert!(v.tracks.is_empty() && v.rights.is_empty());
        assert!(s.open.as_ref().unwrap().project.assets.is_empty());
    }

    /// Melodía con armónicos y envolvente (más parecida a un instrumento que un seno).
    fn write_melody(path: &Path, sr: u32, notes: &[(f32, f32, u8)], seconds: f32) {
        let mut buf = vec![0.0f32; (sr as f32 * seconds) as usize];
        for &(start, dur, midi) in notes {
            let f = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
            let a = (start * sr as f32) as usize;
            let n = (dur * sr as f32) as usize;
            for i in 0..n.min(buf.len() - a) {
                let t = i as f32 / sr as f32;
                let env = (t / 0.01).min(1.0) * (-2.5 * t).exp();
                let v: f32 = (1..=4)
                    .map(|h| (std::f32::consts::TAU * f * h as f32 * t).sin() / h as f32)
                    .sum();
                buf[a + i] += 0.3 * env * v;
            }
        }
        accordo_interop::write_wav(path, &buf, &buf, sr).unwrap();
    }

    #[test]
    fn transcribes_audio_clip_into_new_track() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Transcripción").unwrap();
        s.execute(Command::SetTempo {
            at: Tick(0),
            bpm: 120.0,
        })
        .unwrap();
        s.execute(Command::SetKey {
            change: accordo_domain::KeyChange {
                at: Tick(0),
                key: accordo_domain::KeySignature::new(2, accordo_domain::Mode::Major).unwrap(),
                confidence: None,
            },
        })
        .unwrap();
        let wav = dir.path().join("Toma violín.wav");
        // La4 Si4 Do♯5 Re5: negras a 120 BPM desde el pulso 2.
        let melody = [
            (0.5, 0.48, 69u8),
            (1.0, 0.48, 71),
            (1.5, 0.48, 73),
            (2.0, 0.9, 74),
        ];
        write_melody(&wav, 44_100, &melody, 3.5);
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);

        let options = transcription_options("strings.violin", true, true).unwrap();
        assert_eq!((options.min_midi, options.max_midi), (55, 105));
        let job = s.prepare_transcription(track, clip).unwrap();
        let detected = job.run(&options).unwrap();
        let r = s
            .apply_transcription(&job, &detected, "strings.violin")
            .unwrap();
        assert_eq!(r.note_count, 4, "{detected:#?}");
        let new = r.track_id.unwrap();
        assert_eq!(r.project.undo_label.as_deref(), Some("cmd.transcribe"));
        assert!(
            r.project.tracks[1]
                .name
                .contains("transcripción de Toma violín")
        );
        let notes = &s.score_view(new).unwrap().notes;
        let got: Vec<(u64, String)> = notes
            .iter()
            .map(|n| (n.start.0, n.pitch.to_string()))
            .collect();
        let names: Vec<(u64, String)> = [(960, "A4"), (1920, "B4"), (2880, "C#5"), (3840, "D5")]
            .iter()
            .map(|(t, n)| (*t, n.to_string()))
            .collect();
        assert_eq!(got, names);
        assert!(
            notes
                .iter()
                .all(|n| n.status == accordo_domain::NoteStatus::Automatic
                    && n.confidence.is_some_and(|c| c >= 0.4)
                    && n.duration.0 >= TRANSCRIPTION_GRID)
        );
        // Procedencia registrada y una sola acción deshacible.
        assert!(r.project.rights.iter().any(|x| {
            x.notes
                .as_deref()
                .is_some_and(|n| n.contains("Basic Pitch"))
        }));
        let v = s.undo().unwrap();
        assert_eq!(v.tracks.len(), 1);
    }

    #[test]
    fn separates_clip_into_vocals_and_accompaniment_tracks() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Separación").unwrap();
        let wav = dir.path().join("Mezcla.wav");
        write_melody(
            &wav,
            44_100,
            &[(0.2, 2.5, 57), (0.2, 2.5, 61), (0.2, 2.5, 64)],
            3.0,
        );
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);
        let job = s
            .prepare_separation(track, clip, accordo_ai::separate::Mode::VocalsAccompaniment)
            .unwrap();
        let stems = job.run().unwrap();
        assert_eq!(stems[0].audio.frames(), 3 * 44_100);
        let v = s.apply_separation(&job, stems).unwrap();
        assert_eq!(v.tracks.len(), 3);
        assert!(v.tracks[0].mute, "la pista original queda silenciada");
        assert_eq!(v.tracks[1].name, "Voz (Mezcla)");
        assert_eq!(v.tracks[2].name, "Acompañamiento (Mezcla)");
        assert_eq!(v.tracks[1].clips[0].length_frames, 3 * 48_000);
        // Derechos de la grabación copiados a los dos medios nuevos.
        assert_eq!(v.rights.len(), 3);
        assert!(
            v.rights
                .iter()
                .filter(|r| r.notes.as_deref().is_some_and(|n| n.contains("Spleeter")))
                .count()
                == 2
        );
        assert_eq!(v.undo_label.as_deref(), Some("cmd.separate"));
        // El acompañamiento (acorde sin voz) se lleva casi toda la energía.
        let o = s.open.as_ref().unwrap();
        let peak = |i: usize| {
            let a = o.project.tracks[i].clips[0].asset_id;
            let asset = o.project.assets.iter().find(|x| x.id == a).unwrap();
            accordo_audio::decode_file(o.pkg.root().join(&asset.relative_path))
                .unwrap()
                .peak()
        };
        assert!(
            peak(2) > 4.0 * peak(1),
            "voz {} acompañamiento {}",
            peak(1),
            peak(2)
        );
        let v = s.undo().unwrap();
        assert_eq!(v.tracks.len(), 1);
        assert!(!v.tracks[0].mute);
    }

    #[test]
    fn recordings_become_audio_tracks_at_the_cursor() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Grabación").unwrap();
        assert!(!s.recording_status().recording);
        assert_eq!(s.stop_recording().unwrap_err().code, "audio.not_recording");
        let take = accordo_audio::recorder::deinterleave(&vec![0.25f32; 48_000], 1, 48_000);
        assert_eq!(
            s.add_recording(
                accordo_audio::recorder::deinterleave(&[], 1, 44_100),
                0.0,
                "Mic"
            )
            .unwrap_err()
            .code,
            "audio.empty_recording"
        );
        let v = s.add_recording(take.clone(), 2.0, "Micrófono USB").unwrap();
        assert_eq!(v.tracks[0].name, "Grabación 1");
        assert_eq!(v.tracks[0].clips[0].start_frame, 96_000);
        assert_eq!(v.tracks[0].clips[0].length_frames, 48_000);
        assert_eq!(v.rights[0].status, RightsStatus::Unknown);
        assert_eq!(
            v.rights[0].source.as_deref(),
            Some("Grabación con Micrófono USB")
        );
        assert_eq!(v.undo_label.as_deref(), Some("cmd.record"));
        let v = s.add_recording(take, 0.0, "Mic").unwrap();
        assert_eq!(v.tracks[1].name, "Grabación 2");
        // El audio grabado suena en la mezcla.
        let o = s.open.as_ref().unwrap();
        let out = build_graph(&o.project, o.pkg.root(), 48_000, &mut HashMap::new()).render_all();
        // 0,25 con panorama centrado (−3 dB) ≈ 0,177.
        assert!(
            (out.peak() - 0.25 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "{}",
            out.peak()
        );
    }

    #[test]
    fn suggests_chords_and_creates_accompaniment() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Armonía").unwrap();
        let v = s.add_instrument_track("strings.violin").unwrap();
        let track = v.tracks[0].id;
        let key = accordo_domain::KeySignature::new(0, accordo_domain::Mode::Major).unwrap();
        for (i, m) in [60u8, 64, 67, 64, 65, 69, 72, 69, 62, 67, 71, 74, 72]
            .iter()
            .enumerate()
        {
            let dur = if i == 12 { 3840 } else { 960 };
            let n = accordo_domain::NoteEvent::new(
                Tick(i as u64 * 960),
                Tick(dur),
                SpelledPitch::spell_midi(*m, key),
            )
            .unwrap();
            s.execute(Command::InsertNote { track, note: n }).unwrap();
        }
        let h = s.suggest_chords(track, 1).unwrap();
        let romans: Vec<&str> = h.chords.iter().map(|c| c.roman.as_str()).collect();
        assert_eq!(romans, ["I", "IV", "V", "I"]);
        assert_eq!(h.options[2].len(), 7);
        // El usuario cambia el segundo acorde por ii y elige bajo y acorde.
        let mut picks: Vec<ChordPick> = h
            .chords
            .iter()
            .map(|c| ChordPick {
                start: c.start.0,
                end: c.end.0,
                degree: c.degree,
            })
            .collect();
        picks[1].degree = 1;
        let v = s
            .apply_accompaniment(
                track,
                &picks,
                "keys.piano",
                accordo_analysis::harmony::Style::BassChord,
            )
            .unwrap();
        assert_eq!(v.tracks.len(), 2);
        assert_eq!(v.tracks[1].name, "Acompañamiento (Piano)");
        assert_eq!(v.undo_label.as_deref(), Some("cmd.accompaniment"));
        let notes = s.score_view(v.tracks[1].id).unwrap().notes;
        // Compás 2 (ii = Re menor): bajo Re y acordes con Re-Fa-La.
        let bar2: Vec<u8> = notes
            .iter()
            .filter(|n| (3840..7680).contains(&n.start.0))
            .map(|n| n.pitch.midi() % 12)
            .collect();
        assert!(bar2.iter().all(|pc| [2, 5, 9].contains(pc)), "{bar2:?}");
        assert!(v.rights.iter().any(|r| r.layer == RightsLayer::Arrangement));
        assert_eq!(s.undo().unwrap().tracks.len(), 1);
        assert_eq!(
            s.apply_accompaniment(
                track,
                &[],
                "keys.piano",
                accordo_analysis::harmony::Style::Sustained
            )
            .unwrap_err()
            .code,
            "harmony.invalid"
        );
    }

    #[test]
    fn separates_clip_into_four_tracks() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Cuatro").unwrap();
        let wav = dir.path().join("Toma.wav");
        write_melody(&wav, 44_100, &[(0.2, 1.5, 45)], 2.0);
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);
        let job = s
            .prepare_separation(track, clip, accordo_ai::separate::Mode::FourStems)
            .unwrap();
        let stems = job.run().unwrap();
        let v = s.apply_separation(&job, stems).unwrap();
        let names: Vec<&str> = v.tracks.iter().skip(1).map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Voz (Toma)",
                "Batería (Toma)",
                "Bajo (Toma)",
                "Otros (Toma)"
            ]
        );
        assert_eq!(v.rights.len(), 5);
        assert_eq!(s.undo().unwrap().tracks.len(), 1);
    }

    #[test]
    fn parts_play_with_the_soundfont_or_fall_back_to_the_synth() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Sonido").unwrap();
        let v = s.add_instrument_track("woodwinds.flute").unwrap();
        let track = v.tracks[0].id;
        let note = accordo_domain::NoteEvent::new(
            Tick(0),
            Tick(1920),
            SpelledPitch::new(Step::A, 0, 4).unwrap(),
        )
        .unwrap();
        s.execute(Command::InsertNote { track, note }).unwrap();
        let render = |s: &mut Session| {
            let o = s.open.as_ref().unwrap();
            build_graph_with(
                &o.project,
                o.pkg.root(),
                48_000,
                &mut HashMap::new(),
                Some(&mut s.parts),
            )
        };
        // Sin banco: la parte se sintetiza (notas, sin clips).
        let g = render(&mut s);
        assert_eq!(g.tracks[0].notes.len(), 1);
        assert!(g.tracks[0].clips.is_empty());
        // Con banco: la parte se renderiza a un clip con muestras reales.
        let sf = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/soundfonts/GeneralUser-GS.sf2");
        s.set_soundfont(Some(sf));
        assert!(s.parts.available());
        let g = render(&mut s);
        assert!(g.tracks[0].notes.is_empty());
        assert_eq!(g.tracks[0].clips.len(), 1);
        let out = g.render_all();
        assert!(out.peak() > 0.02, "{}", out.peak());
        // Exportar usa el mismo sonido.
        let wav = dir.path().join("mezcla.wav");
        let secs = s.export_wav(&wav).unwrap();
        assert!(secs > 1.0 && secs < 4.0, "{secs}");
        // Un banco que no existe vuelve al sintetizador.
        s.set_soundfont(Some(dir.path().join("no-existe.sf2")));
        assert!(!s.parts.available());
        assert_eq!(render(&mut s).tracks[0].notes.len(), 1);
    }

    /// Plantilla de prueba (no es un ritmo real).
    fn test_pattern(
        name: &str,
        genre: &str,
        meter: accordo_domain::TimeSignature,
    ) -> accordo_style::RhythmPattern {
        let mut p = accordo_style::RhythmPattern::new(name, genre, meter, 1);
        let bar = meter.bar_ticks() as u32;
        p.bass = vec![accordo_style::BassHit {
            at: 0,
            dur: bar / 2,
            degree: accordo_style::BassDegree::Root,
            velocity: 90,
        }];
        p.harmony = vec![accordo_style::ChordHit {
            at: bar / 2,
            dur: bar / 2,
            velocity: 70,
        }];
        p.percussion = vec![accordo_style::DrumHit {
            at: 0,
            dur: 120,
            key: 36,
            velocity: 100,
        }];
        p
    }

    #[test]
    fn rhythm_library_crud_import_export() {
        let (dir, s) = session();
        assert!(s.list_patterns().is_empty());
        let a = test_pattern(
            "Base",
            "Cumbia (prueba)",
            accordo_domain::TimeSignature::new(2, 4).unwrap(),
        );
        s.save_pattern(&a).unwrap();
        let mut bad = a.clone();
        bad.bars = 9;
        assert_eq!(
            s.save_pattern(&bad).unwrap_err().code,
            "style.invalid_pattern"
        );
        assert_eq!(s.list_patterns(), vec![a.clone()]);
        let file = dir.path().join("cumbia.json");
        s.export_pattern(a.id, &file).unwrap();
        // Importar el mismo archivo crea una copia con otro id.
        let copy = s.import_pattern(&file).unwrap();
        assert_ne!(copy.id, a.id);
        assert_eq!(s.list_patterns().len(), 2);
        s.delete_pattern(a.id).unwrap();
        assert_eq!(s.list_patterns(), vec![copy]);
        // Catálogo: una plantilla de albazo validada.
        let mut p = test_pattern(
            "Base",
            "Albazo",
            accordo_domain::TimeSignature::new(6, 8).unwrap(),
        );
        assert_eq!(p.genre_id.as_deref(), Some("albazo"));
        p.validated = true;
        s.save_pattern(&p).unwrap();
        let g = s.list_genres();
        let albazo = g.iter().find(|g| g.genre.id == "albazo").unwrap();
        assert_eq!((albazo.patterns, albazo.validated), (1, 1));
        assert!(albazo.family_lead.contains(&"andean.requinto".to_string()));
        let json = serde_json::to_value(albazo).unwrap();
        assert_eq!(json["meters"][0], serde_json::json!([6, 8]));
        assert_eq!(json["family"], "andean_mestizo");
        let mut bad = p.clone();
        bad.genre_id = Some("inventado".into());
        assert!(s.save_pattern(&bad).is_err());
        // Una plantilla guardada de un ritmo que se quitó del catálogo no se
        // pierde: queda sin ritmo asociado.
        let mut old = p.clone();
        old.id = Uuid::new_v4();
        old.genre = "Pasillo".into();
        let mut json = serde_json::to_value(&old).unwrap();
        json["genre_id"] = serde_json::json!("pasillo");
        fs::write(
            s.patterns_dir().join(format!("{}.json", old.id)),
            serde_json::to_vec(&json).unwrap(),
        )
        .unwrap();
        let kept = s
            .list_patterns()
            .into_iter()
            .find(|q| q.id == old.id)
            .unwrap();
        assert_eq!(kept.genre, "Pasillo");
        assert_eq!(kept.genre_id, None);
    }

    #[test]
    fn converts_and_mixes_rhythms_in_one_action() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Mezcla de ritmos").unwrap();
        let six = accordo_domain::TimeSignature::new(6, 8).unwrap();
        let two = accordo_domain::TimeSignature::new(2, 4).unwrap();
        s.execute(Command::SetMeter {
            bar: 0,
            signature: six,
        })
        .unwrap();
        let v = s.add_instrument_track("andean.quena").unwrap();
        let track = v.tracks[0].id;
        for b in 0..4u64 {
            let n = accordo_domain::NoteEvent::new(
                Tick(b * 2880),
                Tick(2880),
                SpelledPitch::new(Step::G, 0, 5).unwrap(),
            )
            .unwrap();
            s.execute(Command::InsertNote { track, note: n }).unwrap();
        }
        let bambuco = test_pattern("Base", "Bambuco (prueba)", six);
        let cumbia = test_pattern("Base", "Cumbia (prueba)", two);
        s.save_pattern(&bambuco).unwrap();
        s.save_pattern(&cumbia).unwrap();
        let req = RhythmRequest {
            melody: track,
            sections: vec![
                accordo_style::Section {
                    start_bar: 0,
                    end_bar: 2,
                    bass: Some(bambuco.id),
                    harmony: Some(bambuco.id),
                    percussion: Some(bambuco.id),
                },
                accordo_style::Section {
                    start_bar: 2,
                    end_bar: 4,
                    bass: Some(cumbia.id),
                    harmony: Some(cumbia.id),
                    percussion: Some(cumbia.id),
                },
            ],
            quantize: accordo_style::Quantize::Exact,
            keep_beat_duration: true,
            chords_per_bar: 1,
            bass_instrument: "strings.electric_bass".into(),
            harmony_instrument: "traditional.tiple".into(),
            percussion_instrument: "percussion.drums".into(),
        };
        let v = s.convert_rhythm(&req).unwrap();
        assert_eq!(v.undo_label.as_deref(), Some("cmd.change_rhythm"));
        assert!(v.tracks[0].mute, "la melodía original queda silenciada");
        let names: Vec<&str> = v.tracks.iter().skip(1).map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert!(
            names[0].contains("Bambuco (prueba) + Cumbia (prueba)"),
            "{names:?}"
        );
        assert!(names[2].contains("Tiple"), "{names:?}");
        let o = s.open.as_ref().unwrap();
        assert_eq!(o.project.meter.signature_at_bar(1), six);
        assert_eq!(o.project.meter.signature_at_bar(2), two);
        // Compás 3 empieza en 2 × 2880; la melodía nueva tiene sus 4 notas.
        let melody = o.project.tracks[1].part.as_ref().unwrap();
        let starts: Vec<u64> = melody.notes.iter().map(|n| n.start.0).collect();
        assert_eq!(starts, [0, 2880, 5760, 7680]);
        let v = s.undo().unwrap();
        assert_eq!(v.tracks.len(), 1);
        assert!(!v.tracks[0].mute);
        // Una plantilla que no existe se rechaza sin cambiar nada.
        let mut bad = req.clone();
        bad.sections[0].bass = Some(Uuid::new_v4());
        assert_eq!(
            s.convert_rhythm(&bad).unwrap_err().code,
            "style.pattern_not_found"
        );
    }

    #[test]
    fn learns_a_pattern_from_a_clip() {
        // Mezcla sintética de 8 compases de 2/4 a 120: bombo en el 1, caja en
        // el 2, bajo Do-Sol y acorde de Do sostenido.
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Aprender").unwrap();
        s.execute(Command::SetMeter {
            bar: 0,
            signature: accordo_domain::TimeSignature::new(2, 4).unwrap(),
        })
        .unwrap();
        s.execute(Command::SetTempo {
            at: Tick(0),
            bpm: 120.0,
        })
        .unwrap();
        let sr = 44_100usize;
        let mut buf = vec![0.0f32; sr * 9];
        let mut seed = 1u32;
        for b in 0..8 {
            let t0 = b * sr;
            for i in 0..(sr * 3 / 10) {
                let x = i as f32 / sr as f32;
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
                buf[t0 + i] += (std::f32::consts::TAU * 55.0 * x).sin() * (-x * 25.0).exp() * 0.7;
                buf[t0 + sr / 2 + i] += noise * (-x * 35.0).exp() * 0.35;
            }
            for (k, f) in [(0usize, 65.41f32), (1, 98.0)] {
                for i in 0..(sr * 45 / 100) {
                    let x = i as f32 / sr as f32;
                    buf[t0 + k * sr / 2 + i] +=
                        (std::f32::consts::TAU * f * x).sin() * 0.25 * (1.0 - x * 2.0).max(0.0);
                }
            }
            for f in [261.6f32, 329.6, 392.0] {
                for i in 0..sr {
                    let x = i as f32 / sr as f32;
                    buf[t0 + i] += (std::f32::consts::TAU * f * x).sin() * 0.05;
                }
            }
        }
        let wav = dir.path().join("referencia.wav");
        accordo_interop::write_wav(&wav, &buf, &buf, sr as u32).unwrap();
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);
        let job = s
            .prepare_learning(track, clip, "Base", "Prueba", 1, 0.5)
            .unwrap();
        let r = job.run().unwrap();
        // 9 s a 1 s por compás: nueve compases completos (el último en silencio).
        assert_eq!(r.report.bars_analyzed, 9);
        assert!(r.pattern.validate().is_ok());
        assert_eq!(r.pattern.source.as_deref(), Some("referencia.wav"));
        let kicks: Vec<u32> = r
            .pattern
            .percussion
            .iter()
            .filter(|h| h.key == 36)
            .map(|h| h.at)
            .collect();
        assert!(kicks.contains(&0), "{:?}", r.pattern.percussion);
        // Un clip de menos de dos compases no se puede analizar.
        let short = dir.path().join("corto.wav");
        accordo_interop::write_wav(&short, &buf[..sr], &buf[..sr], sr as u32).unwrap();
        let v = s.import_audio(&short).unwrap();
        let t = v.tracks.last().unwrap();
        assert_eq!(
            s.prepare_learning(t.id, t.clips[0].id, "x", "x", 1, 0.5)
                .err()
                .unwrap()
                .code,
            "style.too_short"
        );
    }

    /// Escribe a mano un borrador retirado en la biblioteca y devuelve su ruta.
    fn dir_pattern(s: &Session, id: Uuid) -> PathBuf {
        let mut p = test_pattern(
            "Borrador ACCORDO",
            "Pasillo",
            accordo_domain::TimeSignature::new(3, 4).unwrap(),
        );
        p.id = id;
        let path = s.patterns_dir().join(format!("{id}.json"));
        fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(s.list_patterns().iter().all(|q| q.id != id), "oculto");
        path
    }

    #[test]
    fn installs_unvalidated_drafts_without_overwriting_edits() {
        let (_dir, s) = session();
        let r = s.install_drafts().unwrap();
        assert_eq!(r.added.len(), 12);
        assert!(r.kept.is_empty());
        assert!(r.without.is_empty());
        let lib = s.list_patterns();
        assert_eq!(lib.len(), 12);
        assert!(lib.iter().all(|p| p.source.is_some()));
        assert!(lib.iter().all(|p| !p.validated && p.genre_id.is_some()));
        // Un borrador editado se conserva al volver a instalarlos.
        let mut edited = lib.iter().find(|p| p.genre == "Albazo").unwrap().clone();
        edited.notes = "Revisado por mí".into();
        s.save_pattern(&edited).unwrap();
        let r = s.install_drafts().unwrap();
        assert!(r.added.is_empty());
        assert_eq!(r.kept.len(), 12);
        let lib = s.list_patterns();
        assert_eq!(lib.len(), 12);
        assert_eq!(
            lib.iter().find(|p| p.id == edited.id).unwrap().notes,
            "Revisado por mí"
        );
        // Uno borrado vuelve.
        s.delete_pattern(edited.id).unwrap();
        assert_eq!(s.install_drafts().unwrap().added, vec!["Albazo"]);
        // Un borrador escrito a mano que quedó en la biblioteca se borra.
        let retired = dir_pattern(&s, accordo_style::drafts::RETIRED[0]);
        assert!(retired.exists());
        s.install_drafts().unwrap();
        assert!(!retired.exists());
    }

    #[test]
    fn identifies_the_rhythm_of_a_clip_and_explains_it() {
        // 12 s de un 3/4 a 150: bombo en el 1 y caja en el 2 y el 3.
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Identificar").unwrap();
        let sr = 44_100usize;
        let beat = sr * 60 / 150;
        let mut buf = vec![0.0f32; sr * 12];
        let mut seed = 3u32;
        let mut b = 0;
        while (b + 1) * beat < buf.len() {
            let t0 = b * beat;
            for i in 0..(sr / 5).min(buf.len() - t0) {
                let x = i as f32 / sr as f32;
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
                buf[t0 + i] += if b % 3 == 0 {
                    (std::f32::consts::TAU * 55.0 * x).sin() * (-x * 25.0).exp() * 0.8
                } else {
                    noise * (-x * 35.0).exp() * 0.4
                };
            }
            b += 1;
        }
        let wav = dir.path().join("cancion.wav");
        accordo_interop::write_wav(&wav, &buf, &buf, sr as u32).unwrap();
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);
        // Sin plantillas no hay con qué comparar.
        assert_eq!(
            s.prepare_identification(track, clip).err().unwrap().code,
            "style.no_patterns"
        );
        let sig = |n, d| accordo_domain::TimeSignature::new(n, d).unwrap();
        let drum = |at, key| accordo_style::DrumHit {
            at,
            dur: 240,
            key,
            velocity: 100,
        };
        let mut waltz = accordo_style::RhythmPattern::new("Base", "Pasillo", sig(3, 4), 1);
        waltz.percussion = vec![drum(0, 36), drum(960, 38), drum(1920, 38)];
        let mut march = accordo_style::RhythmPattern::new("Base", "Pasacalle", sig(2, 4), 1);
        march.percussion = vec![drum(0, 36), drum(960, 38)];
        s.save_pattern(&waltz).unwrap();
        s.save_pattern(&march).unwrap();
        let r = s
            .prepare_identification(track, clip)
            .unwrap()
            .run()
            .unwrap();
        assert_eq!(r.source, "cancion.wav");
        let best = &r.identification.candidates[0];
        assert_eq!(best.pattern_id, waltz.id, "{:#?}", r.identification.summary);
        assert!((best.pulse_bpm - 150.0).abs() < 8.0, "{}", best.pulse_bpm);
        assert!(r.identification.summary[1].contains("Pasillo"));
        assert!(best.explanation.iter().any(|e| e.starts_with("Bombo:")));
    }

    #[test]
    fn registered_songs_keep_their_owner_and_arranger_needs_an_arrangement() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Obra registrada").unwrap();
        let wav = dir.path().join("La Guaneña.wav");
        write_melody(
            &wav,
            44_100,
            &[(0.5, 0.48, 69), (1.0, 0.48, 71), (1.5, 0.9, 72)],
            3.0,
        );
        let v = s.import_audio(&wav).unwrap();
        let (track, clip, asset) = (
            v.tracks[0].id,
            v.tracks[0].clips[0].id,
            v.tracks[0].clips[0].asset_id,
        );
        assert!(!v.registered);
        // El usuario declara la obra registrada (autor conocido) para la grabación.
        let source = RightsRecord {
            id: Uuid::new_v4(),
            subject: RightsSubject::Asset(asset),
            layer: RightsLayer::Composition,
            status: RightsStatus::Protected { permission: None },
            attribution: Some("Autor Registrado".into()),
            source: None,
            notes: None,
            locked: false,
        };
        s.execute(Command::AddRights {
            record: source.clone(),
        })
        .unwrap();
        // Pasarla a partitura: el propietario queda bloqueado en la pista nueva.
        let job = s.prepare_transcription(track, clip).unwrap();
        let detected = job
            .run(&transcription_options("strings.violin", true, true).unwrap())
            .unwrap();
        let r = s
            .apply_transcription(&job, &detected, "strings.violin")
            .unwrap();
        let v = r.project;
        assert!(v.registered && !v.has_arrangement);
        let new = r.track_id.unwrap();
        let locked = v
            .rights
            .iter()
            .find(|x| x.locked && x.subject == RightsSubject::Track(new))
            .unwrap()
            .clone();
        assert_eq!(locked.attribution.as_deref(), Some("Autor Registrado"));
        let owner = v.contributors.iter().find(|c| c.locked).unwrap().clone();
        assert_eq!(
            (owner.name.as_str(), owner.role),
            ("Autor Registrado", accordo_domain::Role::Composer)
        );

        // No se puede cambiar ni quitar al propietario.
        let code = |r: ApiResult<ProjectView>| r.unwrap_err().code;
        let renamed = RightsRecord {
            attribution: Some("Otra persona".into()),
            ..locked.clone()
        };
        assert_eq!(
            code(s.execute(Command::UpdateRights { record: renamed })),
            "rights.owner_locked"
        );
        assert_eq!(
            code(s.execute(Command::RemoveRights { id: locked.id })),
            "rights.owner_locked"
        );
        assert_eq!(
            code(s.execute(Command::RemoveContributor { id: owner.id })),
            "rights.owner_locked"
        );
        let composer = accordo_domain::Contributor {
            id: Uuid::new_v4(),
            name: "Yo".into(),
            role: accordo_domain::Role::Composer,
            declared_by_user: true,
            locked: false,
        };
        assert_eq!(
            code(s.execute(Command::AddContributor {
                contributor: composer
            })),
            "rights.owner_locked"
        );
        // Tampoco dentro de un lote.
        let batch = Command::Batch {
            label: "x".into(),
            commands: vec![
                Command::SetTitle {
                    title: "Nuevo".into(),
                },
                Command::RemoveRights { id: locked.id },
            ],
        };
        assert_eq!(code(s.execute(batch)), "rights.owner_locked");
        // El estado sí se puede cambiar (p. ej. al obtener un permiso).
        let licensed = RightsRecord {
            status: RightsStatus::Protected {
                permission: Some("Licencia de sincronización".into()),
            },
            ..locked.clone()
        };
        s.execute(Command::UpdateRights { record: licensed })
            .unwrap();

        // Arreglista: solo si hay arreglo.
        let arranger = || accordo_domain::Contributor {
            id: Uuid::new_v4(),
            name: "Yo".into(),
            role: accordo_domain::Role::Arranger,
            declared_by_user: true,
            locked: false,
        };
        assert_eq!(
            code(s.execute(Command::AddContributor {
                contributor: arranger()
            })),
            "rights.arranger_without_arrangement"
        );
        let picks: Vec<ChordPick> = s
            .suggest_chords(new, 1)
            .unwrap()
            .chords
            .iter()
            .map(|c| ChordPick {
                start: c.start.0,
                end: c.end.0,
                degree: c.degree,
            })
            .collect();
        let v = s
            .apply_accompaniment(
                new,
                &picks,
                "strings.guitar",
                accordo_analysis::harmony::Style::Sustained,
            )
            .unwrap();
        assert!(v.has_arrangement);
        // El acompañamiento también lleva al propietario bloqueado.
        let acc = v.tracks.last().unwrap().id;
        assert!(
            v.rights
                .iter()
                .any(|x| x.locked && x.subject == RightsSubject::Track(acc))
        );
        s.execute(Command::AddContributor {
            contributor: arranger(),
        })
        .unwrap();
        // Deshacer sigue funcionando aunque los registros estén bloqueados.
        for _ in 0..4 {
            s.undo().unwrap();
        }
        let v = s.view().unwrap();
        assert!(!v.registered);
    }

    #[test]
    fn own_songs_have_no_owner_restrictions() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Mía").unwrap();
        let c = accordo_domain::Contributor {
            id: Uuid::new_v4(),
            name: "Yo".into(),
            role: accordo_domain::Role::Arranger,
            declared_by_user: true,
            locked: false,
        };
        s.execute(Command::AddContributor {
            contributor: c.clone(),
        })
        .unwrap();
        s.execute(Command::RemoveContributor { id: c.id }).unwrap();
        let composer = accordo_domain::Contributor {
            role: accordo_domain::Role::Composer,
            id: Uuid::new_v4(),
            ..c
        };
        s.execute(Command::AddContributor {
            contributor: composer,
        })
        .unwrap();
    }

    #[test]
    fn musicxml_authors_become_locked_owners() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Importada").unwrap();
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0"><identification><creator type="composer">Compositora X</creator><creator type="lyricist">Letrista Y</creator></identification>
<part-list><score-part id="P1"><part-name>Violín</part-name></score-part></part-list>
<part id="P1"><measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>
<note><pitch><step>A</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note></measure></part></score-partwise>"#;
        let path = dir.path().join("obra.musicxml");
        std::fs::write(&path, xml).unwrap();
        let v = s.import_score(&path).unwrap();
        assert!(v.registered);
        let names: Vec<(&str, accordo_domain::Role, bool)> = v
            .contributors
            .iter()
            .map(|c| (c.name.as_str(), c.role, c.locked))
            .collect();
        assert!(names.contains(&("Compositora X", accordo_domain::Role::Composer, true)));
        assert!(names.contains(&("Letrista Y", accordo_domain::Role::Lyricist, true)));
        let lyr = v
            .rights
            .iter()
            .find(|r| r.layer == RightsLayer::Lyrics)
            .unwrap();
        assert!(lyr.locked && lyr.attribution.as_deref() == Some("Letrista Y"));
    }

    #[test]
    fn second_voice_and_auto_arrangement_explain_their_choices() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Arreglo").unwrap();
        // 6/8 tiene la misma duración de compás que 3/4 (2880 tics).
        let six = accordo_domain::TimeSignature::new(6, 8).unwrap();
        s.execute(Command::SetMeter {
            bar: 0,
            signature: six,
        })
        .unwrap();
        s.execute(Command::SetKey {
            change: accordo_domain::KeyChange {
                at: Tick(0),
                key: accordo_domain::KeySignature::new(2, accordo_domain::Mode::Major).unwrap(),
                confidence: None,
            },
        })
        .unwrap();
        let v = s.add_instrument_track("strings.violin").unwrap();
        let track = v.tracks[0].id;
        let notes = [
            (0u64, 960u64, Step::A, 0i8, 4i8),
            (960, 960, Step::B, 0, 4),
            (1920, 960, Step::C, 1, 5),
            (2880, 2880, Step::D, 0, 5),
        ];
        for (st, d, step, alt, oct) in notes {
            let n = accordo_domain::NoteEvent::new(
                Tick(st),
                Tick(d),
                SpelledPitch::new(step, alt, oct).unwrap(),
            )
            .unwrap();
            s.execute(Command::InsertNote { track, note: n }).unwrap();
        }
        // Segunda voz sola.
        let r = s
            .second_voice(
                track,
                accordo_style::arrange::VoiceInterval::ThirdBelow,
                "andean.requinto",
            )
            .unwrap();
        assert!(r.project.has_arrangement);
        assert!(
            r.report[0].contains("terceras por debajo") && r.report[0].contains("Requinto"),
            "{:?}",
            r.report
        );
        assert_eq!(r.project.undo_label.as_deref(), Some("cmd.second_voice"));
        s.undo().unwrap();
        // Arreglo automático de albazo: requinto, guitarra con bordones y sin percusión.
        let mut pat = test_pattern("Base", "Albazo", six);
        pat.percussion.clear();
        s.save_pattern(&pat).unwrap();
        let r = s
            .auto_arrange(&AutoArrangeRequest {
                melody: track,
                pattern: pat.id,
                second_voice: Some(accordo_style::arrange::VoiceInterval::ThirdBelow),
            })
            .unwrap();
        let text = r.report.join("\n");
        assert!(text.contains("tu descripción de «Albazo»"), "{text}");
        assert!(text.contains("no está validada"), "{text}");
        assert!(text.contains("La melodía la toca Requinto"), "{text}");
        assert!(text.contains("bordones"), "{text}");
        assert!(text.contains("Sin percusión"), "{text}");
        // La-Si-Do♯ encaja sobre La mayor (V) y el Re final es la tónica.
        assert!(
            text.contains("Acordes calculados de la melodía, uno por compás: V – I."),
            "{text}"
        );
        assert_eq!(r.project.undo_label.as_deref(), Some("cmd.auto_arrange"));
        let names: Vec<&str> = r.project.tracks.iter().map(|t| t.name.as_str()).collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with("Segunda voz — Requinto")),
            "{names:?}"
        );
        assert!(
            !names.iter().any(|n| n.starts_with("Percusión")),
            "{names:?}"
        );
        assert!(r.project.tracks.iter().any(|t| t.instrument_id.as_deref() == Some("andean.requinto") && t.note_count == 4));
        assert!(r.project.has_arrangement);
        assert_eq!(s.undo().unwrap().tracks.len(), 1);
    }

    #[test]
    fn detected_notes_are_quantized_spelled_and_deduplicated() {
        use accordo_ai::transcribe::DetectedNote;
        let p = Project::new("Q", 0).unwrap(); // 120 BPM, Do mayor
        let part = accordo_domain::instruments::instrument("keys.piano")
            .unwrap()
            .new_part();
        let d = |s: f64, e: f64, midi: u8| DetectedNote {
            start_seconds: s,
            end_seconds: e,
            midi,
            amplitude: 0.7,
        };
        let notes = detected_to_notes(
            &p,
            &part,
            &[
                d(0.02, 0.49, 61), // Do♯4 casi en la negra 3 (offset 1 s)
                d(0.26, 0.40, 61), // misma altura solapada: corta la anterior
                d(0.26, 0.30, 61), // duplicado en el mismo instante: se descarta
                d(0.0, 0.01, 48),  // muy corta: dura al menos una semicorchea; pentagrama inferior
            ],
            1.0,
        );
        let v: Vec<(u64, u64, String, u8)> = notes
            .iter()
            .map(|n| (n.start.0, n.duration.0, n.pitch.to_string(), n.staff))
            .collect();
        assert_eq!(
            v,
            vec![
                (1920, 240, "C3".into(), 1),
                (1920, 480, "C#4".into(), 0),
                (2400, 240, "C#4".into(), 0),
            ]
        );
    }

    #[test]
    fn peaks_are_cached_on_disk() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Picos").unwrap();
        let wav = dir.path().join("p.wav");
        write_sine(&wav, 48_000, 1.0);
        let v = s.import_audio(&wav).unwrap();
        let asset = v.tracks[0].clips[0].asset_id;
        assert_eq!(v.sample_rate, 48_000);
        assert_eq!(v.tracks[0].clips[0].length_frames, 48_000);
        let p = s.asset_peaks(asset).unwrap();
        assert_eq!(p.min.len(), 48_000usize.div_ceil(FRAMES_PER_PEAK as usize));
        assert!(
            p.max.iter().copied().max().unwrap() >= 62,
            "seno de amplitud 0,5"
        );
        let cache = PathBuf::from(&v.path).join("cache");
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        // Reabrir: se leen de la caché aunque falte el medio original.
        s.save().unwrap();
        s.close_project().unwrap();
        let r = s.open_project(Path::new(&v.path)).unwrap();
        let media = PathBuf::from(&v.path).join("media");
        for e in fs::read_dir(&media).unwrap() {
            fs::remove_file(e.unwrap().path()).unwrap();
        }
        assert_eq!(s.asset_peaks(asset).unwrap(), p);
        assert_eq!(
            r.project.missing_media.len(),
            0,
            "se comprobó antes de borrar"
        );
        assert!(s.asset_peaks(Uuid::new_v4()).is_err());
    }

    #[test]
    fn instrument_tracks_and_score() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Partitura").unwrap();
        let catalog = s.instrument_catalog();
        assert!(
            catalog
                .iter()
                .any(|i| i.id == "andean.quena" && i.needs_validation)
        );
        assert!(
            catalog
                .iter()
                .any(|i| i.id == "woodwinds.clarinet_bb" && i.transposing)
        );
        let v = s.add_instrument_track("andean.quena").unwrap();
        let track = v.tracks[0].id;
        assert_eq!(v.tracks[0].name, "Quena");
        assert_eq!(v.tracks[0].instrument_id.as_deref(), Some("andean.quena"));
        let note = accordo_domain::NoteEvent::new(
            accordo_domain::Tick(0),
            accordo_domain::Tick(960),
            accordo_domain::SpelledPitch::new(Step::A, 0, 4).unwrap(),
        )
        .unwrap();
        s.execute(Command::InsertNote {
            track,
            note: note.clone(),
        })
        .unwrap();
        let report = s.practice_report(track).unwrap();
        assert_eq!(report.note_count, 1);
        assert_eq!(report.instrument_range, Some((67, 98)));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["recommendations"][0]["code"], "unvalidated_instrument");
        assert_eq!(json["noteCount"], 1);
        let score = s.score_view(track).unwrap();
        assert_eq!(score.notes, vec![note.clone()]);
        assert_eq!(score.measure_bounds.len(), 5);
        assert!(score.mei.contains(&format!("n{}_0", note.id.simple())));
        assert_eq!((score.low, score.high), (Some(67), Some(98)));
        assert_eq!(score.written_key_fifths, 0);
        let v = s.add_instrument_track("woodwinds.clarinet_bb").unwrap();
        let clar = s.score_view(v.tracks[1].id).unwrap();
        assert_eq!(
            clar.written_key_fifths, 2,
            "Do mayor de concierto → Re mayor escrito"
        );
        assert_eq!(clar.transposition, accordo_domain::Interval::new(-1, -2));
        s.undo().unwrap();
        assert_eq!(
            s.add_instrument_track("no.existe").unwrap_err().code,
            "session.unknown_instrument"
        );
        // Una pista de audio no tiene partitura.
        let wav = dir.path().join("a.wav");
        write_sine(&wav, 48_000, 0.1);
        let v = s.import_audio(&wav).unwrap();
        assert_eq!(
            s.score_view(v.tracks[1].id).unwrap_err().code,
            "domain.track_has_no_part"
        );
    }

    #[test]
    fn written_notes_sound_at_the_right_time_and_pitch() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Suena").unwrap();
        s.execute(Command::SetTempo {
            at: accordo_domain::Tick(0),
            bpm: 60.0,
        })
        .unwrap();
        let v = s.add_instrument_track("andean.quena").unwrap();
        let track = v.tracks[0].id;
        // La4 de 1 s que empieza en el pulso 2 (1 s a 60 BPM).
        let note = accordo_domain::NoteEvent::new(
            accordo_domain::Tick(960),
            accordo_domain::Tick(960),
            accordo_domain::SpelledPitch::new(Step::A, 0, 4).unwrap(),
        )
        .unwrap();
        s.execute(Command::InsertNote { track, note }).unwrap();
        assert!((s.transport().unwrap().length_seconds - 2.0).abs() < 1e-6);
        let o = s.open.as_ref().unwrap();
        let g = build_graph(&o.project, o.pkg.root(), 48_000, &mut HashMap::new());
        let out = g.render_all();
        assert!(
            out.left[..48_000].iter().all(|&x| x == 0.0),
            "silencio en el primer segundo"
        );
        let seg = &out.left[52_800..91_200];
        let crossings = seg.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let f = crossings as f32 * 48_000.0 / seg.len() as f32;
        assert!((f - 440.0).abs() < 3.0, "{f}");
        assert_eq!(timbre_for("andean.charango"), Timbre::Pluck);
        assert_eq!(timbre_for("strings.violin"), Timbre::Bowed);
        assert_eq!(timbre_for("keys.piano"), Timbre::Keys);
    }

    #[test]
    fn midi_roundtrip_and_wav_export() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Intercambio").unwrap();
        let v = s.add_instrument_track("andean.charango").unwrap();
        let track = v.tracks[0].id;
        let note = accordo_domain::NoteEvent::new(
            accordo_domain::Tick(0),
            accordo_domain::Tick(960),
            accordo_domain::SpelledPitch::new(Step::E, 0, 5).unwrap(),
        )
        .unwrap();
        s.execute(Command::InsertNote { track, note }).unwrap();
        let mid = dir.path().join("x.mid");
        s.export_midi(&mid).unwrap();
        let wav = dir.path().join("x.wav");
        let secs = s.export_wav(&wav).unwrap();
        assert!(secs > 0.5 && secs < 1.0, "{secs}");
        assert!(hound::WavReader::open(&wav).unwrap().duration() > 0);
        // Importar en otro proyecto: una sola acción deshacible.
        s.create_project(dir.path(), "Destino").unwrap();
        assert_eq!(
            s.export_wav(&dir.path().join("vacio.wav"))
                .unwrap_err()
                .code,
            "export.empty"
        );
        let v = s.import_midi(&mid).unwrap();
        assert_eq!(v.tracks.len(), 1);
        assert_eq!(v.tracks[0].note_count, 1);
        assert_eq!(
            v.rights.len(),
            1,
            "procedencia del MIDI registrada como desconocida"
        );
        assert_eq!(v.undo_label.as_deref(), Some("cmd.import_midi"));
        let v = s.undo().unwrap();
        assert!(v.tracks.is_empty() && v.rights.is_empty());
        // MusicXML: exportar y volver a importar en un proyecto nuevo.
        s.redo().unwrap();
        let xml = dir.path().join("x.musicxml");
        s.export_musicxml(&xml).unwrap();
        s.create_project(dir.path(), "Desde MusicXML").unwrap();
        let v = s.import_score(&xml).unwrap();
        assert_eq!(v.tracks.len(), 1);
        assert_eq!(
            v.tracks[0].instrument_id.as_deref(),
            Some("andean.charango")
        );
        assert_eq!(v.undo_label.as_deref(), Some("cmd.import_musicxml"));
        let txt = dir.path().join("x.txt");
        fs::write(&txt, b"hola").unwrap();
        assert_eq!(
            s.import_score(&txt).unwrap_err().code,
            "interop.unsupported"
        );
        let bad = dir.path().join("malo.mid");
        fs::write(&bad, b"no").unwrap();
        assert_eq!(
            s.import_midi(&bad).unwrap_err().code,
            "interop.invalid_midi"
        );
    }

    #[test]
    fn transpose_project_and_change_instrument() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Transponer").unwrap();
        s.execute(Command::SetKey {
            change: accordo_domain::KeyChange {
                at: accordo_domain::Tick(0),
                key: accordo_domain::KeySignature::new(7, accordo_domain::Mode::Major).unwrap(),
                confidence: None,
            },
        })
        .unwrap();
        let v = s.add_instrument_track("andean.quena").unwrap();
        let track = v.tracks[0].id;
        let note = accordo_domain::NoteEvent::new(
            accordo_domain::Tick(0),
            accordo_domain::Tick(960),
            accordo_domain::SpelledPitch::new(Step::C, 1, 5).unwrap(),
        )
        .unwrap();
        s.execute(Command::InsertNote { track, note }).unwrap();
        // Do♯ mayor + segunda mayor → Mi♭ mayor (no Re♯ mayor con 9 sostenidos).
        let v = s
            .transpose_project(accordo_domain::Interval::MAJOR_SECOND)
            .unwrap();
        assert_eq!(v.key_fifths, -3);
        assert_eq!(v.undo_label.as_deref(), Some("cmd.transpose_project"));
        let score = s.score_view(track).unwrap();
        assert_eq!(score.notes[0].pitch.to_string(), "Eb5");
        // Cambiar a violín una octava abajo.
        let v = s.change_instrument(track, "strings.violin", -1).unwrap();
        assert_eq!(v.tracks[0].instrument_id.as_deref(), Some("strings.violin"));
        assert_eq!(v.tracks[0].name, "Violín");
        assert_eq!(
            s.score_view(track).unwrap().notes[0].pitch.to_string(),
            "Eb4"
        );
        let v = s.undo().unwrap();
        assert_eq!(v.tracks[0].instrument_id.as_deref(), Some("andean.quena"));
        assert_eq!(
            v.tracks[0].name, "Quena",
            "deshacer también restaura el nombre"
        );
        assert!(s.change_instrument(track, "strings.violin", 9).is_err());
    }

    #[test]
    fn analysis_reports_key_with_alternatives() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Análisis").unwrap();
        assert!(
            s.analyze().unwrap().is_empty(),
            "sin material no hay resultados"
        );
        let v = s.add_instrument_track("andean.quena").unwrap();
        let track = v.tracks[0].id;
        for (i, (step, alter, dur)) in [
            (Step::E, 0, 1920),
            (Step::G, 0, 960),
            (Step::B, 0, 960),
            (Step::D, 1, 480),
            (Step::E, 0, 1920),
            (Step::A, 0, 480),
            (Step::F, 1, 480),
        ]
        .into_iter()
        .enumerate()
        {
            let note = accordo_domain::NoteEvent::new(
                accordo_domain::Tick(i as u64 * 1920),
                accordo_domain::Tick(dur),
                accordo_domain::SpelledPitch::new(step, alter, 5).unwrap(),
            )
            .unwrap();
            s.execute(Command::InsertNote { track, note }).unwrap();
        }
        let wav = dir.path().join("a.wav");
        write_sine(&wav, 48_000, 5.0);
        s.import_audio(&wav).unwrap();
        let r = s.analyze().unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(
            r[0].keys[0].key,
            accordo_domain::KeySignature::new(1, accordo_domain::Mode::Minor).unwrap(),
            "Mi menor"
        );
        assert_eq!(r[0].keys.len(), 3);
        assert!(r[1].seconds > 4.9 && r[1].track_id.is_some());
    }

    #[test]
    fn process_clip_tempo_pitch_and_varispeed() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Proceso").unwrap();
        let wav = dir.path().join("a.wav");
        write_sine(&wav, 48_000, 2.0);
        let v = s.import_audio(&wav).unwrap();
        let (track, clip) = (v.tracks[0].id, v.tracks[0].clips[0].id);
        // Tempo 1,25× → dura 1,6 s; mismo clip, medio nuevo; derechos copiados.
        let v = s.process_clip(track, clip, "stretch", 1.25, 0.0).unwrap();
        assert_eq!(v.tracks[0].clips[0].id, clip);
        assert_eq!(v.tracks[0].clips[0].length_frames, 76_800);
        assert_eq!(v.rights.len(), 2);
        assert_eq!(v.undo_label.as_deref(), Some("cmd.process_clip"));
        let o = s.open.as_ref().unwrap();
        assert_eq!(o.project.assets.len(), 2, "el original se conserva");
        // Deshacer recupera el clip original.
        let v = s.undo().unwrap();
        assert_eq!(v.tracks[0].clips[0].length_frames, 96_000);
        let v = s.process_clip(track, clip, "varispeed", 2.0, 0.0).unwrap();
        assert_eq!(v.tracks[0].clips[0].length_frames, 48_000);
        assert_eq!(
            s.process_clip(track, clip, "otro", 1.0, 0.0)
                .unwrap_err()
                .code,
            "audio.invalid_mode"
        );
        assert!(s.process_clip(track, clip, "stretch", 9.0, 0.0).is_err());
    }

    #[test]
    fn dynamics_and_articulations_shape_playback() {
        use accordo_domain::{Articulation, Dynamic, NoteEvent, SpelledPitch, Tick};
        let mut p = Project::new("Interpretación", 0).unwrap();
        let mut part = accordo_domain::instruments::instrument("andean.quena")
            .unwrap()
            .new_part();
        let pitch = SpelledPitch::new(Step::A, 0, 4).unwrap();
        let mut a = NoteEvent::new(Tick(0), Tick(960), pitch).unwrap();
        a.dynamic = Some(Dynamic::P);
        let mut b = NoteEvent::new(Tick(960), Tick(960), pitch).unwrap();
        b.articulations = vec![Articulation::Staccato, Articulation::Accent];
        let mut c = NoteEvent::new(Tick(1920), Tick(960), pitch).unwrap();
        c.dynamic = Some(Dynamic::Ff);
        for n in [a, b, c] {
            part.insert_note(n);
        }
        let notes = performed_notes(&p, &part, 48_000);
        assert!((notes[0].velocity - 49.0 / 127.0).abs() < 1e-6, "piano");
        assert!(
            (notes[1].velocity - 65.0 / 127.0).abs() < 1e-6,
            "piano + acento"
        );
        assert_eq!(notes[1].length, 12_000, "staccato: media negra a 120 BPM");
        assert!(
            (notes[2].velocity - 112.0 / 127.0).abs() < 1e-6,
            "fortissimo"
        );
        p.tracks.clear();
    }

    #[test]
    fn import_rejects_non_audio() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Audio").unwrap();
        let fake = dir.path().join("virus.wav");
        fs::write(&fake, b"MZ not really audio").unwrap();
        assert_eq!(s.import_audio(&fake).unwrap_err().code, "audio.unsupported");
        let txt = dir.path().join("notas.txt");
        fs::write(&txt, b"hola").unwrap();
        assert_eq!(s.import_audio(&txt).unwrap_err().code, "audio.unsupported");
        // Nada se copió al proyecto.
        let media = PathBuf::from(&s.project_view().unwrap().unwrap().path).join("media");
        assert_eq!(fs::read_dir(media).unwrap().count(), 0);
    }

    #[test]
    fn graph_follows_mix_changes_and_missing_media() {
        let (dir, mut s) = session();
        s.create_project(dir.path(), "Mezcla").unwrap();
        let wav = dir.path().join("a.wav");
        write_sine(&wav, 48_000, 0.1);
        let v = s.import_audio(&wav).unwrap();
        let id = v.tracks[0].id;
        s.execute(Command::SetTrackMix {
            id,
            mix: accordo_domain::TrackMix {
                volume_db: 0.0,
                pan: 0.0,
                mute: true,
                solo: false,
            },
        })
        .unwrap();
        let o = s.open.as_ref().unwrap();
        let g = build_graph(&o.project, o.pkg.root(), 48_000, &mut HashMap::new());
        assert_eq!(g.render_all().peak(), 0.0, "pista silenciada");
        // Sin el archivo y sin caché, el clip se omite sin fallar.
        let media = o.pkg.root().join(&o.project.assets[0].relative_path);
        fs::remove_file(media).unwrap();
        let g = build_graph(&o.project, o.pkg.root(), 44_100, &mut HashMap::new());
        assert!(g.tracks[0].clips.is_empty());
    }

    #[test]
    fn transport_without_device_is_reported() {
        let (dir, mut s) = session();
        assert!(!s.transport().unwrap().available);
        s.create_project(dir.path(), "T").unwrap();
        let wav = dir.path().join("dos.wav");
        write_sine(&wav, 44_100, 2.0);
        s.import_audio(&wav).unwrap();
        // Sin motor iniciado, la duración se calcula desde el proyecto.
        assert!((s.transport().unwrap().length_seconds - 2.0).abs() < 1e-3);
        match s.play() {
            Ok(t) => assert!(t.available),
            Err(e) => assert!(
                e.code == "audio.no_device" || e.code == "audio.device",
                "{}",
                e.code
            ),
        }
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
