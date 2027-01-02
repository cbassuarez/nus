//! Resonance plays only explicitly attributed agent work and deliberate previews.
//! All NUS windows share one small rate limit and one lazy native output stream.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Signal {
    Command,
    Edit,
    NeedsInput,
    ControlGranted,
    TurnEnded,
    JobFailed,
}

/// Stable preference key, visible label and description, in Signal order.
pub const EVENTS: &[(&str, &str, &str)] = &[
    (
        "command",
        "Command ran",
        "The first command an agent runs in a turn.",
    ),
    (
        "edit",
        "File changed",
        "The first file edit an agent reports in a turn.",
    ),
    (
        "needs_input",
        "Needs you",
        "An agent needs input, a review or permission.",
    ),
    (
        "control_granted",
        "Control granted",
        "An agent gets control of a window or page.",
    ),
    (
        "turn_ended",
        "Turn ended",
        "An agent finishes a turn, regardless of outcome.",
    ),
    (
        "job_failed",
        "Job failed",
        "A background job reports a nonzero exit code.",
    ),
];

const COUNT: usize = EVENTS.len();
const CLIPS: [&[u8]; COUNT] = [
    include_bytes!("../assets/resonance/command.wav"),
    include_bytes!("../assets/resonance/edit.wav"),
    include_bytes!("../assets/resonance/needs-input.wav"),
    include_bytes!("../assets/resonance/control-granted.wav"),
    include_bytes!("../assets/resonance/turn-ended.wav"),
    include_bytes!("../assets/resonance/job-failed.wav"),
];

/// Only the bundled, format-checked WAV files above are decoded here.
fn samples(index: usize) -> impl Iterator<Item = f32> {
    CLIPS[index][44..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
}

pub fn waveform(index: usize) -> &'static [f32] {
    const WIDTH: usize = 56;
    static PEAKS: OnceLock<[[f32; WIDTH]; COUNT]> = OnceLock::new();
    &PEAKS.get_or_init(|| {
        std::array::from_fn(|i| {
            let mut bars = [0.0_f32; WIDTH];
            let frames = (CLIPS[i].len() - 44) / 2;
            for (n, x) in samples(i).enumerate() {
                let bar = &mut bars[n * WIDTH / frames];
                *bar = bar.max(x.abs());
            }
            let peak = bars.iter().copied().fold(0.0001_f32, f32::max);
            bars.map(|x| (x / peak).powf(0.71))
        })
    })[index]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundPrefs {
    // Old profiles wrote enabled=true even if the user never visited Sound.
    #[serde(rename = "resonance_enabled")]
    pub enabled: bool,
    pub volume: f32,
    muted: BTreeSet<String>,
    // Round-trip the old choices for earlier versions of NUS.
    #[serde(rename = "enabled")]
    legacy_enabled: bool,
    map: BTreeMap<String, String>,
}

impl Default for SoundPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: 0.8,
            muted: BTreeSet::new(),
            legacy_enabled: false,
            map: BTreeMap::new(),
        }
    }
}

impl SoundPrefs {
    pub fn listens(&self, index: usize) -> bool {
        EVENTS.get(index).is_some_and(|e| !self.muted.contains(e.0))
    }
}

#[derive(Default)]
struct Gate {
    // Each turn gets at most one command and one edit. A bounded history
    // also covers a pane disappearing without a final hook.
    turns: VecDeque<(u64, Signal)>,
    routine: VecDeque<Instant>,
    last: [Option<Instant>; COUNT],
}

impl Gate {
    fn admit(&mut self, scope: u64, signal: Signal, now: Instant) -> bool {
        use Signal::*;
        if signal == TurnEnded {
            self.turns.retain(|(id, _)| *id != scope);
        }
        if matches!(signal, Command | Edit) {
            let pair = (scope, signal);
            if self.turns.contains(&pair)
                || self
                    .last
                    .iter()
                    .flatten()
                    .any(|t| now.saturating_duration_since(*t) < Duration::from_millis(520))
            {
                return false;
            }
            self.routine
                .retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(5));
            if self.routine.len() >= 2 {
                return false;
            }
            if self.turns.len() >= 256 {
                self.turns.pop_front();
            }
            self.turns.push_back(pair);
            self.routine.push_back(now);
        } else if self.last[signal as usize]
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(1500))
        {
            // A repeated ping can't drown out a different, urgent signal.
            return false;
        }
        self.last[signal as usize] = Some(now);
        true
    }
}

