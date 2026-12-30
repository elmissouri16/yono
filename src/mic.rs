//! One recording: opened off the UI thread, 16 kHz mono, passed on as it is heard and never written to disk.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rune::{AudioInputConfig, AudioInputError, AudioInputState, AudioInputStream, MicPermission, Recorder};

use crate::engine::{Audio, SAMPLE_RATE};

/// Recording goes on this long after the key is let go: the last word is often still in flight.
const TAIL: Duration = Duration::from_millis(120);

/// How loud the microphone is right now, 0 to 1. Cheap to read every frame.
#[derive(Clone, Debug, Default)]
pub struct Loudness(Arc<AtomicU32>);

impl Loudness {
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn hear(&self, samples: &[f32]) {
        let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
        // Speech sits between about -50 dB (a quiet room) and -14 dB (close and loud).
        let db = 10.0 * power.max(1e-9).log10();
        self.0.store(((db + 50.0) / 36.0).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

pub struct Take {
    ear: Sender<Audio>,
    stream: Arc<Mutex<Option<AudioInputStream>>>,
    over: Arc<AtomicBool>,
    pub loudness: Loudness,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Take {
    /// Opens the microphone (`device`, or the system's default), sends what it hears to `ear`, and
    /// calls `opened` once it is listening or has failed with a message for the user.
    pub fn start(device: Option<String>, ear: Sender<Audio>, opened: impl FnOnce(Result<(), String>) + Send + 'static) -> Self {
        let take = Self { ear: ear.clone(), stream: Arc::default(), over: Arc::default(), loudness: Loudness::default() };
        let (slot, over, loudness) = (take.stream.clone(), take.over.clone(), take.loudness.clone());
        std::thread::spawn(move || {
            let result = open(device, move |heard| {
                loudness.hear(heard);
                ear.send(Audio::Heard(heard.to_vec())).ok();
            });
            let result = result.map(|stream| {
                let mut slot = lock(&slot);
                // Let go or cancelled while the device was still opening.
                if !over.load(Ordering::Acquire) {
                    *slot = Some(stream);
                }
            });
            opened(result);
        });
        take
    }

    /// Whether the microphone went away.
    pub fn is_lost(&self) -> bool {
        lock(&self.stream).as_ref().is_some_and(|s| matches!(s.state(), AudioInputState::DeviceLost(_)))
    }

    /// Stops after a short tail. Dropping a take instead cancels it.
    pub fn finish(self) {
        std::thread::spawn(move || {
            std::thread::sleep(TAIL);
            self.close();
            self.ear.send(Audio::Over).ok();
        });
    }

    fn close(&self) {
        self.over.store(true, Ordering::Release);
        if let Some(stream) = lock(&self.stream).take() {
            stream.stop();
        }
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        self.close();
    }
}

fn open(device: Option<String>, hear: impl Fn(&[f32]) + Send + Sync + 'static) -> Result<AudioInputStream, String> {
    let config = AudioInputConfig::new(SAMPLE_RATE, 1).on_samples(hear);
    if rune::is_headless() {
        return open_fixture(config);
    }
    if !allowed()? {
        return Err("Yono can use the microphone now. Dictate again.".into());
    }
    let chosen = match device {
        Some(id) => AudioInputStream::open(config.clone().device_id(id)),
        None => AudioInputStream::open(config.clone()),
    };
    // A chosen microphone that was unplugged falls back to the default one.
    chosen.or_else(|_| AudioInputStream::open(config)).map_err(|e: AudioInputError| format!("The microphone didn't open: {e}"))
}

/// Whether to record now. Asks first when macOS hasn't yet: opening the microphone would show the
/// same prompt, but record silence behind it and leave the known permission out of date. False
/// when the user has just answered yes, as whatever they said is gone.
fn allowed() -> Result<bool, String> {
    let (mut permission, asked) = (Recorder::permission(), Instant::now());
    if permission == MicPermission::Undetermined {
        let (answer, answered) = std::sync::mpsc::channel();
        Recorder::request_permission(move |p| {
            answer.send(p).ok();
        });
        permission = answered.recv().unwrap_or(MicPermission::Denied);
    }
    match permission {
        // No person answers this fast: access was there already.
        MicPermission::Granted => Ok(asked.elapsed() < Duration::from_millis(300)),
        _ => Err("Yono can't use the microphone. Allow it in System Settings.".into()),
    }
}

/// Headless runs hear the WAV file in `YONO_FAKE_MIC`, or silence.
fn open_fixture(config: AudioInputConfig) -> Result<AudioInputStream, String> {
    let (stream, feeder) = AudioInputStream::open_synthetic(config).map_err(|e| e.to_string())?;
    if let Some(path) = std::env::var_os("YONO_FAKE_MIC") {
        for block in read_wav(path)?.chunks(1600) {
            feeder.push_samples(block);
        }
    }
    Ok(stream)
}

/// Any audio file Rune can decode, as 16 kHz mono.
pub fn read_wav(path: impl AsRef<std::path::Path>) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.as_ref().display()))?;
    let audio = rune_audio::decode(&bytes).map_err(|e| format!("{}: {e}", path.as_ref().display()))?;
    let channels = usize::from(audio.channels()).max(1);
    let mono: Vec<f32> = audio.samples().chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
    Ok(resample(&mono, audio.sample_rate()))
}

fn resample(samples: &[f32], rate: u32) -> Vec<f32> {
    if rate == SAMPLE_RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let step = f64::from(rate) / f64::from(SAMPLE_RATE);
    let count = (samples.len() as f64 / step) as usize;
    // Averaging over each output sample's span keeps high tones from folding back when rate drops.
    (0..count)
        .map(|i| {
            let from = (i as f64 * step) as usize;
            let to = (((i + 1) as f64 * step) as usize).clamp(from + 1, samples.len().max(from + 1)).min(samples.len());
            samples[from..to].iter().sum::<f32>() / (to - from).max(1) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_spans_a_quiet_room_to_close_speech() {
        let l = Loudness::default();
        l.hear(&[0.0; 160]);
        assert_eq!(l.get(), 0.0);
        l.hear(&[0.05; 160]);
        assert!((0.4..0.8).contains(&l.get()), "{}", l.get());
        l.hear(&[0.9; 160]);
        assert_eq!(l.get(), 1.0);
    }

    #[test]
    fn resampling_keeps_the_duration() {
        assert_eq!(resample(&vec![0.5; 48_000], 48_000).len(), 16_000);
        assert_eq!(resample(&vec![0.5; 8_000], 8_000).len(), 16_000);
        assert!(resample(&vec![0.5; 44_100], 44_100).iter().all(|s| (s - 0.5).abs() < 1e-4));
    }
}
