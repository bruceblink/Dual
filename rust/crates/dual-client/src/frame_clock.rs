//! Local wall-clock scheduling and presentation clocks; rules always advance in fixed ticks.
use crate::match_flow::GameMode;
use dual_sim::FPS;

const LOGICAL_STEP_SECONDS: f32 = 1.0 / FPS as f32;
const MAX_CATCH_UP_STEPS: usize = 8;
const DEMO_RESULT_DURATION_SECONDS: f32 = 3.0;
const ROUND_START_COUNTDOWN_SECONDS: f32 = 3.0;

/// The consumer reports whether the completed tick reached a presentation stop
/// or terminal round; any unused catch-up budget is discarded at that boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TickControl {
    Continue,
    Stop,
}

#[derive(Default)]
pub(super) struct FixedStepClock {
    accumulator: f32,
}

impl FixedStepClock {
    pub(super) fn reset(&mut self) {
        self.accumulator = 0.0;
    }

    /// Advance at most eight 60 Hz simulation ticks per rendered frame.
    /// An inactive frame never accumulates debt; a terminal/hit-stop tick
    /// consumes exactly one tick and clears the remaining budget.
    pub(super) fn run_frame(
        &mut self,
        active: bool,
        frame_seconds: f32,
        mut tick: impl FnMut() -> TickControl,
    ) -> usize {
        if !active {
            self.reset();
            return 0;
        }
        self.accumulator += if frame_seconds.is_finite() {
            frame_seconds.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let mut steps = 0;
        while self.accumulator >= LOGICAL_STEP_SECONDS && steps < MAX_CATCH_UP_STEPS {
            let control = tick();
            self.accumulator -= LOGICAL_STEP_SECONDS;
            steps += 1;
            if control == TickControl::Stop {
                self.reset();
                return steps;
            }
        }
        if steps == MAX_CATCH_UP_STEPS {
            self.accumulator = self.accumulator.min(LOGICAL_STEP_SECONDS);
        }
        steps
    }
}

/// Keeps demo results visible briefly before automatically starting another match.
#[derive(Default)]
pub(super) struct DemoResultTimer {
    elapsed_seconds: f32,
}

impl DemoResultTimer {
    /// Matches the Java demo's three-second result interval and freezes under overlays.
    pub(super) fn update(
        &mut self,
        mode: GameMode,
        has_round_result: bool,
        frozen: bool,
        frame_seconds: f32,
    ) -> bool {
        if mode != GameMode::Demo || !has_round_result {
            self.elapsed_seconds = 0.0;
            return false;
        }
        if !frozen {
            self.elapsed_seconds += frame_seconds.clamp(0.0, 0.25);
        }
        !frozen && self.elapsed_seconds >= DEMO_RESULT_DURATION_SECONDS
    }

    /// Clears the elapsed portion when the demo advances to another match.
    pub(super) fn reset(&mut self) {
        self.elapsed_seconds = 0.0;
    }
}

/// Freezes combat for the same three-second ready countdown used by the Java client.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoundStartTimer {
    elapsed_seconds: f32,
    pub(super) active: bool,
}

impl Default for RoundStartTimer {
    fn default() -> Self {
        Self {
            elapsed_seconds: 0.0,
            active: true,
        }
    }
}

impl RoundStartTimer {
    /// Starts a fresh 3-2-1 interval after launch or a round reset.
    pub(super) fn begin(&mut self) {
        self.elapsed_seconds = 0.0;
        self.active = true;
    }

    /// Advances only while gameplay overlays are closed, with a bounded frame delta.
    pub(super) fn advance(&mut self, frame_seconds: f32, frozen: bool) {
        if self.active && !frozen {
            self.elapsed_seconds = (self.elapsed_seconds + frame_seconds.clamp(0.0, 0.25))
                .min(ROUND_START_COUNTDOWN_SECONDS);
            if self.elapsed_seconds >= ROUND_START_COUNTDOWN_SECONDS {
                self.active = false;
            }
        }
    }

