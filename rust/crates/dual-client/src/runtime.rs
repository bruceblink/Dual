//! Window-independent local runtime. Owns the match lifecycle and presentation clocks.
use crate::audio_feedback::AudioFeedback;
use crate::combat_feedback::CombatFeedback;
use crate::effects::VisualEffects;
use crate::frame_clock::{DemoResultTimer, FixedStepClock, RoundStartTimer, TickControl};
use crate::hud::TacticalFeedback;
use crate::local_input::{LocalInput, PhysicalFrame};
use crate::match_flow::{GameMode, LocalMatch, MatchSelection, ModeChoice};
use crate::mode_menu::{MenuAction, MenuOutcome, ModeMenu};
use crate::renderer::HudState;
use crate::settings::AudioSettings;
use dual_sim::{FrameSnapshot, Side, SimEvent};

/// Pause may underlie one modal overlay; settings and mode selection are mutually exclusive.
#[derive(Clone, Copy, Default)]
pub(super) enum Overlay {
    #[default]
    None,
    Settings,
    Modes(ModeMenu),
}

impl Overlay {
    fn is_open(self) -> bool {
        !matches!(self, Self::None)
    }
}

#[derive(Clone, Copy)]
pub(super) struct UiState {
    pub(super) paused: bool,
    pub(super) overlay: Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SettingsAction {
    Close,
    DecreaseVolume,
    ToggleMute,
    IncreaseVolume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    TogglePause,
    OpenSettings,
    OpenModes,
    Settings(SettingsAction),
    Mode(MenuAction),
    Configure {
        choice: Option<ModeChoice>,
        toggle_arena: bool,
    },
    RestartRound,
}

pub(super) struct RuntimeFrame {
    pub(super) seconds: f32,
    pub(super) focused: bool,
    pub(super) focus_lost: bool,
    pub(super) command: Option<Command>,
    pub(super) input: PhysicalFrame,
}

/// An output port allows lifecycle tests to exercise real runtime code without an audio device.
pub(super) trait RuntimeAudio {
    fn set_volume(&mut self, volume: f32);
    fn clear(&mut self);
    fn play_events(&mut self, events: &[SimEvent]);
}

impl RuntimeAudio for Option<&AudioFeedback> {
    fn set_volume(&mut self, volume: f32) {
        if let Some(audio) = self {
            audio.set_volume(volume);
        }
    }

    fn clear(&mut self) {
        if let Some(audio) = self {
            audio.clear();
        }
    }

    fn play_events(&mut self, events: &[SimEvent]) {
        if let Some(audio) = self {
            audio.play_events(events);
        }
    }
}

pub(super) struct RuntimeView<'a> {
    pub(super) snapshot: FrameSnapshot,
    pub(super) effects: &'a VisualEffects,
    pub(super) hud: HudState<'a>,
}

pub(super) struct ClientRuntime {
    session: LocalMatch,
    overlay: Overlay,
    paused: bool,
    clock: FixedStepClock,
    audio_settings: AudioSettings,
    visual_effects: VisualEffects,
    combat_feedback: CombatFeedback,
    tactical_feedback: TacticalFeedback,
    demo_result_timer: DemoResultTimer,
    round_start_timer: RoundStartTimer,
    local_input: LocalInput,
}

impl Default for ClientRuntime {
    fn default() -> Self {
        Self::new(MatchSelection::default())
    }
}

impl ClientRuntime {
    fn new(selection: MatchSelection) -> Self {
        Self {
            session: LocalMatch::new(selection),
            overlay: Overlay::None,
            paused: false,
            clock: FixedStepClock::default(),
            audio_settings: AudioSettings::default(),
            visual_effects: VisualEffects::default(),
            combat_feedback: CombatFeedback::default(),
            tactical_feedback: TacticalFeedback::default(),
            demo_result_timer: DemoResultTimer::default(),
            round_start_timer: RoundStartTimer::default(),
            local_input: LocalInput::default(),
        }
    }

