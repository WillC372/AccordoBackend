//! Capa de composición de la aplicación de escritorio: expone la sesión a la
//! interfaz mediante comandos IPC tipados y lanza el autoguardado.

pub mod session;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accordo_domain::Command;
use accordo_store::VersionInfo;
use serde::Serialize;
use session::{
    ApiError, ApiResult, OpenResult, ProjectView, RecentProject, Session, TransportView,
};
use tauri::{Manager, State};
use uuid::Uuid;

/// Intervalo de autoguardado (RF-PRJ-02: pérdida máxima de 30 s).
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(15);

type Shared = Arc<Mutex<Session>>;

/// Banco SoundFont incluido (GeneralUser GS, ver docs/licencias.md).
const SOUNDFONT: &str = "GeneralUser-GS.sf2";

fn lock<'a>(state: &'a State<'_, Shared>) -> ApiResult<std::sync::MutexGuard<'a, Session>> {
    state.lock().map_err(|_| ApiError {
        code: "session.poisoned".into(),
        message: "internal state lock poisoned".into(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: &'static str,
    os: &'static str,
    arch: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

#[tauri::command]
fn create_project(
    state: State<'_, Shared>,
    parent_dir: String,
    title: String,
) -> ApiResult<ProjectView> {
    lock(&state)?.create_project(&PathBuf::from(parent_dir), &title)
}

#[tauri::command]
fn open_project(state: State<'_, Shared>, path: String) -> ApiResult<OpenResult> {
    lock(&state)?.open_project(&PathBuf::from(path))
}

#[tauri::command]
fn apply_recovery(state: State<'_, Shared>) -> ApiResult<ProjectView> {
    lock(&state)?.apply_recovery()
}

#[tauri::command]
fn discard_recovery(state: State<'_, Shared>) -> ApiResult<()> {
    lock(&state)?.discard_recovery()
}

#[tauri::command]
fn close_project(state: State<'_, Shared>) -> ApiResult<()> {
    lock(&state)?.close_project()
}

#[tauri::command]
fn current_project(state: State<'_, Shared>) -> ApiResult<Option<ProjectView>> {
    lock(&state)?.project_view()
}

#[tauri::command]
fn execute(state: State<'_, Shared>, command: Command) -> ApiResult<ProjectView> {
    lock(&state)?.execute(command)
}

#[tauri::command]
fn undo(state: State<'_, Shared>) -> ApiResult<ProjectView> {
    lock(&state)?.undo()
}

#[tauri::command]
fn redo(state: State<'_, Shared>) -> ApiResult<ProjectView> {
    lock(&state)?.redo()
}

#[tauri::command]
fn save_project(state: State<'_, Shared>) -> ApiResult<ProjectView> {
    lock(&state)?.save()
}

#[tauri::command]
fn create_version(state: State<'_, Shared>, name: String) -> ApiResult<VersionInfo> {
    lock(&state)?.create_version(&name)
}

#[tauri::command]
fn list_versions(state: State<'_, Shared>) -> ApiResult<Vec<VersionInfo>> {
    lock(&state)?.list_versions()
}

#[tauri::command]
fn restore_version(state: State<'_, Shared>, id: Uuid) -> ApiResult<ProjectView> {
    lock(&state)?.restore_version(id)
}

#[tauri::command]
fn export_check(
    state: State<'_, Shared>,
    purpose: accordo_domain::ExportPurpose,
) -> ApiResult<accordo_domain::ExportDecision> {
    lock(&state)?.export_check(purpose)
}

/// Importar decodifica el archivo completo: se ejecuta fuera del hilo principal.
#[tauri::command]
async fn import_audio(state: State<'_, Shared>, path: String) -> ApiResult<ProjectView> {
    lock(&state)?.import_audio(&PathBuf::from(path))
}

#[tauri::command]
async fn audio_play(state: State<'_, Shared>) -> ApiResult<TransportView> {
    lock(&state)?.play()
}

#[tauri::command]
fn audio_pause(state: State<'_, Shared>) -> ApiResult<TransportView> {
    lock(&state)?.pause()
}

#[tauri::command]
fn audio_stop(state: State<'_, Shared>) -> ApiResult<TransportView> {
    lock(&state)?.stop()
}

#[tauri::command]
async fn audio_seek(state: State<'_, Shared>, seconds: f64) -> ApiResult<TransportView> {
    lock(&state)?.seek(seconds)
}

#[tauri::command]
async fn asset_peaks(state: State<'_, Shared>, asset_id: Uuid) -> ApiResult<session::PeaksView> {
    lock(&state)?.asset_peaks(asset_id)
}

#[tauri::command]
fn instrument_catalog(state: State<'_, Shared>) -> ApiResult<Vec<session::InstrumentView>> {
    Ok(lock(&state)?.instrument_catalog())
}

#[tauri::command]
fn add_instrument_track(state: State<'_, Shared>, instrument_id: String) -> ApiResult<ProjectView> {
    lock(&state)?.add_instrument_track(&instrument_id)
}

/// Transcribe un clip de audio a una pista nueva. El modelo se ejecuta en un
/// hilo aparte sin bloquear la sesión.
#[tauri::command]
async fn transcribe_clip(
    state: State<'_, Shared>,
    track_id: Uuid,
    clip_id: Uuid,
    instrument_id: String,
    ignore_weak: bool,
    instrument_range: bool,
) -> ApiResult<session::TranscriptionResult> {
    let options = session::transcription_options(&instrument_id, ignore_weak, instrument_range)?;
    let job = lock(&state)?.prepare_transcription(track_id, clip_id)?;
    let (job, notes) = tauri::async_runtime::spawn_blocking(move || {
        let notes = job.run(&options);
        (job, notes)
    })
    .await
    .map_err(|e| ApiError {
        code: "ai.model".into(),
        message: e.to_string(),
    })?;
    lock(&state)?.apply_transcription(&job, &notes?, &instrument_id)
}

/// Separa un clip en dos o cuatro fuentes (Spleeter) sin bloquear la sesión.
#[tauri::command]
async fn separate_clip(
    state: State<'_, Shared>,
    track_id: Uuid,
    clip_id: Uuid,
    mode: accordo_ai::separate::Mode,
) -> ApiResult<ProjectView> {
    let job = lock(&state)?.prepare_separation(track_id, clip_id, mode)?;
    let (job, stems) = tauri::async_runtime::spawn_blocking(move || {
        let stems = job.run();
        (job, stems)
    })
    .await
    .map_err(|e| ApiError {
        code: "ai.model".into(),
        message: e.to_string(),
    })?;
    lock(&state)?.apply_separation(&job, stems?)
}

#[tauri::command]
fn start_recording(
    state: State<'_, Shared>,
    play_along: bool,
) -> ApiResult<session::RecordingView> {
    lock(&state)?.start_recording(play_along)
}

#[tauri::command]
fn recording_status(state: State<'_, Shared>) -> ApiResult<session::RecordingView> {
    Ok(lock(&state)?.recording_status())
}

#[tauri::command]
fn stop_recording(state: State<'_, Shared>) -> ApiResult<ProjectView> {
    lock(&state)?.stop_recording()
}

#[tauri::command]
fn cancel_recording(state: State<'_, Shared>) -> ApiResult<()> {
    lock(&state)?.cancel_recording();
    Ok(())
}

#[tauri::command]
fn suggest_chords(
    state: State<'_, Shared>,
    track_id: Uuid,
    per_bar: u8,
) -> ApiResult<session::HarmonyView> {
    lock(&state)?.suggest_chords(track_id, per_bar)
}

#[tauri::command]
fn apply_accompaniment(
    state: State<'_, Shared>,
    track_id: Uuid,
    chords: Vec<session::ChordPick>,
    instrument_id: String,
    style: accordo_analysis::harmony::Style,
) -> ApiResult<ProjectView> {
    lock(&state)?.apply_accompaniment(track_id, &chords, &instrument_id, style)
}

#[tauri::command]
fn list_genres(state: State<'_, Shared>) -> ApiResult<Vec<session::GenreView>> {
    Ok(lock(&state)?.list_genres())
}

#[tauri::command]
fn list_patterns(state: State<'_, Shared>) -> ApiResult<Vec<accordo_style::RhythmPattern>> {
    Ok(lock(&state)?.list_patterns())
}

#[tauri::command]
fn save_pattern(state: State<'_, Shared>, pattern: accordo_style::RhythmPattern) -> ApiResult<()> {
    lock(&state)?.save_pattern(&pattern)
}

#[tauri::command]
fn install_draft_patterns(state: State<'_, Shared>) -> ApiResult<session::DraftsInstalled> {
    lock(&state)?.install_drafts()
}

#[tauri::command]
fn delete_pattern(state: State<'_, Shared>, id: Uuid) -> ApiResult<()> {
    lock(&state)?.delete_pattern(id)
}

#[tauri::command]
fn import_pattern(
    state: State<'_, Shared>,
    path: PathBuf,
) -> ApiResult<accordo_style::RhythmPattern> {
    lock(&state)?.import_pattern(&path)
}

#[tauri::command]
fn export_pattern(state: State<'_, Shared>, id: Uuid, path: PathBuf) -> ApiResult<()> {
    lock(&state)?.export_pattern(id, &path)
}

/// Aprende un patrón de ritmo desde un clip (separación y transcripción en
/// un hilo aparte). No lo guarda: la interfaz lo muestra para revisarlo.
#[tauri::command]
async fn learn_pattern(
    state: State<'_, Shared>,
    track_id: Uuid,
    clip_id: Uuid,
    name: String,
    genre: String,
    pattern_bars: u8,
    threshold: f32,
) -> ApiResult<session::LearnResult> {
    let job = lock(&state)?.prepare_learning(
        track_id,
        clip_id,
        &name,
        &genre,
        pattern_bars,
        threshold,
    )?;
    tauri::async_runtime::spawn_blocking(move || job.run())
        .await
        .map_err(|e| ApiError {
            code: "ai.model".into(),
            message: e.to_string(),
        })?
}

/// Identifica el ritmo de un clip comparándolo con las plantillas guardadas
/// (separación en un hilo aparte) y explica el resultado.
#[tauri::command]
async fn identify_rhythm(
    state: State<'_, Shared>,
    track_id: Uuid,
    clip_id: Uuid,
) -> ApiResult<session::IdentifyResult> {
    let job = lock(&state)?.prepare_identification(track_id, clip_id)?;
    tauri::async_runtime::spawn_blocking(move || job.run())
        .await
        .map_err(|e| ApiError {
            code: "ai.model".into(),
            message: e.to_string(),
        })?
}

#[tauri::command]
fn convert_rhythm(
    state: State<'_, Shared>,
    request: session::RhythmRequest,
) -> ApiResult<ProjectView> {
    lock(&state)?.convert_rhythm(&request)
}

#[tauri::command]
fn second_voice(
    state: State<'_, Shared>,
    track_id: Uuid,
    interval: accordo_style::arrange::VoiceInterval,
    instrument_id: String,
) -> ApiResult<session::ArrangeResult> {
    lock(&state)?.second_voice(track_id, interval, &instrument_id)
}

#[tauri::command]
fn auto_arrange(
    state: State<'_, Shared>,
    request: session::AutoArrangeRequest,
) -> ApiResult<session::ArrangeResult> {
    lock(&state)?.auto_arrange(&request)
}

#[tauri::command]
fn practice_report(
    state: State<'_, Shared>,
    track_id: Uuid,
) -> ApiResult<accordo_analysis::practice::PracticeReport> {
    lock(&state)?.practice_report(track_id)
}

#[tauri::command]
fn score_view(state: State<'_, Shared>, track_id: Uuid) -> ApiResult<session::ScoreView> {
    lock(&state)?.score_view(track_id)
}

#[tauri::command]
async fn import_midi(state: State<'_, Shared>, path: String) -> ApiResult<ProjectView> {
    lock(&state)?.import_midi(&PathBuf::from(path))
}

#[tauri::command]
async fn import_score(state: State<'_, Shared>, path: String) -> ApiResult<ProjectView> {
    lock(&state)?.import_score(&PathBuf::from(path))
}

#[tauri::command]
async fn export_musicxml(state: State<'_, Shared>, path: String) -> ApiResult<()> {
    lock(&state)?.export_musicxml(&PathBuf::from(path))
}

#[tauri::command]
async fn process_clip(
    state: State<'_, Shared>,
    track_id: Uuid,
    clip_id: Uuid,
    mode: String,
    tempo_ratio: f64,
    semitones: f32,
) -> ApiResult<ProjectView> {
    lock(&state)?.process_clip(track_id, clip_id, &mode, tempo_ratio, semitones)
}

#[tauri::command]
async fn export_midi(state: State<'_, Shared>, path: String) -> ApiResult<()> {
    lock(&state)?.export_midi(&PathBuf::from(path))
}

#[tauri::command]
async fn export_wav(state: State<'_, Shared>, path: String) -> ApiResult<f64> {
    lock(&state)?.export_wav(&PathBuf::from(path))
}

#[tauri::command]
fn transpose_project(state: State<'_, Shared>, steps: i8, semitones: i8) -> ApiResult<ProjectView> {
    lock(&state)?.transpose_project(accordo_domain::Interval::new(steps, semitones))
}

#[tauri::command]
fn change_instrument(
    state: State<'_, Shared>,
    track_id: Uuid,
    instrument_id: String,
    octaves: i8,
) -> ApiResult<ProjectView> {
    lock(&state)?.change_instrument(track_id, &instrument_id, octaves)
}

#[tauri::command]
async fn analyze(state: State<'_, Shared>) -> ApiResult<Vec<session::AnalysisSource>> {
    lock(&state)?.analyze()
}

#[tauri::command]
fn audio_transport(state: State<'_, Shared>) -> ApiResult<TransportView> {
    lock(&state)?.transport()
}

#[tauri::command]
fn recent_projects(state: State<'_, Shared>) -> ApiResult<Vec<RecentProject>> {
    Ok(lock(&state)?.recent_projects())
}

#[tauri::command]
fn forget_recent(state: State<'_, Shared>, path: String) -> ApiResult<()> {
    lock(&state)?.forget_recent(&path)
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let mut session = Session::new(data_dir);
            // Banco de sonidos: junto a la aplicación instalada o, en
            // desarrollo, la copia del repositorio.
            let bundled = app
                .path()
                .resource_dir()
                .ok()
                .map(|d| d.join("soundfonts").join(SOUNDFONT));
            let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../assets/soundfonts")
                .join(SOUNDFONT);
            session.set_soundfont(
                bundled
                    .filter(|p| p.exists())
                    .or(Some(dev).filter(|p| p.exists())),
            );
            let shared: Shared = Arc::new(Mutex::new(session));
            app.manage(shared.clone());
            // Autoguardado en segundo plano: nunca bloquea la interfaz.
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(AUTOSAVE_INTERVAL);
                    if let Ok(mut s) = shared.lock() {
                        if let Err(e) = s.autosave_if_needed() {
                            eprintln!("autosave failed: {}", e.message);
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            create_project,
            open_project,
            apply_recovery,
            discard_recovery,
            close_project,
            current_project,
            execute,
            undo,
            redo,
            save_project,
            create_version,
            list_versions,
            restore_version,
            export_check,
            import_audio,
            audio_play,
            audio_pause,
            audio_stop,
            audio_seek,
            audio_transport,
            asset_peaks,
            instrument_catalog,
            add_instrument_track,
            score_view,
            practice_report,
            second_voice,
            auto_arrange,
            list_genres,
            list_patterns,
            save_pattern,
            delete_pattern,
            import_pattern,
            export_pattern,
            learn_pattern,
            install_draft_patterns,
            identify_rhythm,
            convert_rhythm,
            suggest_chords,
            apply_accompaniment,
            transcribe_clip,
            separate_clip,
            start_recording,
            recording_status,
            stop_recording,
            cancel_recording,
            import_midi,
            export_midi,
            import_score,
            export_musicxml,
            process_clip,
            export_wav,
            transpose_project,
            change_instrument,
            analyze,
            recent_projects,
            forget_recent,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ACCORDO");
}