struct Mixer {
    audio: [Vec<f32>; COUNT],
    positions: [Option<usize>; COUNT],
    volume: f32,
}

impl Mixer {
    fn new(rate: u32) -> Self {
        // Interpolate once, outside the output callback. Input is already
        // band limited, tapered mono at 24 kHz.
        let audio = std::array::from_fn(|i| {
            let src: Vec<_> = samples(i).collect();
            let frames = (src.len() as u64 * rate as u64).div_ceil(24000) as usize;
            (0..frames)
                .map(|n| {
                    let pos = n as f64 * 24000.0 / rate as f64;
                    let a = pos as usize;
                    let b = src.get(a + 1).copied().unwrap_or_default();
                    src[a] + (b - src[a]) * pos.fract() as f32
                })
                .collect()
        });
        Self {
            audio,
            positions: [None; COUNT],
            volume: 0.0,
        }
    }

    fn render<T: cpal::SizedSample + cpal::FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
    ) {
        if self.positions.iter().all(Option::is_none) {
            out.fill(T::EQUILIBRIUM);
            return;
        }
        for frame in out.chunks_exact_mut(channels) {
            let mut sum = 0.0;
            for (audio, pos) in self.audio.iter().zip(&mut self.positions) {
                if let Some(n) = *pos {
                    sum += audio[n];
                    *pos = (n + 1 < audio.len()).then_some(n + 1);
                }
            }
            frame.fill(T::from_sample((sum * self.volume).clamp(-1.0, 1.0)));
        }
    }
}

struct Player {
    _stream: cpal::Stream,
    mixer: Arc<Mutex<Mixer>>,
    failed: Arc<AtomicBool>,
    used: Instant,
}

impl Player {
    fn open(now: Instant) -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?;
        let mixer = Arc::new(Mutex::new(Mixer::new(config.sample_rate().0)));
        let failed = Arc::new(AtomicBool::new(false));
        use cpal::SampleFormat::*;
        let stream = match config.sample_format() {
            F32 => Self::stream::<f32>,
            F64 => Self::stream::<f64>,
            I16 => Self::stream::<i16>,
            U16 => Self::stream::<u16>,
            I32 => Self::stream::<i32>,
            _ => return None,
        }(&device, &config.config(), mixer.clone(), failed.clone())
        .ok()?;
        stream.play().ok()?;
        Some(Self {
            _stream: stream,
            mixer,
            failed,
            used: now,
        })
    }

    fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        mixer: Arc<Mutex<Mixer>>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream, cpal::BuildStreamError> {
        let channels = config.channels as usize;
        device.build_output_stream(
            config,
            move |out: &mut [T], _| {
                if let Ok(mut m) = mixer.try_lock() {
                    m.render(out, channels);
                } else {
                    out.fill(T::EQUILIBRIUM);
                }
            },
            move |_| failed.store(true, Ordering::Relaxed),
            None,
        )
    }
}

#[derive(Default)]
struct Engine {
    player: Option<Player>,
    gate: Gate,
    unavailable: bool,
}

// Windows run on one event loop. Keep the CPAL stream on its owning thread.
thread_local! { static ENGINE: RefCell<Engine> = RefCell::default(); }

impl Engine {
    fn play(&mut self, i: usize, volume: f32, preview: bool, now: Instant) {
        if volume <= 0.0 {
            return;
        }
        if std::env::var_os("NUS_SOUND_TRACE").is_some() {
            let key = EVENTS[i].0;
            if preview {
                eprintln!("SOUND_PREVIEW {key} resonance");
            } else {
                eprintln!("SOUND_EVENT agent.{key} resonance");
            }
        }
        if crate::background_check::enabled() || std::env::var_os("NUS_SOUND_DRY_RUN").is_some() {
            return;
        }
        if self
            .player
            .as_ref()
            .is_none_or(|p| p.failed.load(Ordering::Relaxed))
        {
            self.player = Player::open(now);
            self.unavailable = self.player.is_none();
        }
        if let Some(p) = &mut self.player {
            p.used = now;
            if let Ok(mut mixer) = p.mixer.lock() {
                if preview {
                    mixer.positions.fill(None);
                }
                mixer.volume = volume;
                mixer.positions[i] = Some(0);
            }
        }
    }
}