    pub(super) fn ui_state(&self) -> UiState {
        UiState {
            paused: self.paused,
            overlay: self.overlay,
        }
    }

    /// Commands are validated again at the runtime boundary, even if the adapter
    /// normally never emits an illegal command for the current modal state.
    /// Returns true only when a new round or match has actually been started.
    fn apply_command(&mut self, command: Command) -> bool {
        match (&mut self.overlay, command) {
            (Overlay::Settings, Command::Settings(action)) => match action {
                SettingsAction::Close => self.overlay = Overlay::None,
                SettingsAction::DecreaseVolume => self.audio_settings.decrease_volume(),
                SettingsAction::ToggleMute => self.audio_settings.toggle_mute(),
                SettingsAction::IncreaseVolume => self.audio_settings.increase_volume(),
            },
            (Overlay::Modes(menu), Command::Mode(action)) => match menu.apply(action) {
                MenuOutcome::Editing => {}
                MenuOutcome::Cancel => self.overlay = Overlay::None,
                MenuOutcome::Start(selection) => {
                    self.session.start(selection);
                    self.overlay = Overlay::None;
                    self.paused = false;
                    return true;
                }
            },
            (Overlay::None, Command::OpenSettings) => self.overlay = Overlay::Settings,
            (Overlay::None, Command::OpenModes) => {
                self.overlay = Overlay::Modes(ModeMenu::new(self.session.selection()));
            }
            (Overlay::None, Command::TogglePause) => self.paused = !self.paused,
            (
                Overlay::None,
                Command::Configure {
                    choice,
                    toggle_arena,
                },
            ) if !self.paused && (choice.is_some() || toggle_arena) => {
                let mut selection = self.session.selection();
                if let Some(choice) = choice {
                    selection.choice = choice;
                }
                if toggle_arena {
                    selection.toggle_arena();
                }
                self.session.start(selection);
                return true;
            }
            (Overlay::None, Command::RestartRound)
                if !self.paused && !self.combat_feedback.lethal_freezing() =>
            {
                self.session.restart_or_advance();
                return true;
            }
            _ => {}
        }
        false
    }

    /// Single reset path for mode/arena changes, next round, rematch and demo restart.
    /// Preserve user audio preferences and the physical input isolation state.
    fn reset_round_presentation(&mut self, audio: &mut impl RuntimeAudio) {
        self.visual_effects.clear();
        self.combat_feedback.clear();
        self.tactical_feedback.clear();
        self.clock.reset();
        self.demo_result_timer.reset();
        self.round_start_timer.begin();
        self.local_input.reset_round();
        audio.clear();
    }

