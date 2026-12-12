use audio_feedback::AudioFeedback;
use dual_sim::{Side, Vec2 as WorldVec2};
use macroquad::prelude::*;
use settings::AudioSettings;

mod aim_feedback;
mod audio_feedback;
mod combat_feedback;
mod effects;
mod frame_clock;
mod hud;
mod local_input;
mod match_flow;
mod mode_menu;
mod renderer;
mod settings;
mod viewport;

use combat_feedback::CombatFeedback;
#[cfg(test)]
use dual_sim::{AiController, AiDifficulty};
use effects::VisualEffects;
use frame_clock::{DemoResultTimer, FixedStepClock, RoundStartTimer, TickControl};
use hud::TacticalFeedback;
use local_input::{LocalInput, WindowInputEvents};
use match_flow::{GameMode, LocalMatch, MatchSelection};
#[cfg(test)]
use match_flow::{MATCH_SEED, create_ai_pair};
use mode_menu::{MenuOutcome, ModeMenu};
use renderer::{HudState, draw_snapshot};
use viewport::{Viewport, point_in_button};

/// Defines the clickable actions on the settings overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPointerAction {
    Open,
    Close,
    DecreaseVolume,
    ToggleMute,
    IncreaseVolume,
}

/// Requests the resizable, high-DPI desktop window used by the local client.
fn window_conf() -> Conf {
    Conf {
        window_title: "Dual".to_owned(),
        window_width: 1920,
        window_height: 1080,
        window_resizable: true,
        high_dpi: true,
        ..Default::default()
    }
}