pub struct Sound {
    pub prefs: SoundPrefs,
}

impl Sound {
    pub fn new(prefs: SoundPrefs) -> Self {
        Self { prefs }
    }

    pub fn apply_prefs(&mut self, mut prefs: SoundPrefs) {
        prefs.volume = prefs.volume.clamp(0.0, 1.0);
        let changed = self.prefs.enabled != prefs.enabled
            || self.prefs.muted != prefs.muted
            || self.prefs.volume != prefs.volume;
        self.prefs = prefs;
        if changed {
            self.update_output();
        }
    }

    fn update_output(&self) {
        ENGINE.with_borrow_mut(|engine| {
            if !self.prefs.enabled || self.prefs.volume == 0.0 {
                engine.player = None;
                engine.gate = Gate::default();
            } else if let Some(p) = &engine.player {
                if let Ok(mut mixer) = p.mixer.lock() {
                    mixer.volume = self.prefs.volume;
                    for (i, voice) in mixer.positions.iter_mut().enumerate() {
                        if !self.prefs.listens(i) {
                            *voice = None;
                        }
                    }
                }
            }
        });
    }

    pub fn set_enabled(&mut self, value: bool) {
        self.prefs.enabled = value;
        self.update_output();
    }

    pub fn set_volume(&mut self, value: f32) {
        self.prefs.volume = value.clamp(0.0, 1.0);
        self.update_output();
    }

    pub fn set_listens(&mut self, i: usize, enabled: bool) {
        let Some(&(key, _, _)) = EVENTS.get(i) else {
            return;
        };
        if enabled {
            self.prefs.muted.remove(key);
        } else {
            self.prefs.muted.insert(key.to_owned());
        }
        self.update_output();
    }

    pub fn unavailable(&self) -> bool {
        ENGINE.with_borrow(|e| {
            e.unavailable
                || e.player
                    .as_ref()
                    .is_some_and(|p| p.failed.load(Ordering::Relaxed))
        })
    }

    pub fn preview(&mut self, i: usize) {
        if i < COUNT {
            ENGINE.with_borrow_mut(|e| e.play(i, self.prefs.volume, true, crate::clock::now()));
        }
    }

    pub fn agent_event(&mut self, scope: u64, signal: Signal) {
        let i = signal as usize;
        if !self.prefs.enabled || self.prefs.volume <= 0.0 || !self.prefs.listens(i) {
            return;
        }
        let now = crate::clock::now();
        ENGINE.with_borrow_mut(|e| {
            if e.gate.admit(scope, signal, now) {
                e.play(i, self.prefs.volume, false, now);
            }
        });
    }

