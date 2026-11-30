//! Compara la separación en cuatro pistas con la salida de referencia de
//! Spleeter 4stems en TensorFlow.
//! Uso: compare_spleeter mezcla.wav prefijo
//! (lee prefijo.vocals.f32, .drums.f32, .bass.f32 y .other.f32: muestras
//! intercaladas [n, 2] en float32).
use accordo_ai::separate::{Mode, Separator};

fn read_f32(path: &str) -> Vec<f32> {
    std::fs::read(path)
        .unwrap()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mix = accordo_audio::decode_file(&args[1]).unwrap();
    let t0 = std::time::Instant::now();
    let stems = Separator::new()
        .unwrap()
        .separate_with(&mix, Mode::FourStems, &mut |_| true, false)
        .unwrap();
    let secs = mix.frames() as f64 / mix.sample_rate as f64;
    println!(
        "{secs:.1} s de audio en {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    for stem in &stems {
        let reference = read_f32(&format!("{}.{}.f32", args[2], stem.name));
        let (mut err, mut energy, mut max) = (0.0f64, 0.0f64, 0.0f32);
        for (i, r) in reference.chunks_exact(2).enumerate() {
            for (c, &rv) in r.iter().enumerate() {
                let got = if c == 0 {
                    stem.audio.left[i]
                } else {
                    stem.audio.right[i]
                };
                err += ((got - rv) as f64).powi(2);
                energy += (rv as f64).powi(2);
                max = max.max((got - rv).abs());
            }
        }
        println!(
            "{}: SNR frente a la referencia {:.1} dB, error máximo {max:.5}, energía {energy:.3e}",
            stem.name,
            10.0 * (energy / err.max(1e-30)).log10()
        );
    }
}
