// Ranks WAVs by how sustained they are: steady loudness (few gaps or sharp
// hits) scores high. Reads paths on stdin, prints score, % silence, name.
use std::io::BufRead;
fn main() {
    let mut rows = Vec::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(mut r) = hound::WavReader::open(&line) else { continue };
        let s = r.spec();
        let ch = s.channels as usize;
        let scale = 1.0 / (1u64 << (s.bits_per_sample - 1)) as f32;
        let x: Vec<f32> = r.samples::<i32>().filter_map(Result::ok).map(|v| v as f32 * scale).collect();
        let mono: Vec<f32> = x.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32).collect();
        let hop = s.sample_rate as usize / 20; // 50 ms frames
        let env: Vec<f32> = mono.chunks(hop).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect();
        let peak = env.iter().cloned().fold(0.0, f32::max).max(1e-9);
        let silent = env.iter().filter(|&&e| e < peak * 0.05).count() as f32 / env.len() as f32;
        // Mean absolute change between frames, relative to level: low = smooth.
        let mean = env.iter().sum::<f32>() / env.len() as f32;
        let jumpy = env.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / env.len() as f32 / mean.max(1e-9);
        let score = (1.0 - silent) * (1.0 / (1.0 + 4.0 * jumpy));
        rows.push((score, silent, line.rsplit('/').next().unwrap().to_string()));
    }
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    for (sc, si, n) in rows { println!("{:.2}  silent {:>3.0}%  {n}", sc, si * 100.0); }
}
