//! Valida plantillas aprendidas de grabaciones de referencia sin hacer
//! trampa: para cada grabación se aprende la plantilla con una mitad y se
//! identifica la otra mitad entre las plantillas de todas (validación
//! cruzada en dos partes). Mide si lo aprendido es constante dentro de cada
//! grabación y distinguible entre ritmos; no mide cómo se comporta con
//! canciones nuevas (para eso harían falta varias grabaciones por ritmo).
//!
//! Uso: `validar_plantillas <carpeta de rasgos> [<salida.json>]`. Con salida,
//! guarda las plantillas aprendidas de cada grabación completa.

use std::path::Path;

use accordo_style::learn::Onset;
use accordo_style::{RhythmPattern, autolearn, identify};

struct Song {
    name: String,
    genre: &'static str,
    seconds: f64,
    layers: [Vec<Onset>; 5],
    bass: Vec<(f64, f64, u8)>,
    other: Vec<(f64, f64, u8)>,
}

fn genre_of(file: &str) -> &'static str {
    match file.split('-').next().unwrap() {
        "albazo" => "albazo",
        "bambuco_sureno" => "bambuco_sureno",
        "capishca" => "capishca",
        "chicha" => "chicha",
        "cumbia_caucana" => "cumbia_caucana",
        "currulao" => "currulao",
        "merengue" => "merengue",
        "pasacalle" => "pasacalle",
        "ritmo_guaraca" => "ritmo_guaraca",
        "sanjuanito" => "sanjuanito",
        "tonada" => "tonada",
        "tribal" => "tribal",
        _ => "",
    }
}

fn load(dir: &Path, name: &str) -> Option<Song> {
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).ok()?).ok()?;
    let stem = |w: &str| -> Option<Vec<f32>> {
        let r =
            hound::WavReader::open(dir.join("fuentes").join(name).join(format!("{w}.wav"))).ok()?;
        Some(
            r.into_samples::<i16>()
                .map(|x| x.unwrap() as f32 / 32768.0)
                .collect(),
        )
    };
    let sr = accordo_ai::separate::SAMPLE_RATE;
    let (d, b, o) = (stem("drums")?, stem("bass")?, stem("other")?);
    let [k, s, h] = accordo_style::learn::drum_onsets(&d, sr);
    let notes = |part: &str| -> Vec<(f64, f64, u8)> {
        v["notes"][part]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| {
                (
                    n[0].as_f64().unwrap(),
                    n[1].as_f64().unwrap(),
                    n[2].as_u64().unwrap() as u8,
                )
            })
            .collect()
    };
    Some(Song {
        name: name.to_owned(),
        genre: genre_of(name),
        seconds: v["seconds"].as_f64().unwrap(),
        layers: [
            k,
            s,
            h,
            accordo_style::learn::onsets(&b, sr, 30.0, 400.0),
            accordo_style::learn::onsets(&o, sr, 100.0, 8000.0),
        ],
        bass: notes("bass"),
        other: notes("other"),
    })
}

/// Parte `[a, b)` de una grabación, con el tiempo desde `a`.
/// Ataques por capa, notas del bajo y notas del resto.
type Part = ([Vec<Onset>; 5], Vec<(f64, f64, u8)>, Vec<(f64, f64, u8)>);

fn part(s: &Song, a: f64, b: f64) -> Part {
    let on = std::array::from_fn(|l| {
        s.layers[l]
            .iter()
            .filter(|(t, _)| *t >= a && *t < b)
            .map(|&(t, x)| (t - a, x))
            .collect()
    });
    let cut = |v: &[(f64, f64, u8)]| {
        v.iter()
            .filter(|n| n.0 >= a && n.0 < b)
            .map(|n| (n.0 - a, n.1 - a, n.2))
            .collect()
    };
    (on, cut(&s.bass), cut(&s.other))
}

fn layers(o: &[Vec<Onset>; 5], seconds: f64) -> identify::AudioLayers<'_> {
    identify::AudioLayers {
        drums: [&o[0], &o[1], &o[2]],
        bass: &o[3],
        harmony: &o[4],
        seconds,
    }
}

