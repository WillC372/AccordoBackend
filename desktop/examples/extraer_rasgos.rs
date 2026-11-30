//! Extrae los rasgos de análisis de grabaciones de referencia y los guarda en
//! JSON (uno por archivo): ataques por capa, notas transcritas de voz, bajo y
//! resto, y cromagramas. Sirve para estudiar y ajustar el reconocimiento de
//! ritmo y tonalidad sin repetir la separación, que es lo más lento.
//!
//! Uso: `cargo run -p accordo-desktop --example extraer_rasgos -- <entrada> <salida>`
//! donde `<entrada>` es una carpeta con audio (m4a, mp3, wav…). Guarda además
//! las fuentes separadas (WAV mono 16 bits) en `<salida>/fuentes/<nombre>/`
//! para recalcular los ataques sin repetir la separación; son copias de
//! trabajo locales, no van a ningún repositorio.

use std::path::Path;

use accordo_ai::separate::{Mode, SAMPLE_RATE, Separator};
use accordo_ai::transcribe::{Options, Transcriber};
use accordo_audio::buffer::AudioBuffer;
use serde_json::json;

fn mono(b: &AudioBuffer) -> Vec<f32> {
    b.left
        .iter()
        .zip(&b.right)
        .map(|(l, r)| 0.5 * (l + r))
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (input, output) = (Path::new(&args[1]), Path::new(&args[2]));
    std::fs::create_dir_all(output).unwrap();
    let separator = Separator::new().unwrap();
    let transcriber = Transcriber::new().unwrap();
    let mut files: Vec<_> = std::fs::read_dir(input)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let out = output.join(format!("{name}.json"));
        if out.exists() {
            eprintln!("{name}: ya extraído");
            continue;
        }
        let t0 = std::time::Instant::now();
        let audio = accordo_audio::decode_file(&path).unwrap();
        let stems = separator
            .separate(&audio, Mode::FourStems, &mut |_| true)
            .unwrap();
        let get = |n: &str| &stems.iter().find(|s| s.name == n).unwrap().audio;
        let (vocals, drums, bass, other) = (get("vocals"), get("drums"), get("bass"), get("other"));
        let sr = SAMPLE_RATE;
        let stem_dir = output.join("fuentes").join(&name);
        std::fs::create_dir_all(&stem_dir).unwrap();
        for (n, b) in [
            ("vocals", vocals),
            ("drums", drums),
            ("bass", bass),
            ("other", other),
        ] {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: sr,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(stem_dir.join(format!("{n}.wav")), spec).unwrap();
            for x in mono(b) {
                w.write_sample((x.clamp(-1.0, 1.0) * 32767.0) as i16)
                    .unwrap();
            }
            w.finalize().unwrap();
        }
        let d = accordo_style::learn::drum_onsets(&mono(drums), sr);
        let bass_on = accordo_style::learn::onsets(&mono(bass), sr, 30.0, 400.0);
        let harm_on = accordo_style::learn::onsets(&mono(other), sr, 100.0, 8000.0);
        let voc_on = accordo_style::learn::onsets(&mono(vocals), sr, 100.0, 8000.0);
        let notes = |b: &AudioBuffer, lo: u8, hi: u8| -> Vec<(f64, f64, u8, f32)> {
            let o = Options {
                min_midi: lo,
                max_midi: hi,
                min_amplitude: 0.3,
                ..Options::default()
            };
            transcriber
                .transcribe(b, &o, &mut |_| true)
                .unwrap()
                .into_iter()
                .map(|n| (n.start_seconds, n.end_seconds, n.midi, n.amplitude))
                .collect()
        };
        let harmonic: Vec<f32> = mono(other)
            .iter()
            .zip(mono(bass))
            .zip(mono(vocals))
            .map(|((o, b), v)| o + b + v)
            .collect();
        let chroma = |s: &[f32]| accordo_analysis::audio_profile(s, sr).to_vec();
        let rms = |b: &AudioBuffer| {
            let m = mono(b);
            (m.iter().map(|x| x * x).sum::<f32>() / m.len().max(1) as f32).sqrt()
        };
        let v = json!({
            "file": path.file_name().unwrap().to_string_lossy(),
            "seconds": audio.duration_seconds(),
            "rms": {"vocals": rms(vocals), "drums": rms(drums), "bass": rms(bass), "other": rms(other)},
            "onsets": {"kick": d[0], "snare": d[1], "hat": d[2], "bass": bass_on, "harmony": harm_on, "vocals": voc_on},
            "notes": {"vocals": notes(vocals, 40, 96), "other": notes(other, 40, 100), "bass": notes(bass, 28, 67)},
            "chroma": {"harmonic": chroma(&harmonic), "other": chroma(&mono(other)), "bass": chroma(&mono(bass)), "vocals": chroma(&mono(vocals))},
        });
        std::fs::write(&out, serde_json::to_vec(&v).unwrap()).unwrap();
        eprintln!(
            "{name}: {:.0} s de audio en {:.0} s",
            audio.duration_seconds(),
            t0.elapsed().as_secs_f64()
        );
    }
}
