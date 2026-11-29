//! Graba N segundos de la entrada predeterminada y escribe un WAV.
//! Uso: record segundos salida.wav
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args[1].parse().unwrap();
    let rec = accordo_audio::Recorder::start().expect("input device");
    println!("dispositivo: {}", rec.device_name());
    let t0 = std::time::Instant::now();
    while t0.elapsed().as_secs_f64() < secs {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let st = rec.status();
        println!("{:.2} s, pico {:.3}", st.seconds, st.peak);
    }
    let buf = rec.finish();
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: buf.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&args[2], spec).unwrap();
    for (l, r) in buf.left.iter().zip(&buf.right) {
        w.write_sample(*l).unwrap();
        w.write_sample(*r).unwrap();
    }
    w.finalize().unwrap();
    println!("{} muestras a {} Hz", buf.frames(), buf.sample_rate);
}
