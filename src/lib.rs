//! Wavedrift: two oscillators scan through a sound. Slow, they drag through
//! it like a scratched record; fast, they become tones shaped by it.

use nih_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::Arc;

mod builtins;
#[cfg(target_os = "linux")]
mod compat;
mod editor;
mod fx;
mod params;
mod presets;
mod sample;
mod voice;

use params::{OscParams, PointMotion, Poles, ScanMode, Source, VoiceMode, WdParams};
use std::sync::atomic::{AtomicI32, Ordering};
use sample::{Sample, SampleSlot};
use voice::{EnvSettings, OscSettings, Settings, Voice};

const NUM_VOICES: usize = 16;
const STACK: usize = 16;

pub struct Wavedrift {
    params: Arc<WdParams>,
    slot: Arc<SampleSlot>,
    sample_name: Arc<parking_lot::RwLock<String>>,
    /// Set by the loader when a file has loaded, so the window can switch
    /// Source to "Your Sample".
    loaded_flag: Arc<std::sync::atomic::AtomicBool>,
    builtins: Vec<Arc<Sample>>,
    user: Arc<Sample>,
    voices: Vec<Voice>,
    fx: fx::FxChain,
    sr: f32,
    note_counter: u64,
    last_note: Option<f32>,
    /// Held notes in mono mode, most recent last.
    held: [u8; STACK],
    held_len: usize,
    /// Points mode: where the scan is gliding from and to (0..1), and progress.
    pt_from: f32,
    pt_to: f32,
    pt_elapsed: f32,
    /// The point Random/Sequence motion is on, and progress to the next step (beats).
    auto_point: i32,
    step_pos: f64,
    rng: u32,
    /// Last key played, for Keys motion.
    key_note: Option<u8>,
    /// The point being played right now, for the dial (0 = not in points mode).
    shown_point: Arc<AtomicI32>,
}

impl Default for Wavedrift {
    fn default() -> Self {
        Self {
            params: Arc::new(WdParams::default()),
            slot: Arc::new(SampleSlot::default()),
            sample_name: Arc::new(parking_lot::RwLock::new(String::new())),
            loaded_flag: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            builtins: Vec::new(),
            user: Arc::new(Sample::empty()),
            voices: (0..NUM_VOICES).map(|i| Voice::new(0x9E37_79B9u32.wrapping_mul(i as u32 + 1))).collect(),
            fx: fx::FxChain::new(44100.0),
            sr: 44100.0,
            note_counter: 0,
            last_note: None,
            held: [0; STACK],
            held_len: 0,
            pt_from: 0.0,
            pt_to: 0.0,
            pt_elapsed: f32::INFINITY,
            auto_point: 1,
            step_pos: 0.0,
            rng: 0x2545_F491,
            key_note: None,
            shown_point: Arc::new(AtomicI32::new(0)),
        }
    }
}

fn osc_settings(p: &OscParams) -> OscSettings {
    OscSettings {
        mode: p.mode.value(),
        ratio: 2f32.powf(p.octave.value() as f32 + p.fine.value() / 12.0),
        window_ms: p.window.value(),
        tone_window: p.tone_window.value(),
        shape: p.shape.value(),
        position: p.position.value(),
        target: p.target.value(),
        drift: p.drift.value(),
        level: p.level.value(),
    }
}