/// Compás de cada ritmo: el de la ficha si lo indica; si no, el más claro
/// en la grabación.
fn meter_for(s: &Song, audio: &identify::AudioLayers) -> accordo_domain::TimeSignature {
    let sig = |n, d| accordo_domain::TimeSignature::new(n, d).unwrap();
    accordo_style::genres::genre(s.genre)
        .and_then(|g| g.meters.first())
        .map(|&(n, d)| sig(n, d))
        .unwrap_or_else(|| {
            autolearn::meter_candidates(audio, &[sig(2, 4), sig(3, 4), sig(6, 8)])[0].0
        })
}

fn learn(
    s: &Song,
    o: &[Vec<Onset>; 5],
    bass: &[(f64, f64, u8)],
    other: &[(f64, f64, u8)],
    seconds: f64,
    threshold: f32,
) -> (RhythmPattern, autolearn::AutoLearnReport) {
    let audio = layers(o, seconds);
    let meter = meter_for(s, &audio);
    let g = accordo_style::genres::genre(s.genre);
    autolearn::autolearn(
        &audio,
        Some(autolearn::Notes { bass, other }),
        &autolearn::AutoLearnOptions {
            name: "Aprendida",
            genre: g.map_or(s.genre, |g| g.name),
            source: Some(format!("{}.m4a", s.name)),
            meter,
            bars: 1,
            reference: None,
            threshold,
            tempo: g.and_then(|g| g.tempo).map(|(a, b)| (a as f64, b as f64)),
        },
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(&args[1]);
    let threshold: f32 = std::env::var("UMBRAL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.5);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| {
            e.path()
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
        })
        .filter(|n| dir.join(format!("{n}.json")).exists())
        .collect();
    names.sort();
    names.dedup();
    let songs: Vec<Song> = names.iter().filter_map(|n| load(dir, n)).collect();
    println!(
        "{} grabaciones; umbral de constancia {threshold}",
        songs.len()
    );
    let mut correct = 0;
    let mut total = 0;
    for (train_first, label) in [
        (true, "aprende 1.ª mitad, prueba 2.ª"),
        (false, "aprende 2.ª mitad, prueba 1.ª"),
    ] {
        let mid = |s: &Song| s.seconds / 2.0;
        let templates: Vec<RhythmPattern> = songs
            .iter()
            .map(|s| {
                let (a, b) = if train_first {
                    (0.0, mid(s))
                } else {
                    (mid(s), s.seconds)
                };
                let (o, bn, on) = part(s, a, b);
                learn(s, &o, &bn, &on, b - a, threshold).0
            })
            .collect();
        println!("\n## {label}");
        for (s, own) in songs.iter().zip(&templates) {
            let (a, b) = if train_first {
                (mid(s), s.seconds)
            } else {
                (0.0, mid(s))
            };
            let (o, _, _) = part(s, a, b);
            let r = identify::identify(&layers(&o, b - a), &templates);
            let top = &r.candidates[0];
            let ok = top.pattern_id == own.id;
            total += 1;
            if ok {
                correct += 1;
            }
            println!(
                "  {:<26} → {} {}",
                s.name,
                if ok { "✓" } else { "✗" },
                r.candidates
                    .iter()
                    .take(3)
                    .map(|c| format!("{} {:.0} %", c.genre, c.score * 100.0))
                    .collect::<Vec<_>>()
                    .join(" · ")
            );
        }
    }
    println!("\nAciertos: {correct} de {total}");
    if let Some(out) = args.get(2) {
        let full: Vec<serde_json::Value> = songs
            .iter()
            .map(|s| {
                let (p, r) = learn(s, &s.layers, &s.bass, &s.other, s.seconds, threshold);
                serde_json::json!({"pattern": p, "report": r})
            })
            .collect();
        std::fs::write(out, serde_json::to_vec_pretty(&full).unwrap()).unwrap();
        println!("Plantillas completas guardadas en {out}");
    }
}
