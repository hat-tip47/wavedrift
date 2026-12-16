// Loads each WAV path given on stdin with the plugin's own reader (hound)
// and reports format, length and level, or the error.
use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let name = line.rsplit('/').next().unwrap_or(&line).to_string();
        match hound::WavReader::open(&line) {
            Err(e) => println!("FAIL  {name}: {e}"),
            Ok(mut r) => {
                let s = r.spec();
                let n = r.len() as f32 / s.channels as f32 / s.sample_rate as f32;
                let ok = match s.sample_format {
                    hound::SampleFormat::Float => r.samples::<f32>().all(|x| x.is_ok()),
                    hound::SampleFormat::Int => r.samples::<i32>().all(|x| x.is_ok()),
                };
                println!("{}  {:>5.1}s {}ch {}Hz {}bit {:?}  {name}",
                    if ok { "ok  " } else { "BAD " }, n, s.channels, s.sample_rate, s.bits_per_sample, s.sample_format);
            }
        }
    }
}