    /// Release output between runs, including after an opt-in preview while off.
    pub fn tick(&self) {
        ENGINE.with_borrow_mut(|engine| {
            if engine
                .player
                .as_ref()
                .is_some_and(|p| crate::clock::since(p.used) >= Duration::from_secs(2))
            {
                engine.player = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use Signal::*;

    #[test]
    fn opt_in_is_separate_from_legacy_sounds_and_unmuting_round_trips() {
        assert!(!SoundPrefs::default().enabled);
        for old in [true, false] {
            let prefs: SoundPrefs = serde_json::from_value(json!({
                "enabled":old, "map":{"bell":"tick"}, "volume":0.45
            }))
            .unwrap();
            let mut sound = Sound::new(prefs);
            assert!(!sound.prefs.enabled);
            assert_eq!(sound.prefs.volume, 0.45);
            sound.set_enabled(true);
            sound.set_listens(Edit as usize, false);
            let saved = serde_json::to_value(&sound.prefs).unwrap();
            assert_eq!(saved["enabled"], old);
            assert_eq!(saved["map"]["bell"], "tick");
            assert_eq!(saved["resonance_enabled"], true);
            sound.apply_prefs(serde_json::from_value(saved).unwrap());
            assert!(sound.prefs.enabled && !sound.prefs.listens(Edit as usize));
            sound.set_listens(Edit as usize, true);
            let saved = serde_json::to_value(&sound.prefs).unwrap();
            assert_eq!(saved["muted"], json!([]));
            sound.set_enabled(false);
        }
    }

    #[test]
    fn disabled_and_muted_signals_do_not_open_a_stream_or_consume_the_budget() {
        let mut sound = Sound::new(SoundPrefs::default());
        sound.agent_event(1, Command);
        sound.set_listens(Edit as usize, false);
        sound.set_enabled(true);
        sound.agent_event(1, Edit);
        sound.set_volume(0.);
        sound.agent_event(1, NeedsInput);
        sound.preview(0);
        ENGINE.with_borrow(|e| {
            assert!(e.player.is_none());
            assert!(e.gate.last.iter().all(Option::is_none));
        });
    }

    #[test]
    fn matches_the_selected_work_session_and_resets_the_next_turn() {
        let mut gate = Gate::default();
        let now = Instant::now();
        let events = [
            (350, Command),
            (1200, Edit),
            (1770, Edit),
            (2210, Command),
            (3010, Edit),
            (3990, NeedsInput),
            (5740, Edit),
            (6350, Edit),
            (7050, Command),
            (7650, Command),
            (8950, TurnEnded),
        ];
        let heard = events
            .into_iter()
            .filter(|(ms, s)| gate.admit(1, *s, now + Duration::from_millis(*ms)))
            .collect::<Vec<_>>();
        assert_eq!(
            heard,
            vec![
                (350, Command),
                (1200, Edit),
                (3990, NeedsInput),
                (8950, TurnEnded)
            ]
        );
        assert!(gate.admit(1, Command, now + Duration::from_secs(10)));
    }

    #[test]
    fn thirty_actions_across_windows_leave_room_for_urgent_transitions() {
        let mut gate = Gate::default();
        let now = Instant::now();
        let mut hits = 0;
        for i in 0..30 {
            let t = now + Duration::from_millis(i * 145);
            if gate.admit(i, if i % 3 == 0 { Command } else { Edit }, t) {
                hits += 1;
            }
            if i == 20 {
                assert!(gate.admit(8, NeedsInput, t));
                assert!(!gate.admit(8, NeedsInput, t));
                assert!(gate.admit(8, ControlGranted, t));
                assert!(gate.admit(8, JobFailed, t));
            }
        }
        assert_eq!(hits, 2);
        assert!(!gate.admit(100, Edit, now + Duration::from_millis(4999)));
        assert!(gate.admit(100, Edit, now + Duration::from_millis(5000)));
    }

    #[test]
    fn clips_are_the_audition_format_and_waveform_peaks_are_normalized() {
        for (i, ms) in [143, 212, 452, 348, 342, 234].into_iter().enumerate() {
            let bytes = CLIPS[i];
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..16], b"WAVEfmt ");
            assert_eq!(&bytes[20..24], &[1, 0, 1, 0]);
            assert_eq!(&bytes[24..28], &24000u32.to_le_bytes());
            assert_eq!(&bytes[34..40], b"\x10\x00data");
            assert_eq!(bytes.len(), 44 + ms * 48);
            let peak = samples(i).map(f32::abs).fold(0., f32::max);
            assert!((0.04..0.18).contains(&peak));
            assert!(waveform(i).contains(&1.0));
            assert!(waveform(i).iter().all(|x| (0.0..=1.0).contains(x)));
        }
    }

    #[test]
    fn native_mixer_drains_all_six_clips_at_device_rates_and_duplicates_mono() {
        for rate in [24_000, 44_100, 48_000, 96_000] {
            let mut m = Mixer::new(rate);
            m.volume = 0.8;
            for i in 0..COUNT {
                m.positions[i] = Some(0);
                let mut stereo = vec![1.0f32; rate as usize];
                for buffer in stereo.chunks_mut(256) {
                    m.render(buffer, 2);
                }
                assert!(m.positions.iter().all(Option::is_none));
                assert!(stereo
                    .chunks_exact(2)
                    .all(|f| f[0] == f[1] && f[0].abs() < 0.2));
                assert!(stereo.iter().any(|x| x.abs() > 0.025));
                assert_eq!(stereo.last(), Some(&0.));
                if rate == 24_000 {
                    assert!(samples(i)
                        .zip(stereo.iter().step_by(2))
                        .all(|(original, y)| original * 0.8 == *y));
                }
            }
            m.positions.fill(Some(0));
            let mut mono = vec![0i16; rate as usize / 2];
            m.render(&mut mono, 1);
            assert!(mono.iter().any(|x| *x != 0));
            assert!(!mono.iter().any(|x| *x == i16::MAX || *x == i16::MIN));
        }
    }
}
