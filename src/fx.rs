//! Effects chain: drive (with speaker-style tone) → flanger → echo → reverb.
//! All memory is allocated in `FxChain::new`, never while audio is running.

use std::f32::consts::TAU;

pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    pub fn new(max: usize) -> Self {
        Self { buf: vec![0.0; max.max(8)], pos: 0 }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }
    /// Reads the signal from `d` samples ago (fractional, linear interpolation).
    #[inline]
    fn read(&self, d: f32) -> f32 {
        let n = self.buf.len();
        let d = d.clamp(1.0, (n - 2) as f32);
        let i = d as usize;
        let frac = d - i as f32;
        let a = self.buf[(self.pos + n - i) % n];
        let b = self.buf[(self.pos + n - i - 1) % n];
        a + (b - a) * frac
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Biquad {
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b0 = b[0] / a[0];
        self.b1 = b[1] / a[0];
        self.b2 = b[2] / a[0];
        self.a1 = a[1] / a[0];
        self.a2 = a[2] / a[0];
    }
    fn lowpass(&mut self, fc: f32, q: f32, sr: f32) {
        let w = TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        self.set([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]);
    }
    fn highpass(&mut self, fc: f32, q: f32, sr: f32) {
        let w = TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        self.set([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]);
    }
    fn peak(&mut self, fc: f32, q: f32, db: f32, sr: f32) {
        let a = 10f32.powf(db / 40.0);
        let w = TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let al = s / (2.0 * q);
        self.set([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a]);
    }
    #[inline]
    fn tick(&mut self, x: f32, ch: usize) -> f32 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }
    fn clear(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }
}

/// Per-block effect settings.
pub struct FxSettings {
    pub drive_gain: f32,
    pub drive_tone_hz: f32,
    pub drive_mix: f32,
    pub flg_rate: f32,
    pub flg_depth: f32,
    pub flg_fb: f32,
    pub flg_mix: f32,
    pub echo_samples: f32,
    pub echo_fb: f32,
    pub echo_damp_hz: f32,
    pub echo_pingpong: bool,
    pub echo_mix: f32,
    pub rev_size: f32,
    pub rev_decay_s: f32,
    pub rev_damp_hz: f32,
    pub rev_mix: f32,
}

const REV_LINES: usize = 8;
/// Reverb line lengths in ms at Size 100%. Spread out so echoes don't line up.
const REV_MS: [f32; REV_LINES] = [53.1, 59.3, 66.7, 71.9, 78.7, 84.3, 91.1, 97.9];
const REV_MAX_SCALE: f32 = 1.6;
const DIFF_MS: [f32; 4] = [4.7, 3.6, 12.7, 9.3];

pub struct FxChain {
    sr: f32,
    // Drive / speaker tone
    cab_hp: Biquad,
    cab_mid: Biquad,
    cab_lp: Biquad,
    last_tone: f32,
    // Flanger
    flg: [DelayLine; 2],
    flg_phase: f32,
    // Echo
    echo: [DelayLine; 2],
    echo_cur: f32,
    echo_lp: [f32; 2],
    // Reverb
    diff: [[DelayLine; 4]; 2],
    rev: [DelayLine; REV_LINES],
    rev_lp: [f32; REV_LINES],
    rev_mod: [f32; REV_LINES],
}

impl FxChain {
    pub fn new(sr: f32) -> Self {
        let ms = |m: f32| (m * 0.001 * sr) as usize + 4;
        let line = |m: f32| DelayLine::new(ms(m));
        Self {
            sr,
            cab_hp: Biquad::default(),
            cab_mid: Biquad::default(),
            cab_lp: Biquad::default(),
            last_tone: -1.0,
            flg: [line(15.0), line(15.0)],
            flg_phase: 0.0,
            echo: [line(4100.0), line(4100.0)],
            echo_cur: 0.0,
            echo_lp: [0.0; 2],
            diff: std::array::from_fn(|_| std::array::from_fn(|i| line(DIFF_MS[i] * 1.2))),
            rev: std::array::from_fn(|i| line(REV_MS[i] * REV_MAX_SCALE + 3.0)),
            rev_lp: [0.0; REV_LINES],
            rev_mod: std::array::from_fn(|i| i as f32 * 0.37),
        }
    }

    pub fn clear(&mut self) {
        for b in [&mut self.cab_hp, &mut self.cab_mid, &mut self.cab_lp] {
            b.clear();
        }
        self.flg.iter_mut().for_each(DelayLine::clear);
        self.echo.iter_mut().for_each(DelayLine::clear);
        self.diff.iter_mut().flatten().for_each(DelayLine::clear);
        self.rev.iter_mut().for_each(DelayLine::clear);
        self.echo_lp = [0.0; 2];
        self.rev_lp = [0.0; REV_LINES];
    }

    /// Call once per block before `process`.
    pub fn update(&mut self, s: &FxSettings) {
        if (s.drive_tone_hz - self.last_tone).abs() > 1.0 {
            self.last_tone = s.drive_tone_hz;
            self.cab_hp.highpass(80.0, 0.7, self.sr);
            self.cab_mid.peak(1600.0, 0.8, 3.0, self.sr);
            self.cab_lp.lowpass(s.drive_tone_hz.min(self.sr * 0.45), 0.8, self.sr);
        }
        if self.echo_cur == 0.0 {
            self.echo_cur = s.echo_samples;
        }
    }