    /// Returns the visible 3, 2, or 1 while combat remains frozen.
    pub(super) fn displayed_number(self) -> Option<u8> {
        if !self.active {
            return None;
        }
        let remaining = ROUND_START_COUNTDOWN_SECONDS - self.elapsed_seconds;
        Some(remaining.ceil().clamp(1.0, 3.0) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_result_restarts_after_three_unfrozen_seconds() {
        let mut timer = DemoResultTimer::default();
        for _ in 0..11 {
            assert!(!timer.update(GameMode::Demo, true, false, 0.25));
        }
        assert!(timer.update(GameMode::Demo, true, false, 0.25));
        assert_eq!(timer.elapsed_seconds, DEMO_RESULT_DURATION_SECONDS);
    }

    #[test]
    fn demo_result_timer_freezes_during_pause_and_settings() {
        let mut timer = DemoResultTimer::default();
        assert!(!timer.update(GameMode::Demo, true, true, 3.0));
        assert!(!timer.update(GameMode::Demo, true, false, 0.5));
        assert_eq!(timer.elapsed_seconds, 0.25);
    }

    #[test]
    fn demo_result_timer_resets_when_result_or_demo_mode_ends() {
        let mut timer = DemoResultTimer {
            elapsed_seconds: 2.5,
        };
        assert!(!timer.update(GameMode::Demo, false, false, 0.1));
        assert_eq!(timer.elapsed_seconds, 0.0);
        timer.elapsed_seconds = 2.5;
        assert!(!timer.update(GameMode::VersusAi, true, false, 0.1));
        assert_eq!(timer.elapsed_seconds, 0.0);
    }

    #[test]
    fn round_start_timer_displays_three_two_one_then_starts_combat() {
        let mut timer = RoundStartTimer::default();
        assert_eq!(timer.displayed_number(), Some(3));
        for _ in 0..3 {
            timer.advance(0.25, false);
        }
        assert_eq!(timer.displayed_number(), Some(3));
        timer.advance(0.25, false);
        assert_eq!(timer.displayed_number(), Some(2));
        for _ in 0..4 {
            timer.advance(0.25, false);
        }
        assert_eq!(timer.displayed_number(), Some(1));
        for _ in 0..4 {
            timer.advance(0.25, false);
        }
        assert_eq!(timer.displayed_number(), None);
        assert!(!timer.active);
    }

    #[test]
    fn round_start_timer_freezes_and_restarts_after_a_round_reset() {
        let mut timer = RoundStartTimer::default();
        timer.advance(0.75, true);
        assert_eq!(timer.elapsed_seconds, 0.0);
        timer.advance(0.75, false);
        assert_eq!(timer.displayed_number(), Some(3));

        timer.begin();
        assert_eq!(timer.elapsed_seconds, 0.0);
        assert_eq!(timer.displayed_number(), Some(3));
    }

    #[test]
    fn fixed_step_accumulates_fractional_frames_without_extra_ticks() {
        let mut clock = FixedStepClock::default();
        let mut count = 0;
        for _ in 0..120 {
            clock.run_frame(true, LOGICAL_STEP_SECONDS / 2.0, || {
                count += 1;
                TickControl::Continue
            });
        }
        assert_eq!(count, 60);
    }

    #[test]
    fn catch_up_is_bounded_and_pause_discards_debt() {
        let mut clock = FixedStepClock::default();
        assert_eq!(
            clock.run_frame(true, 10.0, || TickControl::Continue),
            MAX_CATCH_UP_STEPS
        );
        assert!(clock.accumulator <= LOGICAL_STEP_SECONDS);
        assert_eq!(clock.run_frame(false, 1.0, || panic!("paused tick")), 0);
        assert_eq!(clock.run_frame(true, 0.0, || panic!("stale debt")), 0);
        assert_eq!(
            clock.run_frame(true, f32::NAN, || panic!("invalid delta")),
            0
        );
        assert_eq!(clock.run_frame(true, -0.5, || panic!("negative delta")), 0);
    }

    #[test]
    fn stop_discards_catch_up_after_exactly_one_confirmed_tick() {
        let mut clock = FixedStepClock::default();
        let mut count = 0;
        assert_eq!(
            clock.run_frame(true, 0.25, || {
                count += 1;
                TickControl::Stop
            }),
            1
        );
        assert_eq!(count, 1);
        assert_eq!(clock.run_frame(false, 0.1, || panic!("hit stop tick")), 0);
        assert_eq!(
            clock.run_frame(true, 0.0, || panic!("stale hit-stop debt")),
            0
        );
        assert_eq!(
            clock.run_frame(true, LOGICAL_STEP_SECONDS, || TickControl::Continue),
            1
        );
    }

    #[test]
    fn terminal_simulation_stops_without_replaying_events() {
        use dual_sim::{LONGBOW_CHARGE_FRAMES, PlayerInput, Simulation, SimulationConfig};
        let mut simulation = Simulation::new(SimulationConfig::default(), 1);
        let mut clock = FixedStepClock::default();
        let held = PlayerInput {
            longbow: true,
            ..PlayerInput::empty()
        };
        for _ in 0..LONGBOW_CHARGE_FRAMES {
            clock.run_frame(true, LOGICAL_STEP_SECONDS, || {
                simulation.step([held, PlayerInput::empty()]);
                TickControl::Continue
            });
        }
        let mut terminal_ticks = 0;
        for _ in 0..10 {
            let active = simulation.round_result().is_none();
            clock.run_frame(active, 0.25, || {
                simulation.step([PlayerInput::empty(); 2]);
                if simulation.round_result().is_some() {
                    terminal_ticks += 1;
                    TickControl::Stop
                } else {
                    TickControl::Continue
                }
            });
        }
        assert_eq!(terminal_ticks, 1);
        assert!(simulation.round_result().is_some());
        assert_eq!(clock.accumulator, 0.0);
    }
}