impl Wavedrift {
    fn settings(&self) -> Settings {
        let p = &self.params;
        let sr = self.sr;
        let res = p.resonance.value();
        let peak = 0.7 + res * res * 18.0;
        let (stages, q) = match p.poles.value() {
            Poles::Two => (1, [peak, 0.0, 0.0, 0.0]),
            Poles::Four => (2, [0.541, peak.max(1.307), 0.0, 0.0]),
            Poles::Eight => (4, [0.510, 0.601, 0.900, peak.max(2.563)]),
        };
        Settings {
            sr,
            osc: [osc_settings(&p.osc_a), osc_settings(&p.osc_b)],
            grain: voice::GrainSettings {
                heads: p.heads.value() as usize,
                spray: p.spray.value().powi(2) * 0.1,
                jitter_span: p.jitter.value().powi(2) * 0.15,
                jitter_rate: p.jitter_rate.value(),
                glide_s: p.scan_glide.value() * 0.001,
                curve: p.scan_curve.value(),
                point_seg: 1.0 / p.points.value() as f32,
            },
            ring: p.ring.value(),
            feedback: p.feedback.value(),
            width: p.width.value(),
            glide_samples: p.glide.value() * 0.001 * sr,
            stages,
            q,
            cutoff: p.cutoff.value(),
            filter_env: p.filter_env.value(),
            filter_key: p.filter_key.value(),
            filter_vel: p.filter_vel.value(),
            fenv: EnvSettings::new(sr, p.f_attack.value(), p.f_decay.value(), p.f_sustain.value(), p.f_release.value()),
            aenv: EnvSettings::new(sr, p.attack.value(), p.decay.value(), p.sustain.value(), p.release.value()),
        }
    }

    fn fx_settings(&self, tempo: f32) -> fx::FxSettings {
        let p = &self.params;
        let echo_s = match p.echo_sync.value().beats() {
            Some(beats) => beats * 60.0 / tempo.max(20.0),
            None => p.echo_ms.value() * 0.001,
        }
        .min(4.0);
        fx::FxSettings {
            drive_gain: 1.0 + 40.0 * p.drive.value().powi(2),
            drive_tone_hz: p.drive_tone.value(),
            drive_mix: p.drive_mix.value(),
            flg_rate: p.flg_rate.value(),
            flg_depth: p.flg_depth.value(),
            flg_fb: p.flg_fb.value(),
            flg_mix: p.flg_mix.value(),
            echo_samples: echo_s * self.sr,
            echo_fb: p.echo_fb.value(),
            echo_damp_hz: p.echo_damp.value(),
            echo_pingpong: p.echo_pingpong.value(),
            echo_mix: p.echo_mix.value(),
            rev_size: p.rev_size.value(),
            rev_decay_s: p.rev_decay.value(),
            rev_damp_hz: p.rev_damp.value(),
            rev_mix: p.rev_mix.value(),
        }
    }

    /// Which point (1-based) to play this sample, moving Random/Sequence on.
    fn choose_point(&mut self, motion: PointMotion, manual: i32, points: i32, rate: f64, beats_per_sample: f64) -> i32 {
        match motion {
            PointMotion::Manual => manual.min(points),
            PointMotion::Keys => self.key_note.map_or(1, |n| n as i32 % points + 1),
            PointMotion::Random | PointMotion::Sequence => {
                self.step_pos += beats_per_sample;
                if self.step_pos >= rate {
                    self.step_pos %= rate;
                    self.auto_point = if motion == PointMotion::Sequence {
                        self.auto_point % points + 1
                    } else {
                        // A random point, never the same one twice in a row.
                        self.rng ^= self.rng << 13;
                        self.rng ^= self.rng >> 17;
                        self.rng ^= self.rng << 5;
                        let r = (self.rng % (points as u32 - 1)) as i32 + 1;
                        (self.auto_point - 1 + r) % points + 1
                    };
                }
                self.auto_point = self.auto_point.clamp(1, points);
                self.auto_point
            }
        }
    }

    /// Points mode: the scan point for this sample, gliding on jumps.
    fn next_point_base(&mut self, beats_per_sample: f64) -> Option<f32> {
        let p = self.params.clone();
        let motion = p.point_motion.value();
        if p.scan_mode.value() != ScanMode::Points && motion == PointMotion::Manual {
            self.shown_point.store(0, Ordering::Relaxed);
            return None;
        }
        let points = p.points.value();
        let chosen = self.choose_point(motion, p.point.value(), points, p.point_rate.value().beats() as f64, beats_per_sample);
        self.shown_point.store(chosen, Ordering::Relaxed);
        let target = (chosen - 1) as f32 / points as f32;
        let glide = p.point_glide.value() * 0.001;
        let t = if glide > 0.0 { (self.pt_elapsed / glide).min(1.0) } else { 1.0 };
        let current = self.pt_from + (self.pt_to - self.pt_from) * voice::shape_curve(t, p.scan_curve.value());
        if target != self.pt_to {
            // A new point was chosen: glide from wherever we are now.
            self.pt_from = if self.pt_elapsed.is_finite() { current } else { target };
            self.pt_to = target;
            self.pt_elapsed = 0.0;
            return Some(self.pt_from);
        }
        self.pt_elapsed += 1.0 / self.sr;
        Some(current)
    }

