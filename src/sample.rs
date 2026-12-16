//! Source audio: loading WAV files, and the hand-off to the audio thread.

use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;

pub const MAX_LEVELS: usize = 8;

/// A mono sound the oscillators scan. Besides the original, it keeps
/// progressively smoother half-resolution copies ("levels"). When an
/// oscillator races through the sound, it reads a smoother copy, which keeps
/// the high end from turning into harsh digital noise.
pub struct Sample {
    pub levels: Vec<Vec<f32>>,
    pub sample_rate: f32,
    pub name: String,
    /// Empty for built-in sounds.
    pub path: String,
}

impl Sample {
    pub fn empty() -> Self {
        Self { levels: vec![vec![0.0; 2]], sample_rate: 44100.0, name: String::new(), path: String::new() }
    }

    pub fn from_mono(data: Vec<f32>, sample_rate: f32, name: String, path: String) -> Self {
        let mut levels = vec![data];
        while levels.len() < MAX_LEVELS {
            let prev = levels.last().unwrap();
            if prev.len() < 128 {
                break;
            }
            let n = prev.len();
            let next: Vec<f32> = (0..n / 2)
                .map(|i| {
                    let c = 2 * i;
                    let l = prev[(c + n - 1) % n];
                    let r = prev[(c + 1) % n];
                    0.25 * l + 0.5 * prev[c] + 0.25 * r
                })
                .collect();
            levels.push(next);
        }
        Self { levels, sample_rate, name, path }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.levels[0].len()
    }

    /// Reads at `pos` (in original-resolution samples, wrapping around),
    /// from the given smoothness level.
    #[inline]
    pub fn read(&self, pos: f64, level: usize) -> f32 {
        let level = level.min(self.levels.len() - 1);
        let lv = &self.levels[level];
        let n = lv.len();
        let p = (pos / (1u32 << level) as f64).rem_euclid(n as f64);
        let i = p as usize;
        let frac = (p - i as f64) as f32;
        let a = lv[i % n];
        let b = lv[(i + 1) % n];
        a + (b - a) * frac
    }

    /// Load a WAV file and mix it down to mono.
    pub fn load(path: &Path) -> Result<Self, String> {
        let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
        let spec = reader.spec();
        let channels = spec.channels.max(1) as usize;
        let max_frames = spec.sample_rate as usize * 600;

        let interleaved: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => reader
                .samples::<f32>()
                .take(max_frames * channels)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?,
            hound::SampleFormat::Int => {
                let scale = 1.0 / (1u64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
                reader
                    .samples::<i32>()
                    .take(max_frames * channels)
                    .map(|s| s.map(|v| v as f32 * scale))
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())?
            }
        };

        let data: Vec<f32> =
            interleaved.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
        if data.len() < 256 {
            return Err("file is too short".into());
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Self::from_mono(data, spec.sample_rate as f32, name, path.to_string_lossy().into_owned()))
    }
}

/// Hands a newly loaded sample from a background thread to the audio thread
/// without the audio thread ever waiting or freeing memory.
#[derive(Default)]
pub struct SampleSlot {
    inner: Mutex<SlotInner>,
}

#[derive(Default)]
struct SlotInner {
    sample: Option<Arc<Sample>>,
    fresh: bool,
}

impl SampleSlot {
    pub fn publish(&self, sample: Sample) {
        let mut inner = self.inner.lock();
        inner.sample = Some(Arc::new(sample));
        inner.fresh = true;
    }

    /// Audio thread: swap in a fresh sample if there is one. The old one is
    /// parked in the slot and freed later by `publish`, off the audio thread.
    pub fn take_into(&self, current: &mut Arc<Sample>) {
        if let Some(mut inner) = self.inner.try_lock() {
            if inner.fresh {
                if let Some(new) = inner.sample.as_mut() {
                    std::mem::swap(new, current);
                }
                inner.fresh = false;
            }
        }
    }
}
