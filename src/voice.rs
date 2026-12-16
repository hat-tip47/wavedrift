//! One playing note: two oscillators scanning the source sound, ring mod,
//! feedback, a steep filter and two envelopes.

use crate::params::{OscMode, Shape};
use crate::sample::Sample;

/// Per-block settings for one oscillator.
#[derive(Clone, Copy)]
pub struct OscSettings {
    pub mode: OscMode,
    /// 2^(octave + fine/12).
    pub ratio: f32,
    pub window_ms: f32,
    pub tone_window: f32,
    pub shape: Shape,
    pub position: f32,
    /// Fraction of the sound per second (bipolar).
    pub drift: f32,
    pub level: f32,
}

/// Per-block settings shared by all voices.
pub struct Settings {
    pub sr: f32,
    pub osc: [OscSettings; 2],
    pub ring: f32,
    pub feedback: f32,
    pub width: f32,
    pub glide_samples: f32,
    pub stages: usize,
    pub q: [f32; 4],
    pub cutoff: f32,
    pub filter_env: f32,
    pub filter_key: f32,
    pub filter_vel: f32,
    pub fenv: EnvSettings,
    pub aenv: EnvSettings,
}

#[derive(Clone, Copy)]
pub struct EnvSettings {
    pub attack_inc: f32,
    pub decay_coef: f32,
    pub sustain: f32,
    pub release_coef: f32,
}

