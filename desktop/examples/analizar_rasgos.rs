//! Analiza los rasgos extraídos con `extraer_rasgos`: compara cada grabación
//! con los borradores de ritmo y estima su tonalidad (cromagrama del audio y
//! notas transcritas). Uso: `analizar_rasgos <carpeta de rasgos>`.

use std::path::Path;

use accordo_style::learn::Onset;
use serde_json::Value;

fn onsets(v: &Value) -> Vec<Onset> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|o| (o[0].as_f64().unwrap(), o[1].as_f64().unwrap() as f32))
        .collect()
}

fn notes(v: &Value) -> Vec<(f64, f64, u8, f32)> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|n| {
            (
                n[0].as_f64().unwrap(),
                n[1].as_f64().unwrap(),
                n[2].as_u64().unwrap() as u8,
                n[3].as_f64().unwrap() as f32,
            )
        })
        .collect()
}

/// Cuadrícula legible de una plantilla: una fila por capa, «|» entre pulsos.
fn grid(p: &accordo_style::RhythmPattern) -> String {
    let compound = accordo_style::is_compound(p.meter);
    let beat = p.meter.beat_ticks() * if compound { 3 } else { 1 };
    let sub = if compound { 6 } else { 4 };
    let step = beat / sub;
    let steps = (p.len_ticks() / step) as usize;
    let row = |ats: Vec<u32>| -> String {
        (0..steps)
            .map(|j| {
                let c = if ats
                    .iter()
                    .any(|a| (*a as u64 + step / 2) / step == j as u64)
                {
                    'x'
                } else {
                    '.'
                };
                if j > 0 && j as u64 % sub == 0 {
                    format!("|{c}")
                } else {
                    c.to_string()
                }
            })
            .collect()
    };
    let drum = |keys: &[u8]| {
        row(p
            .percussion
            .iter()
            .filter(|h| keys.contains(&h.key))
            .map(|h| h.at)
            .collect())
    };
    format!(
        "      bombo    {}\n      caja     {}\n      platillo {}\n      bajo     {}  {:?}\n      acorde   {}",
        drum(&[35, 36, 41, 43, 45, 64, 66]),
        drum(&[
            37, 38, 39, 40, 47, 48, 50, 60, 61, 62, 63, 65, 67, 68, 76, 77
        ]),
        drum(&[
            42, 44, 46, 49, 51, 52, 53, 54, 55, 56, 57, 59, 69, 70, 73, 74, 75, 80, 81, 82
        ]),
        row(p.bass.iter().map(|h| h.at).collect()),
        p.bass.iter().map(|h| h.degree).collect::<Vec<_>>(),
        row(p.harmony.iter().map(|h| h.at).collect()),
    )
}