    fn pick_voice(&self) -> usize {
        self.voices
            .iter()
            .position(|v| !v.is_active())
            .or_else(|| {
                self.voices.iter().enumerate().filter(|(_, v)| v.is_releasing()).min_by_key(|(_, v)| v.age).map(|(i, _)| i)
            })
            .unwrap_or_else(|| self.voices.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i).unwrap_or(0))
    }

    fn note_on(&mut self, note: u8, velocity: f32, s: &Settings) {
        self.note_counter += 1;
        let from = self.last_note.unwrap_or(note as f32);
        self.last_note = Some(note as f32);
        self.key_note = Some(note);

        match self.params.voice_mode.value() {
            VoiceMode::Poly => {
                let i = self.pick_voice();
                self.voices[i].trigger(note, velocity, self.note_counter, from, s);
            }
            VoiceMode::Mono => {
                // Remember the held note (drop the oldest if the stack is full).
                if self.held_len == STACK {
                    self.held.copy_within(1.., 0);
                    self.held_len -= 1;
                }
                self.held[self.held_len] = note;
                self.held_len += 1;

                let v = &mut self.voices[0];
                if v.is_active() && !v.is_releasing() {
                    v.set_target(note, s); // legato: glide, don't retrigger
                } else {
                    v.trigger(note, velocity, self.note_counter, from, s);
                }
            }
        }
    }

    fn note_off(&mut self, note: u8, s: &Settings) {
        match self.params.voice_mode.value() {
            VoiceMode::Poly => self
                .voices
                .iter_mut()
                .filter(|v| v.note == note && v.is_active() && !v.is_releasing())
                .for_each(Voice::release),
            VoiceMode::Mono => {
                if let Some(i) = self.held[..self.held_len].iter().position(|&n| n == note) {
                    self.held.copy_within(i + 1..self.held_len, i);
                    self.held_len -= 1;
                }
                let v = &mut self.voices[0];
                if self.held_len == 0 {
                    v.release();
                } else if v.note == note {
                    // Fall back to the most recent note still held.
                    let back = self.held[self.held_len - 1];
                    v.set_target(back, s);
                    self.last_note = Some(back as f32);
                }
            }
        }
    }
}

