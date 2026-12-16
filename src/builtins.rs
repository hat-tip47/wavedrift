//! Built-in source sounds, generated from scratch when the plugin starts.
//! Each one changes a lot over its length, so scanning through it gives a
//! different tone at every position.

use crate::sample::Sample;
use std::f32::consts::{PI, TAU};

const SR: f32 = 44100.0;
const LEN_S: f32 = 4.0;

pub fn all() -> Vec<Sample> {
    vec![
        finish(vowels(), "Vowels"),
        finish(glass(), "Glass"),
        finish(swarm(), "Swarm"),
        finish(noise_wash(), "Noise Wash"),
        finish(grit(), "Grit"),
    ]
}

fn len() -> usize {
    (SR * LEN_S) as usize
}

/// Normalise to a safe level and fade the ends so they don't click.
fn finish(mut data: Vec<f32>, name: &str) -> Sample {
    let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let n = data.len();
    let fade = (SR * 0.01) as usize;
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        data[i] *= g;
        data[n - 1 - i] *= g;
    }
    data.iter_mut().for_each(|v| *v *= 0.8 / peak);
    Sample::from_mono(data, SR, name.into(), String::new())
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }
}

/// Band-limited sawtooth step (PolyBLEP).
fn saw(phase: &mut f32, dt: f32) -> f32 {
    let t = *phase;
    let blep = if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    };
    *phase = (t + dt) % 1.0;
    2.0 * t - 1.0 - blep
}

/// Two-pole resonator, used as a formant / band-pass.
#[derive(Default)]
struct Reso {
    y1: f32,
    y2: f32,
}
impl Reso {
    fn tick(&mut self, x: f32, freq: f32, bw: f32) -> f32 {
        let r = (-PI * bw / SR).exp();
        let c = 2.0 * r * (TAU * freq / SR).cos();
        let y = (1.0 - r) * x + c * self.y1 - r * r * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A buzzing voice moving through the vowels a-e-i-o-u. Good for pads, leads.
fn vowels() -> Vec<f32> {
    const V: [[f32; 3]; 5] = [
        [730.0, 1090.0, 2440.0],
        [530.0, 1840.0, 2480.0],
        [270.0, 2290.0, 3010.0],
        [570.0, 840.0, 2410.0],
        [300.0, 870.0, 2240.0],
    ];
    let n = len();
    let mut out = vec![0.0; n];
    let (mut ph, mut vib) = (0.0f32, 0.0f32);
    let mut f = [Reso::default(), Reso::default(), Reso::default()];
    for (i, o) in out.iter_mut().enumerate() {
        let u = i as f32 / n as f32 * 4.0;
        let k = (u as usize).min(3);
        let t = u - k as f32;
        let t = t * t * (3.0 - 2.0 * t); // smooth step between vowels
        vib = (vib + 5.5 / SR) % 1.0;
        let pitch = 110.0 * (1.0 + 0.006 * (TAU * vib).sin());
        let x = saw(&mut ph, pitch / SR);
        let mut s = 0.0;
        for (j, (fr, g)) in f.iter_mut().zip([1.0, 0.6, 0.3]).enumerate() {
            let freq = V[k][j] + (V[k + 1][j] - V[k][j]) * t;
            s += fr.tick(x, freq, 60.0 + 40.0 * j as f32) * g;
        }
        *o = s;
    }
    out
}

/// Struck glass/bell tones at changing pitches. Good for keys, soundscapes.
fn glass() -> Vec<f32> {
    let n = len();
    let mut out = vec![0.0; n];
    let ratios = [1.0, 2.0, 2.76, 3.0, 5.40, 8.93, 13.34];
    let roots = [220.0, 330.0, 277.2, 196.0, 293.7, 246.9, 370.0, 164.8];
    let strike = n / roots.len();
    for (s, root) in roots.iter().enumerate() {
        let start = s * strike;
        for (k, r) in ratios.iter().enumerate() {
            let f = root * r;
            if f > SR * 0.45 {
                continue;
            }
            let decay = 1.6 / (1.0 + k as f32 * 0.7);
            let amp = 1.0 / (1.0 + k as f32 * 0.8);
            for i in start..n {
                let t = (i - start) as f32 / SR;
                let env = (-t / decay).exp();
                if env < 1e-4 {
                    break;
                }
                out[i] += amp * env * (TAU * f * t).sin();
            }
        }
    }
    out
}

/// Seven detuned saws, brightness opening and closing. Good for pads, leads.
fn swarm() -> Vec<f32> {
    let n = len();
    let mut out = vec![0.0; n];
    let detune = [-0.11, -0.07, -0.03, 0.0, 0.03, 0.07, 0.11];
    let mut phases: Vec<f32> = (0..7).map(|i| i as f32 * 0.137 % 1.0).collect();
    let mut lp = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let u = i as f32 / n as f32;
        let cutoff = 300.0 * 2f32.powf(5.0 * (PI * u).sin().powf(0.7)); // 300 Hz → ~9.6 kHz → back
        let a = 1.0 - (-TAU * cutoff / SR).exp();
        let mut s = 0.0;
        for (p, d) in phases.iter_mut().zip(detune) {
            s += saw(p, 110.0 * 2f32.powf(d / 12.0) / SR);
        }
        lp += (s - lp) * a;
        *o = lp;
    }
    out
}

/// Breathy noise through a sweeping resonant band. Good for soundscapes.
fn noise_wash() -> Vec<f32> {
    let n = len();
    let mut out = vec![0.0; n];
    let mut rng = Rng(0x1234_5678);
    let (mut a, mut b, mut rumble) = (Reso::default(), Reso::default(), 0.0f32);
    for (i, o) in out.iter_mut().enumerate() {
        let u = i as f32 / n as f32;
        let x = rng.next();
        let center = 200.0 * 2f32.powf(4.5 * (0.5 - 0.5 * (TAU * u).cos()));
        let swell = 0.4 + 0.6 * (PI * u * 3.0).sin().abs();
        rumble += (x - rumble) * 0.004;
        *o = (a.tick(x, center, 80.0) * 3.0 + b.tick(x, center * 2.1, 200.0) + rumble * 6.0) * swell;
    }
    out
}

/// Driven low saw+square plucks that get dirtier over time. Good for bass.
fn grit() -> Vec<f32> {
    let n = len();
    let mut out = vec![0.0; n];
    let (mut p1, mut p2, mut lp) = (0.0f32, 0.5f32, 0.0f32);
    let pluck = (SR * 0.5) as usize;
    for (i, o) in out.iter_mut().enumerate() {
        let u = i as f32 / n as f32;
        let t = (i % pluck) as f32 / SR;
        let s = saw(&mut p1, 55.0 / SR);
        let sq = (saw(&mut p2, 55.0 / SR) - s) * 0.5;
        let cutoff = 120.0 + 4000.0 * (-t * 8.0).exp();
        lp += (s + sq - lp) * (1.0 - (-TAU * cutoff / SR).exp());
        let drive = 1.0 + 9.0 * u;
        *o = (lp * drive).tanh();
    }
    out
}