    /// Advances one host frame. No window or device calls are made here.
    pub(super) fn advance(&mut self, frame: RuntimeFrame, audio: &mut impl RuntimeAudio) {
        let seconds = if frame.seconds.is_finite() {
            frame.seconds.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let paused_before = self.paused;
        let overlay_before = self.overlay.is_open();
        let accepts_commands = frame.focused && !frame.focus_lost;
        if frame.focus_lost {
            if self.session.selection().choice.mode() != GameMode::Demo {
                self.paused = true;
            }
            self.clock.reset();
            self.local_input.clear_actions();
        }

        let reset = accepts_commands
            && frame
                .command
                .is_some_and(|command| self.apply_command(command));
        audio.set_volume(self.audio_settings.volume());
        if reset {
            self.reset_round_presentation(audio);
        } else if (!paused_before && self.paused) || (!overlay_before && self.overlay.is_open()) {
            audio.clear();
        }

        let game_mode = self.session.selection().choice.mode();
        // Opening and closing modal layers (or resuming) never advance combat on that frame.
        let overlay_frozen =
            self.paused || paused_before || self.overlay.is_open() || overlay_before;
        let combat_active = !overlay_frozen
            && !self.round_start_timer.active
            && self.session.simulation().round_result().is_none();
        self.local_input.sample(
            combat_active && accepts_commands,
            game_mode,
            self.combat_feedback.hit_stopped(),
            frame.input,
        );

        let was_hit_stopped = self.combat_feedback.hit_stopped();
        let was_lethal_freezing = self.combat_feedback.lethal_freezing();
        let steps = self
            .clock
            .run_frame(combat_active && !was_hit_stopped, seconds, || {
                self.session
                    .step(|snapshot| self.local_input.next_inputs(snapshot, game_mode));
                let simulation = self.session.simulation();
                let snapshot = simulation.snapshot();
                self.visual_effects.advance(&snapshot);
                self.combat_feedback.record(&snapshot);
                self.tactical_feedback.record(simulation.events());
                audio.play_events(simulation.events());
                if simulation.round_result().is_some() || self.combat_feedback.hit_stopped() {
                    TickControl::Stop
                } else {
                    TickControl::Continue
                }
            });
        if self.session.simulation().round_result().is_some() {
            self.local_input.clear_actions();
        }

        let feedback_just_started = (!was_hit_stopped && self.combat_feedback.hit_stopped())
            || (!was_lethal_freezing && self.combat_feedback.lethal_freezing());
        if !feedback_just_started {
            self.combat_feedback.advance(seconds, overlay_frozen);
        }
        let has_round_result = self.session.simulation().round_result().is_some();
        if !overlay_frozen && steps == 0 && (has_round_result || was_hit_stopped) {
            self.visual_effects.advance_presentation(seconds);
        }
        self.tactical_feedback.advance(
            seconds,
            overlay_frozen
                || was_hit_stopped
                || self.combat_feedback.hit_stopped()
                || was_lethal_freezing
                || self.combat_feedback.lethal_freezing(),
        );
        if self.demo_result_timer.update(
            game_mode,
            self.combat_feedback.result_visible(has_round_result),
            overlay_frozen,
            seconds,
        ) {
            self.session.restart_demo();
            self.paused = false;
            self.reset_round_presentation(audio);
        }
        self.round_start_timer.advance(seconds, overlay_frozen);
    }

    /// The renderer receives only a copied rules snapshot and read-only presentation state.
    pub(super) fn view(&self) -> RuntimeView<'_> {
        let selection = self.session.selection();
        let simulation = self.session.simulation();
        RuntimeView {
            snapshot: simulation.snapshot(),
            effects: &self.visual_effects,
            hud: HudState {
                mode_label: selection.choice.label(),
                arena: selection.arena,
                game_mode: selection.choice.mode(),
                paused: self.paused,
                settings_open: matches!(self.overlay, Overlay::Settings),
                mode_menu: match self.overlay {
                    Overlay::Modes(menu) => Some(menu),
                    _ => None,
                },
                audio_volume_label: self.audio_settings.label(),
                tactical_feedback: self
                    .tactical_feedback
                    .display(simulation.round_result().is_some()),
                round_countdown: self.round_start_timer.displayed_number(),
                tactical_openings: [Side::One, Side::Two]
                    .map(|side| simulation.has_tactical_opening(side)),
                combat_feedback: &self.combat_feedback,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_flow::MATCH_SEED;
    use dual_sim::{AiController, AiDifficulty, ArenaKind, PlayerInput};

    #[derive(Default)]
    struct RecordingAudio {
        clears: usize,
        volume: f32,
        events: Vec<SimEvent>,
    }

    impl RuntimeAudio for RecordingAudio {
        fn set_volume(&mut self, volume: f32) {
            self.volume = volume;
        }
        fn clear(&mut self) {
            self.clears += 1;
        }
        fn play_events(&mut self, events: &[SimEvent]) {
            self.events.extend_from_slice(events);
        }
    }

    fn frame(
        runtime: &mut ClientRuntime,
        audio: &mut RecordingAudio,
        command: Option<Command>,
        seconds: f32,
    ) {
        runtime.advance(
            RuntimeFrame {
                seconds,
                focused: true,
                focus_lost: false,
                command,
                input: PhysicalFrame::default(),
            },
            audio,
        );
    }

    fn local() -> ClientRuntime {
        ClientRuntime::new(MatchSelection {
            choice: ModeChoice::Local,
            arena: ArenaKind::Open,
        })
    }

    fn ready(runtime: &mut ClientRuntime, audio: &mut RecordingAudio) {
        for _ in 0..12 {
            frame(runtime, audio, None, 0.25);
        }
        assert!(runtime.view().hud.round_countdown.is_none());
        assert_eq!(runtime.session.simulation().frame(), 0);
    }

    #[test]
    fn modal_commands_are_exclusive_and_cancel_preserves_paused_match() {
        let mut runtime = local();
        let mut audio = RecordingAudio::default();
        ready(&mut runtime, &mut audio);
        frame(&mut runtime, &mut audio, None, 0.05);
        let before = runtime.view().snapshot;
        frame(&mut runtime, &mut audio, Some(Command::TogglePause), 0.25);
        frame(&mut runtime, &mut audio, Some(Command::OpenSettings), 0.25);
        frame(&mut runtime, &mut audio, Some(Command::OpenModes), 0.25);
        frame(&mut runtime, &mut audio, Some(Command::TogglePause), 0.25);
        assert!(runtime.view().hud.settings_open && runtime.view().hud.paused);
        assert!(runtime.view().hud.mode_menu.is_none());
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Settings(SettingsAction::DecreaseVolume)),
            0.25,
        );
        assert_eq!(audio.volume, 0.5);
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Settings(SettingsAction::Close)),
            0.25,
        );
        frame(&mut runtime, &mut audio, Some(Command::OpenModes), 0.25);
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Mode(MenuAction::ChooseArena(
                ArenaKind::CentralCover,
            ))),
            0.25,
        );
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Mode(MenuAction::Cancel)),
            0.25,
        );
        assert!(runtime.view().hud.paused);
        assert_eq!(runtime.view().snapshot, before);
        assert_eq!(audio.clears, 3);
        frame(&mut runtime, &mut audio, Some(Command::TogglePause), 0.25);
        assert_eq!(runtime.view().snapshot, before);
        frame(&mut runtime, &mut audio, None, 0.05);
        assert!(runtime.view().snapshot.frame > before.frame);
    }

    #[test]
    fn confirmation_and_shortcuts_share_reset_and_preserve_audio_preferences() {
        let mut runtime = local();
        let mut audio = RecordingAudio::default();
        ready(&mut runtime, &mut audio);
        frame(&mut runtime, &mut audio, Some(Command::OpenSettings), 0.0);
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Settings(SettingsAction::ToggleMute)),
            0.0,
        );
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Settings(SettingsAction::Close)),
            0.0,
        );
        frame(&mut runtime, &mut audio, Some(Command::OpenModes), 0.0);
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Mode(MenuAction::ChooseMode(ModeChoice::Advanced))),
            0.0,
        );
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Mode(MenuAction::ChooseArena(
                ArenaKind::CentralCover,
            ))),
            0.0,
        );
        let clears = audio.clears;
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Mode(MenuAction::Start)),
            0.25,
        );
        assert_eq!(audio.clears, clears + 1);
        assert_eq!(runtime.view().hud.mode_label, "AI: ADVANCED");
        assert_eq!(runtime.view().hud.arena, ArenaKind::CentralCover);
        assert_eq!(runtime.view().hud.round_countdown, Some(3));
        assert_eq!(runtime.view().snapshot.frame, 0);
        assert_eq!(runtime.view().hud.audio_volume_label, "Muted");
        frame(
            &mut runtime,
            &mut audio,
            Some(Command::Configure {
                choice: Some(ModeChoice::Local),
                toggle_arena: true,
            }),
            0.0,
        );
        assert_eq!(audio.clears, clears + 2);
        assert_eq!(runtime.view().hud.game_mode, GameMode::LocalTwoPlayer);
        assert_eq!(runtime.view().hud.arena, ArenaKind::Open);
        assert_eq!(runtime.view().hud.audio_volume_label, "Muted");
    }

    #[test]
    fn focus_loss_rejects_commands_and_pauses_local_but_not_demo() {
        let mut audio = RecordingAudio::default();
        for choice in [ModeChoice::Local, ModeChoice::Standard, ModeChoice::Demo] {
            let mut runtime = ClientRuntime::new(MatchSelection {
                choice,
                arena: ArenaKind::Open,
            });
            ready(&mut runtime, &mut audio);
            runtime.advance(
                RuntimeFrame {
                    seconds: 0.05,
                    focused: false,
                    focus_lost: true,
                    command: Some(Command::OpenSettings),
                    input: PhysicalFrame::default(),
                },
                &mut audio,
            );
            assert!(!runtime.view().hud.settings_open);
            assert_eq!(runtime.view().hud.paused, choice != ModeChoice::Demo);
            if choice != ModeChoice::Demo {
                assert_eq!(runtime.view().snapshot.frame, 0);
            } else {
                assert!(runtime.view().snapshot.frame > 0);
            }
            runtime.advance(
                RuntimeFrame {
                    seconds: 0.25,
                    focused: false,
                    focus_lost: false,
                    command: Some(Command::TogglePause),
                    input: PhysicalFrame::default(),
                },
                &mut audio,
            );
            assert_eq!(runtime.view().hud.paused, choice != ModeChoice::Demo);
        }
    }

    #[test]
    fn terminal_freeze_rejects_restart_then_next_round_resets_once() {
        let mut runtime = local();
        let mut audio = RecordingAudio::default();
        ready(&mut runtime, &mut audio);
        // Drive the actual match session to a confirmed terminal frame.
        let held = PlayerInput {
            longbow: true,
            ..PlayerInput::empty()
        };
        for _ in 0..dual_sim::LONGBOW_CHARGE_FRAMES {
            runtime.session.step(|_| [held, PlayerInput::empty()]);
        }
        for _ in 0..20 {
            runtime.session.step(|_| [PlayerInput::empty(); 2]);
            if runtime.session.simulation().round_result().is_some() {
                break;
            }
        }
        let terminal = runtime.session.simulation().snapshot();
        assert!(terminal.round_result.is_some());
        runtime.combat_feedback.record(&terminal);
        frame(&mut runtime, &mut audio, Some(Command::RestartRound), 0.05);
        assert_eq!(runtime.view().snapshot, terminal);
        assert_eq!(audio.clears, 0);
        frame(&mut runtime, &mut audio, None, 0.25);
        assert!(runtime.combat_feedback.result_visible(true));
        frame(&mut runtime, &mut audio, Some(Command::RestartRound), 0.0);
        assert_eq!(audio.clears, 1);
        assert_eq!(runtime.view().snapshot.frame, 0);
        assert_eq!(runtime.view().snapshot.score.player_one_wins, 1);
        assert!(runtime.view().snapshot.round_result.is_none());
        assert_eq!(runtime.view().hud.round_countdown, Some(3));
        assert!(!runtime.combat_feedback.lethal_freezing());
    }

    #[test]
    fn automatic_demo_restart_uses_same_reset_path() {
        let mut runtime = ClientRuntime::default();
        let mut audio = RecordingAudio::default();
        ready(&mut runtime, &mut audio);
        // Advance the deterministic demo without window timing until it completes a round.
        for _ in 0..10800 {
            runtime.session.step(|_| [PlayerInput::empty(); 2]);
            if runtime.session.simulation().round_result().is_some() {
                break;
            }
        }
        let terminal = runtime.session.simulation().snapshot();
        assert!(terminal.round_result.is_some());
        runtime.combat_feedback.record(&terminal);
        for _ in 0..13 {
            frame(&mut runtime, &mut audio, None, 0.25);
        }
        assert_eq!(runtime.view().snapshot.seed, MATCH_SEED + 1);
        assert_eq!(runtime.view().snapshot.frame, 0);
        assert!(runtime.view().snapshot.round_result.is_none());
        assert_eq!(audio.clears, 1);
        assert_eq!(runtime.view().hud.round_countdown, Some(3));
    }

    #[test]
    fn mode_selection_assigns_input_ownership_to_the_expected_players() {
        use crate::match_flow::create_ai_pair;
        let demo = create_ai_pair(GameMode::Demo, AiDifficulty::Standard, MATCH_SEED);
        assert_eq!(demo[0].as_ref().map(AiController::side), Some(Side::One));
        assert_eq!(demo[1].as_ref().map(AiController::side), Some(Side::Two));
        let ai = create_ai_pair(GameMode::VersusAi, AiDifficulty::Basic, MATCH_SEED);
        assert!(ai[0].is_none());
        assert_eq!(ai[1].as_ref().map(AiController::side), Some(Side::Two));
        assert!(
            create_ai_pair(GameMode::LocalTwoPlayer, AiDifficulty::Advanced, MATCH_SEED)
                .iter()
                .all(Option::is_none)
        );
    }
    #[test]
    fn physical_input_runs_three_rounds_and_rematch_without_duplicate_events() {
        use macroquad::prelude::KeyCode;
        let mut runtime = local();
        let mut audio = RecordingAudio::default();
        let step = 1.0 / dual_sim::FPS as f32;
        for round in 1..=3 {
            ready(&mut runtime, &mut audio);
            // Enable the keyboard adapter with no held keys before a fresh charge.
            frame(&mut runtime, &mut audio, None, 0.0);
            for _ in 0..dual_sim::LONGBOW_CHARGE_FRAMES {
                let input = PhysicalFrame::test_input(&[KeyCode::X], None);
                runtime.advance(
                    RuntimeFrame {
                        seconds: step,
                        focused: true,
                        focus_lost: false,
                        command: None,
                        input,
                    },
                    &mut audio,
                );
            }
            for _ in 0..120 {
                frame(&mut runtime, &mut audio, None, step);
                if runtime.view().snapshot.round_result.is_some() {
                    break;
                }
            }
            let result = runtime
                .view()
                .snapshot
                .round_result
                .expect("physical-input round completes");
            assert_eq!(result.round_number(), round);
            assert_eq!(runtime.view().snapshot.score.player_one_wins, round);
            assert_eq!(result.match_complete(), round == 3);
            let terminal = runtime.view().snapshot;
            for _ in 0..10 {
                frame(&mut runtime, &mut audio, None, 0.25);
            }
            assert_eq!(runtime.view().snapshot, terminal);
            assert_eq!(
                audio
                    .events
                    .iter()
                    .filter(|event| matches!(
                        event,
                        SimEvent::LongbowFired {
                            attacker: Side::One
                        }
                    ))
                    .count(),
                round as usize
            );
            assert_eq!(
                audio
                    .events
                    .iter()
                    .filter(|event| matches!(
                        event,
                        SimEvent::LongbowHit {
                            attacker: Side::One,
                            ..
                        }
                    ))
                    .count(),
                round as usize
            );
            frame(&mut runtime, &mut audio, Some(Command::RestartRound), 0.0);
            assert_eq!(runtime.view().snapshot.frame, 0);
            assert_eq!(
                runtime.view().snapshot.score.player_one_wins,
                if round == 3 { 0 } else { round }
            );
            assert!(runtime.view().snapshot.round_result.is_none());
            assert_eq!(audio.clears, round as usize);
        }
    }
}