impl Plugin for Wavedrift {
    const NAME: &'static str = "Wavedrift";
    const VENDOR: &'static str = "Personal";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(
            self.params.clone(),
            self.slot.clone(),
            self.sample_name.clone(),
            self.loaded_flag.clone(),
            self.shown_point.clone(),
        )
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sr = buffer_config.sample_rate;
        self.fx = fx::FxChain::new(self.sr);
        if self.builtins.is_empty() {
            self.builtins = builtins::all().into_iter().map(Arc::new).collect();
        }

        let saved = self.params.sample_path.read().map(|p| p.clone()).unwrap_or_default();
        if !saved.is_empty() && self.user.path != saved {
            match Sample::load(std::path::Path::new(&saved)) {
                Ok(s) => {
                    *self.sample_name.write() = s.name.clone();
                    self.user = Arc::new(s);
                }
                Err(e) => {
                    nih_log!("could not reload {saved}: {e}");
                    *self.sample_name.write() =
                        format!("Couldn't find {}", saved.rsplit('/').next().unwrap_or(""));
                }
            }
        }
        true
    }

    fn reset(&mut self) {
        self.voices.iter_mut().for_each(Voice::kill);
        self.held_len = 0;
        self.fx.clear();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.slot.take_into(&mut self.user);
        let s = self.settings();
        let tempo = context.transport().tempo.unwrap_or(120.0) as f32;
        let fxs = self.fx_settings(tempo);
        self.fx.update(&fxs);
        let beats_per_sample = tempo as f64 / 60.0 / self.sr as f64;
        // Keep stepped point motion locked to the song while it plays.
        let t = context.transport();
        if let (true, Some(pos)) = (t.playing, t.pos_beats()) {
            let rate = self.params.point_rate.value().beats() as f64;
            let synced = pos.rem_euclid(rate);
            // If the song crossed a step since last block, make sure it still fires.
            self.step_pos = if self.step_pos - synced > rate * 0.5 { synced + rate - beats_per_sample } else { synced };
        }

        let mut next_event = context.next_event();
        for (i, mut frame_out) in buffer.iter_samples().enumerate() {
            while let Some(event) = next_event {
                if event.timing() > i as u32 {
                    break;
                }
                match event {
                    NoteEvent::NoteOn { note, velocity, .. } => self.note_on(note, velocity, &s),
                    NoteEvent::NoteOff { note, .. } => self.note_off(note, &s),
                    NoteEvent::Choke { note, .. } => {
                        self.voices.iter_mut().filter(|v| v.note == note).for_each(Voice::kill)
                    }
                    _ => {}
                }
                next_event = context.next_event();
            }

            let point_base = self.next_point_base(beats_per_sample);
            let src: &Sample = match self.params.source.value() {
                Source::User if self.user.len() > 2 => &self.user,
                Source::User => &self.builtins[0],
                other => &self.builtins[other as usize],
            };
            let mut frame = [0.0f32; 2];
            for v in self.voices.iter_mut().filter(|v| v.is_active()) {
                v.render(&s, point_base, src, &mut frame);
            }
            let (l, r) = self.fx.process(frame[0], frame[1], &fxs);
            let gain = self.params.gain.smoothed.next();
            let frame = [l, r];
            for (ch, out) in frame_out.iter_mut().enumerate() {
                *out = frame[ch.min(1)] * gain;
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for Wavedrift {
    const CLAP_ID: &'static str = "personal.wavedrift";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Wave-scanning synth: two oscillators drift through a sound");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Sampler, ClapFeature::Stereo];
}

impl Vst3Plugin for Wavedrift {
    const VST3_CLASS_ID: [u8; 16] = *b"WavedriftPersnl1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Sampler];
}

nih_export_clap!(Wavedrift);
nih_export_vst3!(Wavedrift);

#[cfg(test)]
mod tests {
    use super::*;
    use params::{OscMode, Shape};

    fn plugin() -> Wavedrift {
        let mut w = Wavedrift::default();
        w.sr = 48000.0;
        w.builtins = builtins::all().into_iter().map(Arc::new).collect();
        w
    }

    /// Plays `notes` for 3 s, releases, renders 5 s more (long release tails). Returns stereo output.
    fn play(w: &mut Wavedrift, s: &Settings, src: usize, notes: &[u8]) -> Vec<f32> {
        for &n in notes {
            w.note_on(n, 0.9, s);
        }
        let src = w.builtins[src].clone();
        let mut out = Vec::new();
        for i in 0..(48000 * 8) {
            if i == 48000 * 3 {
                for &n in notes {
                    w.note_off(n, s);
                }
            }
            let mut f = [0.0f32; 2];
            for v in w.voices.iter_mut() {
                v.render(s, None, &src, &mut f);
            }
            out.push(f[0] * 0.5);
            out.push(f[1] * 0.5);
        }
        out
    }

    fn check(label: &str, out: &[f32]) -> (f32, f32) {
        assert!(out.iter().all(|v| v.is_finite()), "{label}: NaN/inf");
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let rms = (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt();
        println!("{label:<34} peak {peak:.3}  rms {rms:.4}");
        assert!(rms > 0.005, "{label}: too quiet");
        assert!(peak < 1.0, "{label}: clipping");
        (peak, rms)
    }

    fn save(name: &str, out: &[f32]) {
        if let Ok(dir) = std::env::var("WD_RENDER") {
            let spec = hound::WavSpec { channels: 2, sample_rate: 48000, bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float };
            let mut wr = hound::WavWriter::create(format!("{dir}/{name}.wav"), spec).unwrap();
            out.iter().for_each(|v| wr.write_sample(*v).unwrap());
            wr.finalize().unwrap();
        }
    }

    #[test]
    fn every_source_poly_chord() {
        for (i, name) in ["vowels", "glass", "swarm", "noise-wash", "grit"].iter().enumerate() {
            let mut w = plugin();
            let s = w.settings();
            let out = play(&mut w, &s, i, &[48, 55, 60, 64]);
            check(&format!("poly chord / {name}"), &out);
            assert_eq!(w.voices.iter().filter(|v| v.is_active()).count(), 0, "{name}: voices didn't finish");
            save(&format!("pad-{name}"), &out);
        }
    }

    #[test]
    fn mono_bass_with_glide_and_extremes() {
        let mut w = plugin();
        let mut s = w.settings();
        // Bass-ish: steep filter, envelope, max resonance, heavy feedback & ring mod.
        s.stages = 4;
        s.q = [0.510, 0.601, 0.900, 0.7 + 18.0];
        s.cutoff = 200.0;
        s.filter_env = 0.8;
        s.feedback = 1.0;
        s.ring = 1.0;
        s.glide_samples = 0.15 * 48000.0;
        s.osc[0].octave_down();
        // Mono mode is a param; drive the voice directly the same way mono does.
        w.voices[0].trigger(36, 0.9, 1, 36.0, &s);
        let src = w.builtins[4].clone();
        let mut out = Vec::new();
        for i in 0..(48000 * 3) {
            if i == 24000 { w.voices[0].set_target(43, &s); } // legato slide up
            if i == 48000 { w.voices[0].set_target(31, &s); }
            if i == 96000 { w.voices[0].release(); }
            let mut f = [0.0f32; 2];
            w.voices[0].render(&s, None, &src, &mut f);
            out.push(f[0] * 0.5);
            out.push(f[1] * 0.5);
        }
        check("mono bass, extremes", &out);
        save("bass-grit", &out);
    }

    #[test]
    fn scratch_mode_every_shape() {
        for shape in [Shape::Smooth, Shape::Forward, Shape::BackForth] {
            let mut w = plugin();
            let mut s = w.settings();
            for o in s.osc.iter_mut() {
                o.mode = OscMode::Scratch;
                o.window_ms = 800.0;
                o.shape = shape;
            }
            s.aenv = EnvSettings::new(48000.0, 5.0, 100.0, 1.0, 500.0);
            let out = play(&mut w, &s, 0, &[60]);
            let label = match shape { Shape::Smooth => "smooth", Shape::Forward => "forward", Shape::BackForth => "back-forth" };
            check(&format!("scratch / {label}"), &out);
            save(&format!("scratch-{label}"), &out);
        }
    }

    #[test]
    fn grain_extremes_and_user_sample() {
        let mut w = plugin();
        // Use one of the user's stems if given, so the render is a real-world check.
        if let Ok(path) = std::env::var("WD_SAMPLE") {
            w.builtins[0] = Arc::new(Sample::load(std::path::Path::new(&path)).unwrap());
        }
        let mut s = w.settings();
        s.grain.heads = 8;
        s.grain.spray = 0.1;
        s.grain.jitter_span = 0.15;
        s.grain.jitter_rate = 40.0;
        for shape in [Shape::Smooth, Shape::Forward, Shape::BackForth] {
            for o in s.osc.iter_mut() { o.shape = shape; }
            let out = play(&mut w, &s, 0, &[48, 55, 60]);
            check("grain extremes", &out);
        }
        // Default grain settings on the (user) sample, for listening.
        let mut w2 = plugin();
        w2.builtins[0] = w.builtins[0].clone();
        let s2 = w2.settings();
        let out = play(&mut w2, &s2, 0, &[48, 55, 60, 63]);
        check("defaults on sample", &out);
        save("grainy-defaults", &out);
    }

    fn fx_all_on(w: &Wavedrift) -> fx::FxSettings {
        let mut f = w.fx_settings(140.0);
        f.drive_mix = 0.5;
        f.flg_mix = 0.6;
        f.echo_mix = 0.4;
        f.rev_mix = 0.5;
        f
    }

    /// Runs `input` (stereo) through the chain, then `tail_s` of silence.
    fn run_fx(fx: &mut fx::FxChain, f: &fx::FxSettings, input: &[f32], tail_s: f32) -> Vec<f32> {
        fx.update(f);
        let mut out = Vec::new();
        let tail = (48000.0 * tail_s) as usize;
        for i in 0..input.len() / 2 + tail {
            let (l, r) = if i < input.len() / 2 { (input[2 * i], input[2 * i + 1]) } else { (0.0, 0.0) };
            let (a, b) = fx.process(l, r, f);
            out.push(a);
            out.push(b);
        }
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn effects_extremes_stay_stable_and_decay() {
        let mut w = plugin();
        let s = w.settings();
        let dry = play(&mut w, &s, 0, &[48, 55, 60]);
        let base = fx_all_on(&w);

        let cases: [(&str, fn(&mut fx::FxSettings)); 6] = [
            ("all effects on", |_| {}),
            ("drive max", |f| { f.drive_gain = 41.0; f.drive_mix = 1.0; }),
            ("flanger fb +90%", |f| { f.flg_fb = 0.9; f.flg_mix = 1.0; f.flg_depth = 1.0; }),
            ("flanger fb -90%", |f| { f.flg_fb = -0.9; f.flg_mix = 1.0; f.flg_rate = 10.0; }),
            ("echo fb 95%", |f| { f.echo_fb = 0.95; f.echo_mix = 1.0; f.echo_damp_hz = 18000.0; }),
            ("reverb 30 s, size max", |f| { f.rev_decay_s = 30.0; f.rev_size = 1.0; f.rev_mix = 1.0; f.rev_damp_hz = 18000.0; }),
        ];
        for (label, tweak) in cases {
            let mut f = fx_all_on(&w);
            tweak(&mut f);
            let mut chain = fx::FxChain::new(48000.0);
            let out = run_fx(&mut chain, &f, &dry, 12.0);
            assert!(out.iter().all(|v| v.is_finite()), "{label}: NaN/inf");
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let n = out.len();
            let early = rms(&out[n - 2 * 48000 * 11..n - 2 * 48000 * 10]); // 1 s after input ends
            let late = rms(&out[n - 2 * 48000..]);                        // last second
            println!("{label:<24} peak {peak:.3}  tail rms 1s-after {early:.5} -> end {late:.5}");
            assert!(peak < 1.5, "{label}: too loud / running away");
            assert!(late <= early * 1.05 + 1e-6, "{label}: tail is growing, not fading");
        }
        let _ = base;

        // A listening render: grainy defaults + all effects.
        let mut chain = fx::FxChain::new(48000.0);
        let out = run_fx(&mut chain, &fx_all_on(&w), &dry, 4.0);
        save("with-effects", &out);
    }

    /// Points mode: different points must sound different, and jumping
    /// mid-note (8 jumps in 2 s) must stay clean.
    #[test]
    fn scan_points_jump() {
        let render_at = |bases: &dyn Fn(usize) -> f32| {
            let mut w = plugin();
            let s = w.settings();
            w.note_on(60, 0.9, &s);
            let src = w.builtins[0].clone(); // Vowels: changes vowel along its length
            let mut out = Vec::new();
            for i in 0..96000 {
                let mut f = [0.0f32; 2];
                for v in w.voices.iter_mut() {
                    v.render(&s, Some(bases(i)), &src, &mut f);
                }
                out.push(f[0]);
            }
            out
        };
        // Brightness proxy: average size of sample-to-sample change vs level.
        let bright = |x: &[f32]| {
            let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            let a: f32 = x.iter().map(|v| v.abs()).sum();
            d / a.max(1e-9)
        };
        let p1 = render_at(&|_| 0.0 / 8.0);
        let p3 = render_at(&|_| 2.0 / 8.0);
        let p6 = render_at(&|_| 5.0 / 8.0);
        let (b1, b3, b6) = (bright(&p1[48000..]), bright(&p3[48000..]), bright(&p6[48000..]));
        println!("brightness at point 1: {b1:.4}, point 3: {b3:.4}, point 6: {b6:.4}");
        let spread = b1.max(b3).max(b6) / b1.min(b3).min(b6);
        assert!(spread > 1.15, "points sound too alike ({spread:.2}x)");

        let jumpy = render_at(&|i| ((i / 12000) % 8) as f32 / 8.0);
        assert!(jumpy.iter().all(|v| v.is_finite()));
        let peak = jumpy.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!("8 jumps in 2 s: peak {peak:.3}");
        assert!(peak < 1.0);
        save("points-jumping", &jumpy.iter().flat_map(|v| [*v * 0.5, *v * 0.5]).collect::<Vec<_>>());
    }

    impl OscSettings {
        fn octave_down(&mut self) { self.ratio *= 0.5; }
    }
    /// Every factory preset names real settings and loads the values meant.
    #[test]
    fn factory_presets_load() {
        let p = WdParams::default();
        let bank = p.presets.read().unwrap().clone();
        assert_eq!(bank.slots.len(), 8);
        let ids = presets::preset_params(&p);
        for preset in &bank.slots {
            assert_eq!(preset.values.len(), ids.len(), "{} is missing settings", preset.name);
            assert!(!preset.values.contains_key("source") && !preset.values.contains_key("gain"));
        }
        let ptr = |id: &str| ids.iter().find(|(i, _)| i == id).unwrap().1;
        let plain = |slot: usize, id: &str| unsafe { ptr(id).preview_plain(bank.slots[slot].values[id]) };
        assert_eq!(plain(3, "vmode"), 1.0, "Deep Root should be mono");
        assert!((plain(3, "cutoff") - 600.0).abs() < 1.0);
        assert_eq!(plain(6, "points"), 16.0);
        assert_eq!(plain(7, "ptmotion"), 3.0, "Key Mosaic should use Keys");
        println!("presets: {}", bank.slots.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "));
    }

    /// Sequence steps in order on the beat; Random never repeats; Keys follows the key.
    #[test]
    fn point_motion() {
        let mut w = plugin();
        let bps = 120.0 / 60.0 / 48000.0; // 120 bpm
        let mut seq = Vec::new();
        let mut last = 0;
        for _ in 0..(48000 * 4) {
            let pt = w.choose_point(PointMotion::Sequence, 1, 8, 0.25, bps);
            if pt != last {
                seq.push(pt);
                last = pt;
            }
        }
        // 4 s at 120 bpm = 8 beats = 32 sixteenths.
        assert!((31..=33).contains(&seq.len()), "{} steps", seq.len());
        assert!(seq.windows(2).all(|w| w[1] == w[0] % 8 + 1), "{seq:?}");

        let mut prev = w.auto_point;
        let mut seen = [false; 9];
        for _ in 0..200 {
            w.step_pos = 1.0;
            let pt = w.choose_point(PointMotion::Random, 1, 8, 0.25, bps);
            assert!((1..=8).contains(&pt) && pt != prev);
            seen[pt as usize] = true;
            prev = pt;
        }
        assert!(seen[1..].iter().all(|s| *s), "random never reached some points");

        let s = w.settings();
        w.note_on(62, 0.9, &s);
        assert_eq!(w.choose_point(PointMotion::Keys, 1, 12, 1.0, bps), 62 % 12 + 1);
        assert_eq!(w.choose_point(PointMotion::Manual, 5, 8, 1.0, bps), 5);
        assert_eq!(w.choose_point(PointMotion::Manual, 30, 8, 1.0, bps), 8);
    }

}