/// Runs input collection, the bounded fixed-step simulation loop, and snapshot rendering.
#[macroquad::main(window_conf)]
async fn main() {
    let audio_feedback = AudioFeedback::start();
    let mut session = LocalMatch::new(MatchSelection::default());
    let mut mode_menu = None::<ModeMenu>;
    let mut clock = FixedStepClock::default();
    let mut paused = false;
    let mut settings_open = false;
    let mut audio_settings = AudioSettings::default();
    let mut visual_effects = VisualEffects::default();
    let mut combat_feedback = CombatFeedback::default();
    let mut tactical_feedback = TacticalFeedback::default();
    let mut demo_result_timer = DemoResultTimer::default();
    let mut round_start_timer = RoundStartTimer::default();
    let mut local_input = LocalInput::default();
    let mut window_input = WindowInputEvents::default();
    let focus_subscriber = macroquad::input::utils::register_input_subscriber();

    loop {
        let frame_seconds = get_frame_time();
        let viewport = Viewport::from_window();
        let game_mode = session.selection().choice.mode();
        let mode_menu_was_open = mode_menu.is_some();
        window_input.begin_frame();
        macroquad::input::utils::repeat_all_miniquad_input(&mut window_input, focus_subscriber);
        let focus_lost = window_input.take_lost_focus();
        let accepts_window_commands = window_input.focused() && !focus_lost;
        let pause_was_active = paused;
        if focus_lost {
            if should_pause_on_focus_loss(game_mode) {
                paused = true;
            }
            clock.reset();
            local_input.clear_actions();
        }
        let settings_was_open = settings_open;
        let mut reset_round = false;
        // Read the pointer once; hit tests reject the letterbox.
        let click_point = if is_mouse_button_pressed(MouseButton::Left) {
            let (x, y) = mouse_position();
            viewport.arena_point(vec2(x, y))
        } else {
            None
        };
        if !accepts_window_commands {
            // Do not dispatch presentation commands while unfocused or on a focus-loss frame.
        } else if let Some(menu) = &mut mode_menu {
            let action = menu
                .keyboard_action()
                .or_else(|| mode_menu::action_at(click_point));
            if let Some(action) = action {
                match menu.apply(action) {
                    MenuOutcome::Editing => {}
                    MenuOutcome::Cancel => mode_menu = None,
                    MenuOutcome::Start(selection) => {
                        session.start(selection);
                        mode_menu = None;
                        paused = false;
                        reset_round = true;
                    }
                }
            }
        } else if settings_open {
            if is_key_pressed(KeyCode::Escape) {
                settings_open = false;
            } else if is_key_pressed(KeyCode::Equal) || is_key_pressed(KeyCode::KpAdd) {
                audio_settings.increase_volume();
            } else if is_key_pressed(KeyCode::Minus) || is_key_pressed(KeyCode::KpSubtract) {
                audio_settings.decrease_volume();
            } else if is_key_pressed(KeyCode::M) {
                audio_settings.toggle_mute();
            } else if let Some(action) = settings_pointer_action(viewport, true) {
                match action {
                    SettingsPointerAction::DecreaseVolume => audio_settings.decrease_volume(),
                    SettingsPointerAction::ToggleMute => audio_settings.toggle_mute(),
                    SettingsPointerAction::IncreaseVolume => audio_settings.increase_volume(),
                    SettingsPointerAction::Close => settings_open = false,
                    SettingsPointerAction::Open => {}
                }
            }
            clock.reset();
            local_input.clear_actions();
        } else if is_key_pressed(KeyCode::O)
            || settings_pointer_action(viewport, false) == Some(SettingsPointerAction::Open)
        {
            settings_open = true;
            clock.reset();
            local_input.clear_actions();
        } else if is_key_pressed(KeyCode::Tab) || mode_menu::open_button_hit(click_point) {
            mode_menu = Some(ModeMenu::new(session.selection()));
        } else {
            if is_key_pressed(KeyCode::P) {
                paused = !paused;
                clock.reset();
                local_input.clear_actions();
            } else if !paused {
                let mut selection = session.selection();
                let choice = mode_menu::shortcut_choice();
                let toggle_arena = is_key_pressed(KeyCode::C);
                if let Some(choice) = choice {
                    selection.choice = choice;
                }
                if toggle_arena {
                    selection.toggle_arena();
                }
                if choice.is_some() || toggle_arena {
                    session.start(selection);
                    reset_round = true;
                } else if is_key_pressed(KeyCode::R) && !combat_feedback.lethal_freezing() {
                    session.restart_or_advance();
                    reset_round = true;
                }
            }
        }

        if reset_round {
            visual_effects.clear();
            combat_feedback.clear();
            tactical_feedback.clear();
            clock.reset();
            demo_result_timer.reset();
            round_start_timer.begin();
            local_input.reset_round();
        }

        let game_mode = session.selection().choice.mode();
        // Treat both opening and closing an overlay as non-combat frames.
        let transition_freeze = settings_open
            || settings_was_open
            || pause_was_active
            || mode_menu.is_some()
            || mode_menu_was_open;
        if let Some(audio) = &audio_feedback {
            audio.set_volume(audio_settings.volume());
            if reset_round
                || (!pause_was_active && paused)
                || (!settings_was_open && settings_open)
                || (!mode_menu_was_open && mode_menu.is_some())
            {
                audio.clear();
            }
        }
        let combat_active = should_advance_simulation(paused, transition_freeze)
            && !round_start_timer.active
            && session.simulation().round_result().is_none();
        let local_input_active =
            combat_active && accepts_window_commands && game_mode != GameMode::Demo;
        local_input.sample(
            local_input_active,
            game_mode,
            combat_feedback.hit_stopped(),
            window_input.frame(viewport),
        );

        let was_hit_stopped = combat_feedback.hit_stopped();
        let was_lethal_freezing = combat_feedback.lethal_freezing();
        let steps = clock.run_frame(combat_active && !was_hit_stopped, frame_seconds, || {
            session.step(|snapshot| local_input.next_inputs(snapshot, game_mode));
            let simulation = session.simulation();
            let snapshot = simulation.snapshot();
            visual_effects.advance(&snapshot);
            combat_feedback.record(&snapshot);
            tactical_feedback.record(simulation.events());
            if let Some(audio) = &audio_feedback {
                audio.play_events(simulation.events());
            }
            if simulation.round_result().is_some() || combat_feedback.hit_stopped() {
                TickControl::Stop
            } else {
                TickControl::Continue
            }
        });
        if session.simulation().round_result().is_some() {
            local_input.clear_actions();
        }

        let overlay_frozen = paused || transition_freeze;
        let feedback_just_started = (!was_hit_stopped && combat_feedback.hit_stopped())
            || (!was_lethal_freezing && combat_feedback.lethal_freezing());
        if !feedback_just_started {
            combat_feedback.advance(frame_seconds, overlay_frozen);
        }
        let has_round_result = session.simulation().round_result().is_some();
        if !overlay_frozen && steps == 0 && (has_round_result || was_hit_stopped) {
            visual_effects.advance_presentation(frame_seconds);
        }
        tactical_feedback.advance(
            frame_seconds,
            overlay_frozen
                || was_hit_stopped
                || combat_feedback.hit_stopped()
                || was_lethal_freezing
                || combat_feedback.lethal_freezing(),
        );

        if demo_result_timer.update(
            game_mode,
            combat_feedback.result_visible(has_round_result),
            paused || transition_freeze,
            frame_seconds,
        ) {
            session.restart_demo();
            visual_effects.clear();
            combat_feedback.clear();
            tactical_feedback.clear();
            if let Some(audio) = &audio_feedback {
                audio.clear();
            }
            paused = false;
            clock.reset();
            demo_result_timer.reset();
            round_start_timer.begin();
            local_input.reset_round();
        }

        round_start_timer.advance(frame_seconds, paused || transition_freeze);

        clear_background(Color::from_rgba(24, 28, 36, 255));
        let selection = session.selection();
        let simulation = session.simulation();
        draw_snapshot(
            &simulation.snapshot(),
            &visual_effects,
            viewport,
            HudState {
                mode_label: selection.choice.label(),
                arena: selection.arena,
                game_mode,
                paused,
                settings_open,
                mode_menu,
                audio_volume_label: audio_settings.label(),
                tactical_feedback: tactical_feedback.display(simulation.round_result().is_some()),
                round_countdown: round_start_timer.displayed_number(),
                tactical_openings: [Side::One, Side::Two]
                    .map(|side| simulation.has_tactical_opening(side)),
                combat_feedback: &combat_feedback,
            },
        );
        next_frame().await;
    }
}

