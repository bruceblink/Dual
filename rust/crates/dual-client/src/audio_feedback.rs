use dual_sim::{SimEvent, TacticalEventKind};
use rodio::{OutputStreamBuilder, Sink, buffer::SamplesBuffer};
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
};
use std::time::{Duration, Instant};

const SAMPLE_RATE: u32 = 44_100;
const MAX_CUE_AGE: Duration = Duration::from_millis(150);
const CONTROL_POLL: Duration = Duration::from_millis(10);
const MAX_PENDING_SOURCES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cue {
    Cover,
    Shortbow,
    Longbow,
    Pressure,
    Ready,
    Intercept,
    Disrupt,
    Lethal,
}

impl Cue {
    /// Deterministic priority limits a busy simulation frame to one audible cue.
    fn from_events(events: &[SimEvent]) -> Option<Self> {
        events
            .iter()
            .filter_map(|event| match event {
                SimEvent::CoverImpact { .. } => Some(Self::Cover),
                SimEvent::ShortbowFired { .. } => Some(Self::Shortbow),
                SimEvent::LongbowFired { .. } => Some(Self::Longbow),
                SimEvent::ShortbowHit { .. } => Some(Self::Pressure),
                SimEvent::LongbowChargeReady { .. } => Some(Self::Ready),
                SimEvent::ArrowIntercepted { .. } => Some(Self::Intercept),
                SimEvent::Tactical(event) if event.kind == TacticalEventKind::Disrupt => {
                    Some(Self::Disrupt)
                }
                SimEvent::LongbowHit { .. } => Some(Self::Lethal),
                SimEvent::Tactical(_) => None,
            })
            .max()
    }

    fn tone(self) -> (u32, f32, f32, f32) {
        // (duration ms, start Hz, end Hz, amplitude); all original synthesized cues.
        match self {
            Self::Cover => (45, 220.0, 130.0, 0.20),
            Self::Shortbow => (45, 530.0, 350.0, 0.25),
            Self::Longbow => (85, 390.0, 160.0, 0.43),
            Self::Pressure => (65, 250.0, 180.0, 0.34),
            Self::Ready => (80, 880.0, 880.0, 90.0 / 128.0),
            Self::Intercept => (90, 1_080.0, 620.0, 0.45),
            Self::Disrupt => (95, 620.0, 240.0, 0.48),
            Self::Lethal => (140, 290.0, 95.0, 0.55),
        }
    }

    fn samples(self) -> Vec<f32> {
        let (duration, start, end, amplitude) = self.tone();
        let count = SAMPLE_RATE * duration / 1_000;
        let mut phase: f32 = 0.0;
        (0..count)
            .map(|index| {
                let t = index as f32 / (count - 1) as f32;
                let envelope = if self == Self::Ready {
                    // Preserve the existing Java-derived 880 Hz cue.
                    1.0
                } else {
                    (t * 24.0).min(1.0) * (1.0 - t).powi(2)
                };
                let value = phase.sin() * amplitude * envelope;
                phase += std::f32::consts::TAU * (start + (end - start) * t) / SAMPLE_RATE as f32;
                value
            })
            .collect()
    }
}

struct AudioControl {
    volume_bits: AtomicU32,
    epoch: AtomicU64,
}

impl Default for AudioControl {
    fn default() -> Self {
        Self {
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            epoch: AtomicU64::new(0),
        }
    }
}

impl AudioControl {
    fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::SeqCst))
    }

    fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let previous = self.volume_bits.swap(volume.to_bits(), Ordering::SeqCst);
        if volume == 0.0 && f32::from_bits(previous) > 0.0 {
            self.invalidate();
        }
    }

    fn invalidate(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }
}

struct AudioCommand {
    cue: Cue,
    epoch: u64,
    issued: Instant,
}

impl AudioCommand {
    fn is_current(&self, control: &AudioControl, now: Instant) -> bool {
        self.epoch == control.epoch()
            && control.volume() > 0.0
            && now.saturating_duration_since(self.issued) <= MAX_CUE_AGE
    }
}

/// Owns a bounded nonblocking command queue; only the worker touches the audio device.
pub(super) struct AudioFeedback {
    commands: SyncSender<AudioCommand>,
    control: Arc<AudioControl>,
}