    #[inline]
    pub fn process(&mut self, mut l: f32, mut r: f32, s: &FxSettings) -> (f32, f32) {
        let sr = self.sr;

        // --- Drive: saturation, then speaker-style tone shaping ---
        if s.drive_mix > 0.0 {
            let mut wet = [l, r];
            for (ch, w) in wet.iter_mut().enumerate() {
                // A small offset makes the clipping uneven, which sounds warmer.
                let y = (*w * s.drive_gain + 0.1).tanh() - 0.1f32.tanh();
                let y = self.cab_hp.tick(y, ch);
                let y = self.cab_mid.tick(y, ch);
                *w = self.cab_lp.tick(y, ch) / s.drive_gain.sqrt();
            }
            l += (wet[0] - l) * s.drive_mix;
            r += (wet[1] - r) * s.drive_mix;
        }

        // --- Flanger: a very short, sweeping delay mixed with the dry sound ---
        if s.flg_mix > 0.0 {
            self.flg_phase = (self.flg_phase + s.flg_rate / sr) % 1.0;
            let mut io = [l, r];
            for (ch, x) in io.iter_mut().enumerate() {
                let ph = self.flg_phase + ch as f32 * 0.25;
                let d_ms = 0.3 + s.flg_depth * 6.0 * (0.5 + 0.5 * (TAU * ph).sin());
                let d = self.flg[ch].read(d_ms * 0.001 * sr);
                self.flg[ch].write(*x + d * s.flg_fb);
                *x = (*x + d * s.flg_mix) / (1.0 + 0.5 * s.flg_mix);
            }
            l = io[0];
            r = io[1];
        }

        // --- Echo: tempo-synced repeats that get darker as they fade ---
        if s.echo_mix > 0.0 {
            // Glide toward a new delay time instead of jumping (no clicks).
            self.echo_cur += (s.echo_samples - self.echo_cur) * 0.0005;
            let a = 1.0 - (-TAU * s.echo_damp_hz / sr).exp();
            let dl = self.echo[0].read(self.echo_cur);
            let dr = self.echo[1].read(self.echo_cur);
            self.echo_lp[0] += (dl - self.echo_lp[0]) * a;
            self.echo_lp[1] += (dr - self.echo_lp[1]) * a;
            let (fl, fr) = (self.echo_lp[0] * s.echo_fb, self.echo_lp[1] * s.echo_fb);
            if s.echo_pingpong {
                // Input enters on the left; each repeat bounces to the other side.
                self.echo[0].write(0.5 * (l + r) + fr);
                self.echo[1].write(fl);
            } else {
                self.echo[0].write(l + fl);
                self.echo[1].write(r + fr);
            }
            l += dl * s.echo_mix;
            r += dr * s.echo_mix;
        }

        // --- Reverb: diffusion, then an 8-line feedback network ---
        if s.rev_mix > 0.0 {
            let mut inp = [l, r];
            for (ch, x) in inp.iter_mut().enumerate() {
                for (i, ap) in self.diff[ch].iter_mut().enumerate() {
                    let d = ap.read(DIFF_MS[i] * 0.001 * sr * (1.0 + 0.07 * ch as f32));
                    let v = *x + 0.6 * d;
                    ap.write(v);
                    *x = d - 0.6 * v;
                }
            }

            let scale = 0.3 + (REV_MAX_SCALE - 0.3) * s.rev_size;
            let a = 1.0 - (-TAU * s.rev_damp_hz / sr).exp();
            let mut v = [0.0f32; REV_LINES];
            for i in 0..REV_LINES {
                // Slow, tiny wobble in each line's length keeps it from ringing.
                self.rev_mod[i] = (self.rev_mod[i] + (0.1 + 0.11 * i as f32) / sr) % 1.0;
                let len_s = REV_MS[i] * 0.001 * scale;
                let d = len_s * sr + 0.0004 * sr * (TAU * self.rev_mod[i]).sin();
                let x = self.rev[i].read(d);
                self.rev_lp[i] += (x - self.rev_lp[i]) * a;
                let g = 10f32.powf(-3.0 * len_s / s.rev_decay_s.max(0.05));
                v[i] = self.rev_lp[i] * g;
            }
            let out_l = v[0] + v[2] + v[4] + v[6];
            let out_r = v[1] + v[3] + v[5] + v[7];
            hadamard8(&mut v);
            for (i, line) in self.rev.iter_mut().enumerate() {
                line.write(v[i] + inp[i & 1] * 0.5);
            }
            l = l * (1.0 - 0.5 * s.rev_mix) + out_l * 0.35 * s.rev_mix;
            r = r * (1.0 - 0.5 * s.rev_mix) + out_r * 0.35 * s.rev_mix;
        }

        (l, r)
    }
}

/// Mixes 8 values so every line feeds every other, keeping total energy.
#[inline]
fn hadamard8(v: &mut [f32; 8]) {
    let mut h = 1;
    while h < 8 {
        let mut i = 0;
        while i < 8 {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    let k = 1.0 / 8f32.sqrt();
    v.iter_mut().for_each(|x| *x *= k);
}
