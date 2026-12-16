//! Wavedrift's controls.

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum Source {
    Vowels,
    Glass,
    Swarm,
    #[name = "Noise Wash"]
    NoiseWash,
    Grit,
    #[name = "Your Sample"]
    User,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum OscMode {
    Tone,
    Scratch,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum Shape {
    /// Two overlapping read heads crossfading: smooth, no buzz.
    Smooth,
    /// Read forward and jump back: brighter, buzzier.
    Forward,
    /// Read forward then backward: like scratching a record.
    #[name = "Back & Forth"]
    BackForth,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum ScanMode {
    /// Each note glides from Scan Position to Scan Target.
    Glide,
    /// The sound is divided into points; jump between them.
    Points,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum PointMotion {
    /// You choose the point (dial or Point slider).
    Manual,
    /// Jump to a random point in time with the song.
    Random,
    /// Step through the points in order, in time with the song.
    Sequence,
    /// The key you play picks the point.
    Keys,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum StepRate {
    #[name = "1/16"]
    Sixteenth,
    #[name = "1/8"]
    Eighth,
    #[name = "1/4"]
    Quarter,
    #[name = "1/2"]
    Half,
    #[name = "1 bar"]
    Bar,
    #[name = "2 bars"]
    TwoBars,
}

impl StepRate {
    pub fn beats(self) -> f32 {
        match self {
            StepRate::Sixteenth => 0.25,
            StepRate::Eighth => 0.5,
            StepRate::Quarter => 1.0,
            StepRate::Half => 2.0,
            StepRate::Bar => 4.0,
            StepRate::TwoBars => 8.0,
        }
    }
}

/// One preset slot: a name and every sound setting, as normalized values.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Preset {
    pub name: String,
    pub values: HashMap<String, f32>,
}

/// The eight preset slots the numbered buttons switch between.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct PresetBank {
    pub active: usize,
    pub slots: Vec<Preset>,
}

/// Settings presets leave alone: the sample choice, loudness and the morph
/// time itself.
pub const NOT_IN_PRESETS: &[&str] = &["source", "gain", "morph"];

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum VoiceMode {
    Poly,
    Mono,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum Poles {
    #[name = "2-pole (soft)"]
    Two,
    #[name = "4-pole"]
    Four,
    #[name = "8-pole (steep)"]
    Eight,
}

#[derive(Enum, PartialEq, Eq, Clone, Copy)]
pub enum EchoSync {
    #[name = "Free (ms)"]
    Free,
    #[name = "1/16"]
    Sixteenth,
    #[name = "1/8"]
    Eighth,
    #[name = "1/8 dotted"]
    EighthDotted,
    #[name = "1/4"]
    Quarter,
    #[name = "1/4 dotted"]
    QuarterDotted,
    #[name = "1/2"]
    Half,
    #[name = "1 bar"]
    Bar,
}

impl EchoSync {
    /// Length in beats, or None for free time.
    pub fn beats(self) -> Option<f32> {
        Some(match self {
            EchoSync::Free => return None,
            EchoSync::Sixteenth => 0.25,
            EchoSync::Eighth => 0.5,
            EchoSync::EighthDotted => 0.75,
            EchoSync::Quarter => 1.0,
            EchoSync::QuarterDotted => 1.5,
            EchoSync::Half => 2.0,
            EchoSync::Bar => 4.0,
        })
    }
}

#[derive(Params)]
pub struct OscParams {
    #[id = "mode"]
    pub mode: EnumParam<OscMode>,
    #[id = "oct"]
    pub octave: IntParam,
    #[id = "fine"]
    pub fine: FloatParam,
    #[id = "window"]
    pub window: FloatParam,
    /// Tone mode window, in cycles of the note: 1x = the sample's natural tone.
    #[id = "twin"]
    pub tone_window: FloatParam,
    #[id = "shape"]
    pub shape: EnumParam<Shape>,
    #[id = "pos"]
    pub position: FloatParam,
    #[id = "target"]
    pub target: FloatParam,
    #[id = "drift"]
    pub drift: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
}

impl OscParams {
    fn new(tag: &str, fine: f32, window: f32, position: f32, target: f32, drift: f32, level: f32) -> Self {
        let n = |s: &str| format!("{tag} {s}");
        Self {
            mode: EnumParam::new(n("Mode"), OscMode::Tone),
            octave: IntParam::new(n("Octave"), 0, IntRange::Linear { min: -3, max: 3 }),
            fine: FloatParam::new(n("Fine"), fine, FloatRange::Linear { min: -12.0, max: 12.0 })
                .with_step_size(0.01)
                .with_unit(" st"),
            window: time_param(&n("Scratch Window"), 5.0, 4000.0, window),
            tone_window: FloatParam::new(
                n("Tone Window"),
                1.0,
                FloatRange::Skewed { min: 0.25, max: 32.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_value_to_string(Arc::new(|v| format!("{v:.2}x"))),
            shape: EnumParam::new(n("Shape"), Shape::Smooth),
            position: percent(&n("Scan Position"), position),
            target: percent(&n("Scan Target"), target),
            drift: FloatParam::new(
                n("Scan Drift"),
                drift,
                FloatRange::SymmetricalSkewed {
                    min: -0.5,
                    max: 0.5,
                    factor: FloatRange::skew_factor(-2.0),
                    center: 0.0,
                },
            )
            .with_value_to_string(Arc::new(|v| format!("{:+.1} %/s", v * 100.0))),
            level: percent(&n("Level"), level),
        }
    }
}

#[derive(Params)]
pub struct WdParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[persist = "sample-path"]
    pub sample_path: Arc<RwLock<String>>,
    #[persist = "presets"]
    pub presets: Arc<RwLock<PresetBank>>,

    /// How long switching preset takes to slide from one sound to the next.
    #[id = "morph"]
    pub morph_time: FloatParam,

    #[id = "source"]
    pub source: EnumParam<Source>,

    #[nested(id_prefix = "a", group = "Oscillator A")]
    pub osc_a: OscParams,
    #[nested(id_prefix = "b", group = "Oscillator B")]
    pub osc_b: OscParams,

    #[id = "scanmode"]
    pub scan_mode: EnumParam<ScanMode>,
    #[id = "points"]
    pub points: IntParam,
    #[id = "point"]
    pub point: IntParam,
    #[id = "ptglide"]
    pub point_glide: FloatParam,
    #[id = "ptmotion"]
    pub point_motion: EnumParam<PointMotion>,
    #[id = "ptrate"]
    pub point_rate: EnumParam<StepRate>,

    #[id = "heads"]
    pub heads: IntParam,
    #[id = "spray"]
    pub spray: FloatParam,
    #[id = "jitter"]
    pub jitter: FloatParam,
    #[id = "jrate"]
    pub jitter_rate: FloatParam,
    #[id = "sglide"]
    pub scan_glide: FloatParam,
    #[id = "scurve"]
    pub scan_curve: FloatParam,

    #[id = "ring"]
    pub ring: FloatParam,
    #[id = "fb"]
    pub feedback: FloatParam,
    #[id = "width"]
    pub width: FloatParam,

    #[id = "vmode"]
    pub voice_mode: EnumParam<VoiceMode>,
    #[id = "glide"]
    pub glide: FloatParam,

    #[id = "poles"]
    pub poles: EnumParam<Poles>,
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    #[id = "reso"]
    pub resonance: FloatParam,
    #[id = "fenv"]
    pub filter_env: FloatParam,
    #[id = "fkey"]
    pub filter_key: FloatParam,
    #[id = "fvel"]
    pub filter_vel: FloatParam,
    #[id = "fatk"]
    pub f_attack: FloatParam,
    #[id = "fdec"]
    pub f_decay: FloatParam,
    #[id = "fsus"]
    pub f_sustain: FloatParam,
    #[id = "frel"]
    pub f_release: FloatParam,

    #[id = "atk"]
    pub attack: FloatParam,
    #[id = "dec"]
    pub decay: FloatParam,
    #[id = "sus"]
    pub sustain: FloatParam,
    #[id = "rel"]
    pub release: FloatParam,

    // --- Effects ---
    #[id = "drv"]
    pub drive: FloatParam,
    #[id = "drvtone"]
    pub drive_tone: FloatParam,
    #[id = "drvmix"]
    pub drive_mix: FloatParam,
    #[id = "flgrate"]
    pub flg_rate: FloatParam,
    #[id = "flgdepth"]
    pub flg_depth: FloatParam,
    #[id = "flgfb"]
    pub flg_fb: FloatParam,
    #[id = "flgmix"]
    pub flg_mix: FloatParam,
    #[id = "echosync"]
    pub echo_sync: EnumParam<EchoSync>,
    #[id = "echoms"]
    pub echo_ms: FloatParam,
    #[id = "echofb"]
    pub echo_fb: FloatParam,
    #[id = "echodamp"]
    pub echo_damp: FloatParam,
    #[id = "echopp"]
    pub echo_pingpong: BoolParam,
    #[id = "echomix"]
    pub echo_mix: FloatParam,
    #[id = "revsize"]
    pub rev_size: FloatParam,
    #[id = "revdecay"]
    pub rev_decay: FloatParam,
    #[id = "revdamp"]
    pub rev_damp: FloatParam,
    #[id = "revmix"]
    pub rev_mix: FloatParam,

    #[id = "gain"]
    pub gain: FloatParam,
}

fn hz(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
        .with_string_to_value(formatters::s2v_f32_hz_then_khz())
}

pub fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

pub fn time_param(name: &str, min: f32, max: f32, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_value_to_string(Arc::new(|v| {
            if v >= 1000.0 {
                format!("{:.2} s", v / 1000.0)
            } else if v < 10.0 {
                format!("{v:.1} ms")
            } else {
                format!("{v:.0} ms")
            }
        }))
}

impl Default for WdParams {
    fn default() -> Self {
        let params = Self::blank();
        let bank = crate::presets::factory(&params);
        *params.presets.write().unwrap() = bank;
        params
    }
}

impl WdParams {
    fn blank() -> Self {
        Self {
            editor_state: EguiState::from_size(1240, 780),
            sample_path: Arc::new(RwLock::new(String::new())),
            presets: Arc::new(RwLock::new(PresetBank::default())),
            morph_time: time_param("Morph Time", 0.0, 10000.0, 1500.0),

            source: EnumParam::new("Source", Source::Vowels),
            osc_a: OscParams::new("A", 0.0, 600.0, 0.1, 0.55, 0.005, 0.8),
            osc_b: OscParams::new("B", 0.07, 900.0, 0.7, 0.35, -0.005, 0.6),

            scan_mode: EnumParam::new("Scan Mode", ScanMode::Glide),
            points: IntParam::new("Points", 8, IntRange::Linear { min: 2, max: 32 }),
            point: IntParam::new("Point", 1, IntRange::Linear { min: 1, max: 32 }),
            point_glide: time_param("Jump Glide", 0.0, 10000.0, 0.0),
            point_motion: EnumParam::new("Point Motion", PointMotion::Manual),
            point_rate: EnumParam::new("Step Rate", StepRate::Quarter),

            heads: IntParam::new("Read Heads", 3, IntRange::Linear { min: 1, max: 8 }),
            spray: percent("Spray", 0.25),
            jitter: percent("Jitter", 0.25),
            jitter_rate: FloatParam::new(
                "Jitter Speed",
                4.0,
                FloatRange::Skewed { min: 0.1, max: 40.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            scan_glide: time_param("Scan Glide", 0.0, 20000.0, 4000.0),
            scan_curve: FloatParam::new("Scan Curve", 0.5, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_value_to_string(Arc::new(|v| {
                    if v > 0.05 {
                        format!("Ease in {:.0}%", v * 100.0)
                    } else if v < -0.05 {
                        format!("Slam {:.0}%", -v * 100.0)
                    } else {
                        "Linear".into()
                    }
                })),

            ring: percent("Ring Mod", 0.0),
            feedback: percent("Feedback", 0.0),
            width: percent("Stereo Width", 0.5),

            voice_mode: EnumParam::new("Voice Mode", VoiceMode::Poly),
            glide: time_param("Glide", 0.0, 5000.0, 0.0),

            poles: EnumParam::new("Filter Slope", Poles::Four),
            cutoff: FloatParam::new(
                "Cutoff",
                6000.0,
                FloatRange::Skewed { min: 20.0, max: 20000.0, factor: FloatRange::skew_factor(-2.2) },
            )
            .with_value_to_string(formatters::v2s_f32_hz_then_khz(1))
            .with_string_to_value(formatters::s2v_f32_hz_then_khz()),
            resonance: percent("Resonance", 0.15),
            filter_env: FloatParam::new("Filter Env Amount", 0.0, FloatRange::Linear { min: -1.0, max: 1.0 })
                .with_value_to_string(Arc::new(|v| format!("{:+.1} oct", v * 6.0))),
            filter_key: percent("Filter Keytrack", 0.5),
            filter_vel: percent("Velocity → Filter", 0.3),
            f_attack: time_param("Filter Attack", 1.0, 10000.0, 10.0),
            f_decay: time_param("Filter Decay", 1.0, 10000.0, 600.0),
            f_sustain: percent("Filter Sustain", 0.3),
            f_release: time_param("Filter Release", 1.0, 10000.0, 800.0),

            attack: time_param("Attack", 1.0, 10000.0, 300.0),
            decay: time_param("Decay", 1.0, 10000.0, 800.0),
            sustain: percent("Sustain", 0.8),
            release: time_param("Release", 1.0, 15000.0, 2000.0),

            drive: percent("Drive", 0.3),
            drive_tone: hz("Drive Tone", 6000.0, 800.0, 16000.0),
            drive_mix: percent("Drive Mix", 0.0),
            flg_rate: FloatParam::new(
                "Flanger Rate",
                0.15,
                FloatRange::Skewed { min: 0.01, max: 10.0, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            flg_depth: percent("Flanger Depth", 0.5),
            flg_fb: FloatParam::new("Flanger Feedback", 0.4, FloatRange::Linear { min: -0.9, max: 0.9 })
                .with_value_to_string(Arc::new(|v| format!("{:+.0}%", v * 100.0))),
            flg_mix: percent("Flanger Mix", 0.0),
            echo_sync: EnumParam::new("Delay Time", EchoSync::QuarterDotted),
            echo_ms: time_param("Delay Free Time", 10.0, 4000.0, 450.0),
            echo_fb: FloatParam::new("Delay Feedback", 0.45, FloatRange::Linear { min: 0.0, max: 0.95 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
            echo_damp: hz("Delay Darkening", 3500.0, 300.0, 18000.0),
            echo_pingpong: BoolParam::new("Delay Ping-Pong", true),
            echo_mix: percent("Delay Mix", 0.2),
            rev_size: percent("Reverb Size", 0.7),
            rev_decay: FloatParam::new(
                "Reverb Decay",
                4.0,
                FloatRange::Skewed { min: 0.3, max: 30.0, factor: FloatRange::skew_factor(-1.5) },
            )
            .with_unit(" s")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            rev_damp: hz("Reverb Darkening", 6000.0, 500.0, 18000.0),
            rev_mix: percent("Reverb Mix", 0.3),

            gain: FloatParam::new(
                "Output",
                util::db_to_gain(-6.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-36.0),
                    max: util::db_to_gain(12.0),
                    factor: FloatRange::gain_skew_factor(-36.0, 12.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
        }
    }
}