impl AudioFeedback {
    pub(super) fn start() -> Option<Self> {
        let (commands, receiver) = mpsc::sync_channel::<AudioCommand>(4);
        let control = Arc::new(AudioControl::default());
        let worker_control = Arc::clone(&control);
        let worker = std::thread::Builder::new()
            .name("dual-audio-feedback".to_owned())
            .spawn(move || {
                let mut stream = match OutputStreamBuilder::open_default_stream() {
                    Ok(stream) => stream,
                    Err(error) => {
                        eprintln!("Audio feedback is unavailable: {error}");
                        return;
                    }
                };
                stream.log_on_drop(false);
                let mut sink = Sink::connect_new(stream.mixer());
                let mut epoch = worker_control.epoch();
                loop {
                    let pending = match receiver.recv_timeout(CONTROL_POLL) {
                        Ok(command) => Some(command),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let current_epoch = worker_control.epoch();
                    if epoch != current_epoch {
                        // Stop without waiting for a possibly disconnected device to drain.
                        sink.stop();
                        sink = Sink::connect_new(stream.mixer());
                        epoch = current_epoch;
                    }
                    sink.set_volume(worker_control.volume());
                    if let Some(command) = pending
                        && command.is_current(&worker_control, Instant::now())
                        && sink.len() < MAX_PENDING_SOURCES
                    {
                        sink.append(SamplesBuffer::new(1, SAMPLE_RATE, command.cue.samples()));
                    }
                }
                sink.stop();
            });
        match worker {
            Ok(_) => Some(Self { commands, control }),
            Err(error) => {
                eprintln!("Audio feedback could not start: {error}");
                None
            }
        }
    }

    pub(super) fn set_volume(&self, volume: f32) {
        self.control.set_volume(volume);
    }

    /// Invalidate all queued and playing sounds on round or overlay boundaries.
    pub(super) fn clear(&self) {
        self.control.invalidate();
    }

    pub(super) fn play_events(&self, events: &[SimEvent]) {
        if self.control.volume() > 0.0
            && let Some(cue) = Cue::from_events(events)
        {
            let _ = self.commands.try_send(AudioCommand {
                cue,
                epoch: self.control.epoch(),
                issued: Instant::now(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dual_sim::{Side, TacticalEvent, Vec2};

    #[test]
    fn generated_charge_ready_tone_matches_the_java_duration_and_frequency() {
        let samples = Cue::Ready.samples();
        assert_eq!(samples.len(), (SAMPLE_RATE * 80 / 1_000) as usize);
        assert_eq!(samples[0], 0.0);
        assert!(
            (samples[1]
                - (std::f32::consts::TAU * 880.0 / SAMPLE_RATE as f32).sin() * (90.0 / 128.0))
                .abs()
                < f32::EPSILON
        );
    }

    #[test]
    fn all_cues_are_bounded_finite_short_and_distinguishable() {
        let cues = [
            Cue::Cover,
            Cue::Shortbow,
            Cue::Longbow,
            Cue::Pressure,
            Cue::Ready,
            Cue::Intercept,
            Cue::Disrupt,
            Cue::Lethal,
        ];
        let samples = cues.map(Cue::samples);
        for (i, wave) in samples.iter().enumerate() {
            assert!(wave.len() <= (SAMPLE_RATE as usize * 140 / 1_000));
            assert!(wave.iter().all(|sample| (-1.0..=1.0).contains(sample)));
            assert!(wave.iter().any(|sample| sample.abs() > 0.1));
            assert!(samples[..i].iter().all(|other| other != wave));
        }
    }

    #[test]
    fn same_frame_prefers_lethal_disrupt_and_interception_over_routine_cues() {
        let shot = SimEvent::ShortbowFired {
            attacker: Side::One,
        };
        let hit = SimEvent::LongbowHit {
            attacker: Side::Two,
            target: Side::One,
        };
        let disrupt = SimEvent::Tactical(TacticalEvent::for_side(
            Side::One,
            TacticalEventKind::Disrupt,
            1,
        ));
        let intercept = SimEvent::ArrowIntercepted {
            position: Vec2::default(),
        };
        assert_eq!(Cue::from_events(&[]), None);
        assert_eq!(Cue::from_events(&[shot, intercept]), Some(Cue::Intercept));
        assert_eq!(
            Cue::from_events(&[intercept, disrupt, shot]),
            Some(Cue::Disrupt)
        );
        assert_eq!(Cue::from_events(&[disrupt, hit]), Some(Cue::Lethal));
    }

    #[test]
    fn mute_reset_and_expiration_reject_old_audio_commands() {
        let control = AudioControl::default();
        let now = Instant::now();
        let command = AudioCommand {
            cue: Cue::Ready,
            epoch: control.epoch(),
            issued: now,
        };
        assert!(command.is_current(&control, now));
        assert!(!command.is_current(&control, now + MAX_CUE_AGE + Duration::from_millis(1)));
        control.set_volume(0.5);
        assert!(command.is_current(&control, now));
        control.set_volume(0.0);
        assert!(!command.is_current(&control, now));
        control.set_volume(1.0);
        assert!(!command.is_current(&control, now));
        let command = AudioCommand {
            epoch: control.epoch(),
            ..command
        };
        control.invalidate();
        assert!(!command.is_current(&control, now));
    }
}