impl EnvSettings {
    pub fn new(sr: f32, a_ms: f32, d_ms: f32, sustain: f32, r_ms: f32) -> Self {
        let coef = |ms: f32| (-5.0 / (ms * 0.001 * sr).max(1.0)).exp();
        Self { attack_inc: 1.0 / (a_ms * 0.001 * sr).max(1.0), decay_coef: coef(d_ms), sustain, release_coef: coef(r_ms) }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

#[derive(Clone, Copy)]
struct Env {
    stage: Stage,
    level: f32,
}

impl Env {
    const fn new() -> Self {
        Self { stage: Stage::Idle, level: 0.0 }
    }
    /// Restarts from the current level, so retriggering never clicks.
    fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }
    fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }
    #[inline]
    fn next(&mut self, s: &EnvSettings) -> f32 {
        match self.stage {
            Stage::Attack => {
                self.level += s.attack_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => self.level = s.sustain + (self.level - s.sustain) * s.decay_coef,
            Stage::Release => {
                self.level *= s.release_coef;
                if self.level < 1e-4 {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
            Stage::Idle => {}
        }
        self.level
    }
}

#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline]
    fn lowpass(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }
}

/// A scanning oscillator: loops a small window of the sound while the window
/// itself drifts through the sound.
#[derive(Clone, Copy)]
struct Osc {
    phase: f64,
    scan: f64,
    scan_dir: f64,
}

impl Osc {
    fn new(position: f32, phase: f64) -> Self {
        Self { phase, scan: position as f64, scan_dir: 1.0 }
    }

    #[inline]
    fn render(&mut self, s: &OscSettings, pitch: f32, pm: f64, src: &Sample, sr: f32) -> f32 {
        let n = src.len() as f64;
        let freq = match s.mode {
            OscMode::Tone => 440.0 * 2f32.powf((pitch - 69.0) / 12.0) * s.ratio,
            // Slow back-and-forth: 1 Hz at middle C, octave knob scales it,
            // higher notes scrub faster.
            OscMode::Scratch => s.ratio * 2f32.powf((pitch - 60.0) / 12.0),
        };
        let window = match s.mode {
            // Tone: the window is a number of note cycles long, so at 1x the
            // sample plays at its own speed and keeps its natural tone at any pitch.
            OscMode::Tone => s.tone_window as f64 * src.sample_rate as f64 / freq as f64,
            OscMode::Scratch => (s.window_ms * 0.001 * src.sample_rate) as f64,
        }
        .clamp(1.0, n);
        let dphase = freq as f64 / sr as f64;

        // How fast we race through the source decides which smoothed copy to read.
        let speed = window * dphase * if s.shape == Shape::BackForth { 2.0 } else { 1.0 };
        let level = if speed > 1.0 { speed.log2() as usize } else { 0 };

        let center = self.scan * n;
        let p = (self.phase + pm).rem_euclid(1.0);
        let out = match s.shape {
            Shape::Forward => src.read(center + (p - 0.5) * window, level),
            Shape::BackForth => {
                let tri = 1.0 - (2.0 * p - 1.0).abs();
                src.read(center + (tri - 0.5) * window, level)
            }
            Shape::Smooth => {
                let q = (p + 0.5) % 1.0;
                let w = (std::f64::consts::PI * p).sin();
                let w1 = (w * w) as f32;
                src.read(center + (p - 0.5) * window, level) * w1
                    + src.read(center + (q - 0.5) * window, level) * (1.0 - w1)
            }
        };

        self.phase = (self.phase + dphase).fract();
        self.scan += s.drift as f64 / sr as f64 * self.scan_dir;
        if self.scan > 1.0 {
            self.scan = 2.0 - self.scan;
            self.scan_dir = -1.0;
        } else if self.scan < 0.0 {
            self.scan = -self.scan;
            self.scan_dir = 1.0;
        }
        out
    }
}

pub struct Voice {
    pub note: u8,
    pub age: u64,
    velocity: f32,
    pitch: f32,
    target: f32,
    glide_step: f32,
    osc: [Osc; 2],
    aenv: Env,
    fenv: Env,
    filt: [[Svf; 4]; 2],
    prev_out: f32,
    seed: u32,
}

impl Voice {
    pub fn new(seed: u32) -> Self {
        Self {
            note: 0,
            age: 0,
            velocity: 0.0,
            pitch: 60.0,
            target: 60.0,
            glide_step: 0.0,
            osc: [Osc::new(0.0, 0.0); 2],
            aenv: Env::new(),
            fenv: Env::new(),
            filt: [[Svf::default(); 4]; 2],
            prev_out: 0.0,
            seed: seed | 1,
        }
    }

    pub fn is_active(&self) -> bool {
        self.aenv.stage != Stage::Idle
    }

    pub fn is_releasing(&self) -> bool {
        self.aenv.stage == Stage::Release
    }

    /// Starts a new note, gliding in pitch from `from`.
    pub fn trigger(&mut self, note: u8, velocity: f32, age: u64, from: f32, s: &Settings) {
        let was_active = self.is_active();
        self.note = note;
        self.velocity = velocity;
        self.age = age;
        self.pitch = from;
        self.set_target(note, s);
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let ph = (self.seed >> 8) as f64 / (1u32 << 24) as f64;
        self.osc = [Osc::new(s.osc[0].position, ph), Osc::new(s.osc[1].position, (ph + 0.37) % 1.0)];
        if !was_active {
            self.filt = [[Svf::default(); 4]; 2];
            self.prev_out = 0.0;
        }
        self.aenv.gate_on();
        self.fenv.gate_on();
    }

    /// Mono legato: glide to a new note without restarting the envelopes.
    pub fn set_target(&mut self, note: u8, s: &Settings) {
        self.note = note;
        self.target = note as f32;
        self.glide_step = if s.glide_samples < 1.0 { f32::INFINITY } else { (self.target - self.pitch).abs() / s.glide_samples };
    }

    pub fn release(&mut self) {
        self.aenv.gate_off();
        self.fenv.gate_off();
    }

    pub fn kill(&mut self) {
        self.aenv = Env::new();
        self.fenv = Env::new();
    }

    #[inline]
    pub fn render(&mut self, s: &Settings, src: &Sample, out: &mut [f32; 2]) {
        if !self.is_active() {
            return;
        }
        let amp = self.aenv.next(&s.aenv);
        let fenv = self.fenv.next(&s.fenv);
        if !self.is_active() {
            return;
        }

        // Glide (constant time, whatever the interval).
        let d = self.target - self.pitch;
        self.pitch = if d.abs() <= self.glide_step { self.target } else { self.pitch + self.glide_step * d.signum() };

        // Feedback bends both oscillators' read position by the last output.
        let pm = (s.feedback * s.feedback * self.prev_out * 0.5) as f64;
        let a_raw = self.osc[0].render(&s.osc[0], self.pitch, pm, src, s.sr);
        let b_raw = self.osc[1].render(&s.osc[1], self.pitch, pm, src, s.sr);
        let a = a_raw * ((1.0 - s.ring) + s.ring * b_raw * 1.5) * s.osc[0].level;
        let b = b_raw * s.osc[1].level;

        let (wl, wr) = (0.5 + 0.5 * s.width, 0.5 - 0.5 * s.width);
        let mut l = a * wl + b * wr;
        let mut r = a * wr + b * wl;

        // Filter: cutoff moves with envelope, key and velocity.
        let vel_scale = 1.0 - s.filter_vel + s.filter_vel * self.velocity;
        let octaves = s.filter_env * 6.0 * fenv * vel_scale + s.filter_key * (self.pitch - 60.0) / 12.0;
        let fc = (s.cutoff * 2f32.powf(octaves)).clamp(20.0, s.sr * 0.45);
        let g = (std::f32::consts::PI * fc / s.sr).tan();
        for st in 0..s.stages {
            let k = 1.0 / s.q[st];
            l = self.filt[0][st].lowpass(l, g, k);
            r = self.filt[1][st].lowpass(r, g, k);
        }
        // Gentle saturation keeps high resonance and feedback in check.
        l = l.tanh();
        r = r.tanh();
        self.prev_out = 0.5 * (l + r);

        let gain = amp * (0.3 + 0.7 * self.velocity) * 0.5;
        out[0] += l * gain;
        out[1] += r * gain;
    }
}