/// Fuente separada guardada por `extraer_rasgos` (mono, 44,1 kHz).
fn stem(dir: &Path, name: &str, which: &str) -> Option<Vec<f32>> {
    let r =
        hound::WavReader::open(dir.join("fuentes").join(name).join(format!("{which}.wav"))).ok()?;
    Some(
        r.into_samples::<i16>()
            .map(|x| x.unwrap() as f32 / 32768.0)
            .collect(),
    )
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

fn key_name(k: &accordo_analysis::KeyCandidate) -> String {
    format!("{:?}", k.key)
}

fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(Path::new(&dir))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let drafts = accordo_style::drafts::references();
    for path in files {
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy();
        let o = &v["onsets"];
        let sr = accordo_ai::separate::SAMPLE_RATE;
        let stems = ["drums", "bass", "other", "vocals"].map(|w| stem(Path::new(&dir), &name, w));
        // Con las fuentes guardadas, los ataques se recalculan con el detector actual.
        let (kick, snare, hat, bass, harm) = match &stems {
            [Some(d), Some(b), Some(ot), _] => {
                let [k, sn, h] = accordo_style::learn::drum_onsets(d, sr);
                (
                    k,
                    sn,
                    h,
                    accordo_style::learn::onsets(b, sr, 30.0, 400.0),
                    accordo_style::learn::onsets(ot, sr, 100.0, 8000.0),
                )
            }
            _ => (
                onsets(&o["kick"]),
                onsets(&o["snare"]),
                onsets(&o["hat"]),
                onsets(&o["bass"]),
                onsets(&o["harmony"]),
            ),
        };
        let seconds = v["seconds"].as_f64().unwrap();
        println!("\n=== {name} ({seconds:.0} s) rms {}", v["rms"]);
        println!(
            "ataques: bombo {} caja {} platillos {} bajo {} acorde {}",
            kick.len(),
            snare.len(),
            hat.len(),
            bass.len(),
            harm.len()
        );
        let layers = accordo_style::identify::AudioLayers {
            drums: [&kick, &snare, &hat],
            bass: &bass,
            harmony: &harm,
            seconds,
        };
        let r = accordo_style::identify::identify(&layers, drafts);
        for c in r.candidates.iter().take(4) {
            println!(
                "  {:>3.0} %  {} ({}/{}) pulso {:.0} cobertura {:.0} %",
                c.score * 100.0,
                c.genre,
                c.meter.0,
                c.meter.1,
                c.pulse_bpm,
                c.coverage * 100.0
            );
        }
        // Pulsos y subdivisión.
        let weighted: Vec<(&[Onset], f32)> = vec![
            (&kick, 1.0),
            (&snare, 0.5),
            (&hat, 0.3),
            (&bass, 1.0),
            (&harm, 0.7),
        ];
        if let Some(b) = accordo_style::beats::beats(&weighted, seconds, (50.0, 220.0)) {
            // Histograma de la posición dentro del pulso (24 casillas), todas las capas.
            let mut h = [0.0f32; 24];
            let mut total = 0.0;
            for (on, w) in &weighted {
                for &(t, s) in *on {
                    if let Some(ph) = b.phase(t) {
                        let k = ((ph.fract() * 24.0).round() as usize) % 24;
                        h[k] += s * w;
                        total += s * w;
                    }
                }
            }
            let near = |x: f64| -> f32 {
                (-1i32..=1)
                    .map(|d| h[(((x * 24.0).round() as i32 + d).rem_euclid(24)) as usize])
                    .sum::<f32>()
                    / total
            };
            println!(
                "  pulsos: {} a {:.0} por minuto | en el pulso {:.0} %, ½ {:.0} %, ¼+¾ {:.0} %, ⅓+⅔ {:.0} % (3 casillas de 24 cada punto; al azar 12,5 %)",
                b.times.len(),
                b.bpm(),
                near(0.0) * 100.0,
                near(0.5) * 100.0,
                (near(0.25) + near(0.75)) * 50.0,
                (near(1.0 / 3.0) + near(2.0 / 3.0)) * 50.0
            );
            // Graves por pulso y periodicidad.
            let nb = b.times.len();
            let mut low = vec![0.0f32; nb];
            for on in [&kick, &bass] {
                for &(t, s) in on.iter() {
                    if let Some(ph) = b.phase(t) {
                        let i = ph.round() as usize;
                        if i < nb && (ph - ph.round()).abs() < 0.15 {
                            low[i] += s;
                        }
                    }
                }
            }
            let m = low.iter().sum::<f32>() / nb as f32;
            let ac = |lag: usize| -> f32 {
                let v: f32 = low
                    .iter()
                    .zip(&low[lag..])
                    .map(|(a, b)| (a - m) * (b - m))
                    .sum();
                v / (nb - lag) as f32
            };
            let var = ac(0).max(1e-9);
            println!(
                "  graves cada 2/3/4 pulsos: {:.2} / {:.2} / {:.2}",
                ac(2) / var,
                ac(3) / var,
                ac(4) / var
            );
        }
        // Compás y patrón aprendido sin alinear.
        let sig = |n, d| accordo_domain::TimeSignature::new(n, d).unwrap();
        let meters = accordo_style::autolearn::meter_candidates(
            &layers,
            &[sig(2, 4), sig(3, 4), sig(4, 4), sig(6, 8)],
        );
        println!(
            "  compases: {}",
            meters
                .iter()
                .map(|(m, sc, cov, p)| format!(
                    "{}/{} {:.2} (rejilla {:.0} %, pulso {:.0})",
                    m.numerator,
                    m.denominator,
                    sc,
                    cov * 100.0,
                    p
                ))
                .collect::<Vec<_>>()
                .join(" · ")
        );
        let gid = genre_of(&name);
        let draft = drafts.iter().find(|d| d.genre_id.as_deref() == Some(gid));
        let nb = notes(&v["notes"]["bass"]);
        let no = notes(&v["notes"]["other"]);
        let bass_n: Vec<(f64, f64, u8)> = nb.iter().map(|n| (n.0, n.1, n.2)).collect();
        let other_n: Vec<(f64, f64, u8)> = no.iter().map(|n| (n.0, n.1, n.2)).collect();
        let runs: Vec<(
            &str,
            accordo_domain::TimeSignature,
            Option<&accordo_style::RhythmPattern>,
        )> = match draft {
            Some(d) => vec![
                ("guiado por el borrador", d.meter, Some(d)),
                ("sin guía", d.meter, None),
            ],
            None => vec![("sin guía (mejor compás)", meters[0].0, None)],
        };
        if let Some(d) = draft {
            println!(
                "    borrador ({}/{}):\n{}",
                d.meter.numerator,
                d.meter.denominator,
                grid(d)
            );
        }
        for (label, meter, reference) in runs {
            let tempo = accordo_style::genres::genre(gid)
                .and_then(|g| g.tempo)
                .map(|(a, b)| (a as f64, b as f64));
            let (p, r) = accordo_style::autolearn::autolearn(
                &layers,
                Some(accordo_style::autolearn::Notes {
                    bass: &bass_n,
                    other: &other_n,
                }),
                &accordo_style::autolearn::AutoLearnOptions {
                    name: "Aprendida",
                    genre: gid,
                    source: None,
                    meter,
                    bars: 1,
                    reference,
                    threshold: 0.5,
                    tempo,
                },
            );
            println!(
                "    aprendido {label} ({}/{}): pulso {:.0}, rejilla {:.0} %, ajuste {:.2}, ciclos {}, constancia {:?}\n{}",
                meter.numerator,
                meter.denominator,
                r.pulse_bpm,
                r.coverage * 100.0,
                r.fit,
                r.cycles,
                r.consistency
                    .iter()
                    .map(|c| (c * 100.0).round() as i32)
                    .collect::<Vec<_>>(),
                grid(&p)
            );
        }
        // Tonalidad: cromagrama y notas.
        let (chroma, cents): ([f64; 12], f64) = match &stems {
            [_, Some(b), Some(ot), Some(vo)] => {
                let mix: Vec<f32> = b
                    .iter()
                    .zip(ot)
                    .zip(vo)
                    .map(|((b, o), v)| b + o + v)
                    .collect();
                let cents = accordo_analysis::tuning_cents(&mix, sr);
                (
                    accordo_analysis::audio_profile_tuned(&mix, sr, cents),
                    cents,
                )
            }
            _ => (
                std::array::from_fn(|i| v["chroma"]["harmonic"][i].as_f64().unwrap()),
                0.0,
            ),
        };
        println!("  afinación: {cents:+.0} cents");
        {
            let mut prof = [0.0f64; 12];
            for part in ["vocals", "other", "bass"] {
                for (st, e, m, amp) in notes(&v["notes"][part]) {
                    prof[(m % 12) as usize] += (e - st) * amp as f64;
                }
            }
            let bn: Vec<(f64, f64, u8)> = notes(&v["notes"]["bass"])
                .iter()
                .map(|n| (n.0, n.1, n.2))
                .collect();
            let fin = accordo_analysis::key::final_bass_pc(&bn, 10.0);
            if let Some(r) = accordo_analysis::key::key_report(&chroma, cents, Some(&prof), fin) {
                for l in &r.explanation {
                    println!("  · {l}");
                }
                println!("    alternativas: {:?}", r.alternatives);
            }
        }
        let k_audio = accordo_analysis::estimate_key(&chroma);
        let mut prof = [0.0f64; 12];
        for part in ["vocals", "other", "bass"] {
            for (s, e, m, a) in notes(&v["notes"][part]) {
                prof[(m % 12) as usize] += (e - s) * a as f64;
            }
        }
        let k_notes = accordo_analysis::estimate_key(&prof);
        println!(
            "  tonalidad (audio): {} {:.2} | {} {:.2} | {} {:.2}",
            key_name(&k_audio[0]),
            k_audio[0].correlation,
            key_name(&k_audio[1]),
            k_audio[1].correlation,
            key_name(&k_audio[2]),
            k_audio[2].correlation
        );
        println!(
            "  tonalidad (notas): {} {:.2} | {} {:.2} | {} {:.2}",
            key_name(&k_notes[0]),
            k_notes[0].correlation,
            key_name(&k_notes[1]),
            k_notes[1].correlation,
            key_name(&k_notes[2]),
            k_notes[2].correlation
        );
        // Rasgos melódicos: melodía = voz (si hay) y acompañamiento = resto.
        let voc = notes(&v["notes"]["vocals"]);
        let oth = notes(&v["notes"]["other"]);
        let has_voice = v["rms"]["vocals"].as_f64().unwrap_or(0.0) > 0.03;
        let (mel, acc) = if has_voice {
            (&voc, &oth)
        } else {
            (&oth, &voc)
        };
        match accordo_analysis::melody::melody_features(mel, acc) {
            Some(f) => println!(
                "  melodía ({}): {} notas, diatónica {:.0} %, pentatónica {:.0} % (notas extra {:?} {:.0} %), ámbito {} st, intervalos unís/2.ª/3.ª/más {:.0}/{:.0}/{:.0}/{:.0} %, frases que bajan {:.0} %, sube/baja {:.0}/{:.0} %, terceras {:.0} %, ostinato {:.0} %, {:.1} notas/s",
                if has_voice { "voz" } else { "instrumentos" },
                f.notes,
                f.diatonic_fit * 100.0,
                f.pentatonic_fit * 100.0,
                f.extra_pcs,
                f.extra_degrees * 100.0,
                f.range_semitones,
                f.intervals[0] * 100.0,
                f.intervals[1] * 100.0,
                f.intervals[2] * 100.0,
                f.intervals[3] * 100.0,
                f.descending_phrases * 100.0,
                f.steps_up * 100.0,
                f.steps_down * 100.0,
                f.parallel_thirds * 100.0,
                f.ostinato * 100.0,
                f.notes_per_second
            ),
            None => println!("  melodía: muy pocas notas"),
        }
        let pcs = [
            "Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si",
        ];
        let total: f64 = chroma.iter().sum();
        let mut order: Vec<usize> = (0..12).collect();
        order.sort_by(|a, b| chroma[*b].total_cmp(&chroma[*a]));
        println!(
            "  cromagrama: {}",
            order
                .iter()
                .map(|&i| format!("{} {:.0}", pcs[i], 100.0 * chroma[i] / total))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
}