/// Settings and pause overlays both freeze rule time without changing match state.
fn should_advance_simulation(paused: bool, settings_open: bool) -> bool {
    !paused && !settings_open
}

/// Demo playback continues through focus changes; only active local matches auto-pause.
fn should_pause_on_focus_loss(game_mode: GameMode) -> bool {
    game_mode != GameMode::Demo
}

/// Turns the settings button and overlay hit targets into presentation-only menu actions.
fn settings_pointer_action(
    viewport: Viewport,
    settings_open: bool,
) -> Option<SettingsPointerAction> {
    if !is_mouse_button_pressed(MouseButton::Left) {
        return None;
    }
    let (mouse_x, mouse_y) = mouse_position();
    let point = viewport.screen_to_world(vec2(mouse_x, mouse_y));
    if settings_open {
        [
            (
                SettingsPointerAction::DecreaseVolume,
                WorldVec2::new(500.0, 380.0),
                116.0,
                48.0,
            ),
            (
                SettingsPointerAction::ToggleMute,
                WorldVec2::new(640.0, 380.0),
                180.0,
                48.0,
            ),
            (
                SettingsPointerAction::IncreaseVolume,
                WorldVec2::new(780.0, 380.0),
                116.0,
                48.0,
            ),
            (
                SettingsPointerAction::Close,
                WorldVec2::new(640.0, 500.0),
                240.0,
                48.0,
            ),
        ]
        .into_iter()
        .find_map(|(action, center, width, height)| {
            point_in_button(point, center, width, height).then_some(action)
        })
    } else {
        point_in_button(point, WorldVec2::new(1180.0, 44.0), 152.0, 40.0)
            .then_some(SettingsPointerAction::Open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_loss_pauses_active_local_modes_but_not_demo_playback() {
        assert!(!should_pause_on_focus_loss(GameMode::Demo));
        assert!(should_pause_on_focus_loss(GameMode::VersusAi));
        assert!(should_pause_on_focus_loss(GameMode::LocalTwoPlayer));
    }

    #[test]
    fn mode_selection_assigns_input_ownership_to_the_expected_players() {
        let demo = create_ai_pair(GameMode::Demo, AiDifficulty::Standard, MATCH_SEED);
        assert_eq!(demo[0].as_ref().map(AiController::side), Some(Side::One));
        assert_eq!(demo[1].as_ref().map(AiController::side), Some(Side::Two));

        let versus_ai = create_ai_pair(GameMode::VersusAi, AiDifficulty::Basic, MATCH_SEED);
        assert!(versus_ai[0].is_none());
        assert_eq!(
            versus_ai[1].as_ref().map(AiController::side),
            Some(Side::Two)
        );

        let local = create_ai_pair(GameMode::LocalTwoPlayer, AiDifficulty::Advanced, MATCH_SEED);
        assert!(local.iter().all(Option::is_none));
    }

    #[test]
    fn pause_and_settings_overlays_freeze_the_simulation() {
        assert!(should_advance_simulation(false, false));
        assert!(!should_advance_simulation(true, false));
        assert!(!should_advance_simulation(false, true));
        assert!(!should_advance_simulation(true, true));
    }
}
