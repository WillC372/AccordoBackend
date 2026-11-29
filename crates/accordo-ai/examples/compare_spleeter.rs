//! Compara la separación con la salida de referencia de Spleeter (TensorFlow).
//! Uso: compare_spleeter mezcla.wav voz.f32 acompañamiento.f32
//! (los .f32 son muestras intercaladas [n, 2] en float32).
use accordo_ai::separate::Separator;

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
        .separate_with(&mix, &mut |_| true, false)
        .unwrap();
    let secs = mix.frames() as f64 / mix.sample_rate as f64;
    println!(
        "{secs:.1} s de audio en {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    for (name, stem, path) in [
        ("voz", &stems.vocals, &args[2]),
        ("acompañamiento", &stems.accompaniment, &args[3]),
    ] {
        dump(stem, &format!("{path}.rust"));
        let reference = read_f32(path);
        let (mut err, mut energy, mut max) = (0.0f64, 0.0f64, 0.0f32);
        for (i, r) in reference.chunks_exact(2).enumerate() {
            for (c, &rv) in r.iter().enumerate() {
                let got = if c == 0 { stem.left[i] } else { stem.right[i] };
                err += ((got - rv) as f64).powi(2);
                energy += (rv as f64).powi(2);
                max = max.max((got - rv).abs());
            }
        }
        println!(
            "{name}: SNR frente a la referencia {:.1} dB, error máximo {max:.4}",
            10.0 * (energy / err).log10()
        );
    }
}

fn dump(stem: &accordo_audio::AudioBuffer, path: &str) {
    let mut bytes = Vec::new();
    for (l, r) in stem.left.iter().zip(&stem.right) {
        bytes.extend_from_slice(&l.to_le_bytes());
        bytes.extend_from_slice(&r.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}
