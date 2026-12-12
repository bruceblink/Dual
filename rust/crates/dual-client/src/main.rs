use audio_feedback::AudioFeedback;
use dual_sim::{
    ARENA_HEIGHT, ARENA_WIDTH, ArenaKind, FPS, FrameSnapshot, PLAYER_BODY_SIZE, PlayerPhase, Side,
    Simulation, Vec2 as WorldVec2,
};
use macroquad::prelude::*;
use settings::AudioSettings;

mod aim_feedback;
mod audio_feedback;
mod combat_feedback;
mod effects;
mod hud;
mod local_input;
mod match_flow;
mod mode_menu;
mod settings;

use combat_feedback::CombatFeedback;
#[cfg(test)]
use dual_sim::{AiController, AiDifficulty, PlayerInput, SimulationConfig};
use effects::VisualEffects;
use hud::TacticalFeedback;
use local_input::{LocalInput, WindowInputEvents};
use match_flow::{GameMode, LocalMatch, MatchSelection};
#[cfg(test)]
use match_flow::{MATCH_SEED, create_ai_pair};
use mode_menu::{MenuOutcome, ModeMenu};

const LOGICAL_STEP_SECONDS: f32 = 1.0 / FPS as f32;
const MAX_CATCH_UP_STEPS: usize = 8;
const DEMO_RESULT_DURATION_SECONDS: f32 = 3.0;
const ROUND_START_COUNTDOWN_SECONDS: f32 = 3.0;
/// Carries presentation-only state from the loop into the immutable-snapshot HUD.
struct HudState<'a> {
    mode_label: &'a str,
    arena: ArenaKind,
    game_mode: GameMode,
    paused: bool,
    settings_open: bool,
    mode_menu: Option<ModeMenu>,
    audio_volume_label: &'a str,
    tactical_feedback: Option<hud::TacticalFeedbackDisplay>,
    round_countdown: Option<u8>,
    combat_feedback: &'a CombatFeedback,
}

/// Defines the clickable actions on the settings overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPointerAction {
    Open,
    Close,
    DecreaseVolume,
    ToggleMute,
    IncreaseVolume,
}

/// Keeps demo results visible briefly before automatically starting another match.
#[derive(Default)]
struct DemoResultTimer {
    elapsed_seconds: f32,
}

impl DemoResultTimer {
    /// Matches the Java demo's three-second result interval and freezes under overlays.
    fn update(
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
    fn reset(&mut self) {
        self.elapsed_seconds = 0.0;
    }
}

/// Freezes combat for the same three-second ready countdown used by the Java client.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RoundStartTimer {
    elapsed_seconds: f32,
    active: bool,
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
    fn begin(&mut self) {
        self.elapsed_seconds = 0.0;
        self.active = true;
    }

    /// Advances only while gameplay overlays are closed, with a bounded frame delta.
    fn advance(&mut self, frame_seconds: f32, frozen: bool) {
        if self.active && !frozen {
            self.elapsed_seconds = (self.elapsed_seconds + frame_seconds.clamp(0.0, 0.25))
                .min(ROUND_START_COUNTDOWN_SECONDS);
            if self.elapsed_seconds >= ROUND_START_COUNTDOWN_SECONDS {
                self.active = false;
            }
        }
    }

    /// Returns the visible 3, 2, or 1 while combat remains frozen.
    fn displayed_number(self) -> Option<u8> {
        if !self.active {
            return None;
        }
        let remaining = ROUND_START_COUNTDOWN_SECONDS - self.elapsed_seconds;
        Some(remaining.ceil().clamp(1.0, 3.0) as u8)
    }
}

/// Maps the fixed 1280×720 rules world into a centered, aspect-preserving window.
#[derive(Clone, Copy)]
struct Viewport {
    /// Window-space origin of the logical arena.
    left: f32,
    /// Window-space top edge after aspect-ratio letterboxing.
    top: f32,
    /// Uniform scale applied to world coordinates and drawing sizes.
    scale: f32,
}

impl Viewport {
    /// Reads the current window dimensions and builds its logical-canvas transform.
    fn from_window() -> Self {
        Self::for_size(screen_width(), screen_height())
    }

    /// Keeps the arena fully visible at any positive window size without stretching it.
    fn for_size(width: f32, height: f32) -> Self {
        let scale = (width / ARENA_WIDTH)
            .min(height / ARENA_HEIGHT)
            .max(f32::EPSILON);
        Self {
            left: (width - ARENA_WIDTH * scale) * 0.5,
            top: (height - ARENA_HEIGHT * scale) * 0.5,
            scale,
        }
    }

    /// Converts one rules-world point into window pixels.
    fn world_to_screen(self, point: WorldVec2) -> macroquad::math::Vec2 {
        vec2(
            self.left + point.x * self.scale,
            self.top + point.y * self.scale,
        )
    }

    /// Converts mouse coordinates back into the simulation's fixed logical arena.
    fn screen_to_world(self, point: macroquad::math::Vec2) -> WorldVec2 {
        WorldVec2::new(
            (point.x - self.left) / self.scale,
            (point.y - self.top) / self.scale,
        )
    }

    /// Rejects points in the letterbox, including the exclusive right/bottom edges.
    fn arena_point(self, point: macroquad::math::Vec2) -> Option<WorldVec2> {
        let world = self.screen_to_world(point);
        ((0.0..ARENA_WIDTH).contains(&world.x) && (0.0..ARENA_HEIGHT).contains(&world.y))
            .then_some(world)
    }

    /// Scales one logical drawing dimension with the arena.
    fn logical_size(self, size: f32) -> f32 {
        size * self.scale
    }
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
    let mut accumulator = 0.0;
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
            accumulator = 0.0;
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
            accumulator = 0.0;
            local_input.clear_actions();
        } else if is_key_pressed(KeyCode::O)
            || settings_pointer_action(viewport, false) == Some(SettingsPointerAction::Open)
        {
            settings_open = true;
            accumulator = 0.0;
            local_input.clear_actions();
        } else if is_key_pressed(KeyCode::Tab) || mode_menu::open_button_hit(click_point) {
            mode_menu = Some(ModeMenu::new(session.selection()));
        } else {
            if is_key_pressed(KeyCode::P) {
                paused = !paused;
                accumulator = 0.0;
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
            accumulator = 0.0;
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
        if combat_active && !was_hit_stopped {
            accumulator += get_frame_time().clamp(0.0, 0.25);
        } else {
            accumulator = 0.0;
        }
        let mut steps = 0;
        while can_step_combat(
            combat_active && !combat_feedback.hit_stopped(),
            session.simulation().round_result().is_some(),
            accumulator,
            steps,
        ) {
            session.step(|snapshot| local_input.next_inputs(snapshot, game_mode));
            let simulation = session.simulation();
            let snapshot = simulation.snapshot();
            visual_effects.advance(&snapshot);
            combat_feedback.record(&snapshot);
            tactical_feedback.record(simulation.events());
            if let Some(audio) = &audio_feedback {
                audio.play_events(simulation.events());
            }
            accumulator -= LOGICAL_STEP_SECONDS;
            steps += 1;
        }
        if session.simulation().round_result().is_some() {
            accumulator = 0.0;
            local_input.clear_actions();
        } else if combat_feedback.hit_stopped() {
            // Never repay wall-clock hit stop as extra deterministic steps.
            accumulator = 0.0;
        } else if steps == MAX_CATCH_UP_STEPS {
            accumulator = accumulator.min(LOGICAL_STEP_SECONDS);
        }

        let overlay_frozen = paused || transition_freeze;
        let feedback_just_started = (!was_hit_stopped && combat_feedback.hit_stopped())
            || (!was_lethal_freezing && combat_feedback.lethal_freezing());
        if !feedback_just_started {
            combat_feedback.advance(get_frame_time(), overlay_frozen);
        }
        let has_round_result = session.simulation().round_result().is_some();
        if !overlay_frozen && steps == 0 && (has_round_result || was_hit_stopped) {
            visual_effects.advance_presentation(get_frame_time());
        }
        tactical_feedback.advance(
            get_frame_time(),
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
            get_frame_time(),
        ) {
            session.restart_demo();
            visual_effects.clear();
            combat_feedback.clear();
            tactical_feedback.clear();
            if let Some(audio) = &audio_feedback {
                audio.clear();
            }
            paused = false;
            accumulator = 0.0;
            demo_result_timer.reset();
            round_start_timer.begin();
            local_input.reset_round();
        }

        round_start_timer.advance(get_frame_time(), paused || transition_freeze);

        clear_background(Color::from_rgba(24, 28, 36, 255));
        let selection = session.selection();
        let simulation = session.simulation();
        draw_snapshot(
            simulation,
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

/// No frozen or terminal frame may be processed again by a catch-up tick.
fn can_step_combat(active: bool, finished: bool, accumulator: f32, steps: usize) -> bool {
    active && !finished && accumulator >= LOGICAL_STEP_SECONDS && steps < MAX_CATCH_UP_STEPS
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

/// Checks a rules-world point against one centered menu button rectangle.
fn point_in_button(point: WorldVec2, center: WorldVec2, width: f32, height: f32) -> bool {
    (center.x - width * 0.5..=center.x + width * 0.5).contains(&point.x)
        && (center.y - height * 0.5..=center.y + height * 0.5).contains(&point.y)
}

/// Renders a frame snapshot without changing simulation state.
fn draw_snapshot(
    simulation: &Simulation,
    snapshot: &FrameSnapshot,
    visual_effects: &VisualEffects,
    viewport: Viewport,
    hud: HudState<'_>,
) {
    let arena_top_left = viewport.world_to_screen(WorldVec2::new(0.0, 0.0));
    draw_rectangle(
        arena_top_left.x,
        arena_top_left.y,
        viewport.logical_size(ARENA_WIDTH),
        viewport.logical_size(ARENA_HEIGHT),
        Color::from_rgba(96, 96, 96, 255),
    );
    draw_grid(viewport);
    if simulation.config().arena == ArenaKind::CentralCover {
        draw_cover(viewport);
    }
    if snapshot.round_result.is_none() {
        for player in snapshot.players {
            aim_feedback::draw_feedback(
                player,
                snapshot.players[player.side.opponent().index()],
                simulation.config().arena,
                simulation.has_tactical_opening(player.side),
                viewport,
            );
        }
    }
    for arrow in &snapshot.arrows {
        draw_arrow(*arrow, viewport);
    }
    for player in snapshot.players {
        draw_player(
            player.position,
            player.side,
            player.phase,
            player.aim_angle,
            viewport,
        );
    }
    visual_effects.draw(viewport.left, viewport.top, viewport.scale);
    hud::draw_combat_status(snapshot, viewport, hud.game_mode);
    draw_hud(snapshot, viewport, hud);
}

/// Draws the arena grid inside the letterboxed logical canvas.
fn draw_grid(viewport: Viewport) {
    let grid_color = Color::from_rgba(112, 112, 112, 160);
    for index in 1..6 {
        let fraction = index as f32 / 6.0;
        let x = viewport.left + ARENA_WIDTH * viewport.scale * fraction;
        let y = viewport.top + ARENA_HEIGHT * viewport.scale * fraction;
        draw_line(
            x,
            viewport.top,
            x,
            viewport.top + ARENA_HEIGHT * viewport.scale,
            viewport.logical_size(1.0),
            grid_color,
        );
        draw_line(
            viewport.left,
            y,
            viewport.left + ARENA_WIDTH * viewport.scale,
            y,
            viewport.logical_size(1.0),
            grid_color,
        );
    }
}

/// Draws central cover in the same world coordinates used by collision rules.
fn draw_cover(viewport: Viewport) {
    let cover = ArenaKind::CentralCover
        .central_cover_rect()
        .expect("central cover has one rectangle");
    let top_left = viewport.world_to_screen(WorldVec2::new(cover.left(), cover.top()));
    draw_rectangle(
        top_left.x,
        top_left.y,
        viewport.logical_size(cover.width),
        viewport.logical_size(cover.height),
        Color::from_rgba(64, 64, 72, 235),
    );
    draw_rectangle_lines(
        top_left.x,
        top_left.y,
        viewport.logical_size(cover.width),
        viewport.logical_size(cover.height),
        viewport.logical_size(2.0),
        Color::from_rgba(16, 16, 20, 220),
    );
}

/// Draws one projectile from its immutable simulation snapshot.
fn draw_arrow(arrow: dual_sim::ArrowSnapshot, viewport: Viewport) {
    let position = viewport.world_to_screen(arrow.position);
    let direction = WorldVec2::new(arrow.rotation_angle.cos(), arrow.rotation_angle.sin());
    let length = match arrow.kind {
        dual_sim::ArrowKind::Shortbow => 18.0,
        dual_sim::ArrowKind::LongbowShaft => 28.0,
        dual_sim::ArrowKind::LongbowHead => 42.0,
    };
    let tail = viewport.world_to_screen(arrow.position.minus(direction.scale(length)));
    let color = if arrow.kind == dual_sim::ArrowKind::LongbowHead {
        Color::from_rgba(192, 64, 64, 255)
    } else {
        BLACK
    };
    draw_line(
        tail.x,
        tail.y,
        position.x,
        position.y,
        viewport.logical_size(if arrow.kind == dual_sim::ArrowKind::LongbowHead {
            4.0
        } else {
            2.0
        }),
        color,
    );
}

/// Draws one player body and aim guide from simulation-owned state.
fn draw_player(
    position: WorldVec2,
    side: Side,
    phase: PlayerPhase,
    aim_angle: f32,
    viewport: Viewport,
) {
    let center = viewport.world_to_screen(position);
    let body_color = if side == Side::One {
        Color::from_rgba(244, 244, 244, 255)
    } else {
        Color::from_rgba(20, 20, 24, 255)
    };
    let outline = if side == Side::One { BLACK } else { WHITE };
    let body_size = viewport.logical_size(PLAYER_BODY_SIZE);
    draw_rectangle(
        center.x - body_size * 0.5,
        center.y - body_size * 0.5,
        body_size,
        body_size,
        body_color,
    );
    draw_rectangle_lines(
        center.x - body_size * 0.5,
        center.y - body_size * 0.5,
        body_size,
        body_size,
        viewport.logical_size(2.0),
        outline,
    );
    if !matches!(phase, PlayerPhase::Dead | PlayerPhase::LongbowCharge) {
        let aim =
            viewport.world_to_screen(position.plus(WorldVec2::from_angle(aim_angle).scale(60.0)));
        draw_line(
            center.x,
            center.y,
            aim.x,
            aim.y,
            viewport.logical_size(1.0),
            if phase == PlayerPhase::Damaged {
                YELLOW
            } else {
                Color::from_rgba(96, 208, 232, 220)
            },
        );
    }
}

/// A settled round must keep its own number until the next round actually starts.
fn displayed_round(snapshot: &FrameSnapshot) -> u8 {
    snapshot.round_result.map_or_else(
        || snapshot.score.player_one_wins + snapshot.score.player_two_wins + 1,
        dual_protocol::RoundResult::round_number,
    )
}

fn player_labels(mode: GameMode) -> (&'static str, &'static str) {
    match mode {
        GameMode::Demo => ("AI 1", "AI 2"),
        GameMode::VersusAi => ("YOU", "RIVAL"),
        GameMode::LocalTwoPlayer => ("PLAYER 1", "PLAYER 2"),
    }
}

/// Displays match state, controls, pause feedback, and the completed-round prompt.
fn draw_hud(snapshot: &FrameSnapshot, viewport: Viewport, hud: HudState<'_>) {
    let result_visible = hud
        .combat_feedback
        .result_visible(snapshot.round_result.is_some());
    let (one_wins, two_wins) = combat_feedback::visible_wins(snapshot, result_visible);
    if hud.combat_feedback.lethal_freezing() {
        hud.combat_feedback.draw_trails(snapshot, viewport);
    }
    let (player_one_label, player_two_label) = player_labels(hud.game_mode);
    let score = format!(
        "ROUND {}  |  {player_one_label} {} - {} {player_two_label}  |  FIRST TO {}",
        displayed_round(snapshot),
        one_wins,
        two_wins,
        snapshot.score.rounds_to_win
    );
    draw_text(
        &score,
        viewport.left + viewport.logical_size(24.0),
        viewport.top + viewport.logical_size(32.0),
        viewport.logical_size(20.0),
        WHITE,
    );
    let controls = match hud.game_mode {
        GameMode::Demo => "DEMO: AI vs AI  |  TAB modes  1-3 vs AI  4 local duel",
        GameMode::VersusAi => {
            "WASD / arrows move | mouse aim | Z / click shortbow | X / right click longbow"
        }
        GameMode::LocalTwoPlayer => "P1: WASD / arrows, mouse, Z-X | P2: IJKL, TFGH aim, B-V",
    };
    draw_text(
        controls,
        viewport.left + viewport.logical_size(24.0),
        viewport.top + viewport.logical_size(58.0),
        viewport.logical_size(15.0),
        Color::from_rgba(224, 224, 224, 220),
    );
    mode_menu::draw_open_button(viewport);
    draw_menu_button(
        viewport,
        WorldVec2::new(1180.0, 44.0),
        152.0,
        40.0,
        "SETTINGS",
    );
    draw_text(
        format!(
            "{}  |  {}  |  C arena  P pause  R reset",
            hud.mode_label,
            if hud.arena == ArenaKind::CentralCover {
                "CENTRAL COVER"
            } else {
                "OPEN"
            }
        ),
        viewport.left + viewport.logical_size(24.0),
        viewport.top + viewport.logical_size(80.0),
        viewport.logical_size(14.0),
        Color::from_rgba(232, 192, 96, 255),
    );
    if let Some(result) = snapshot.round_result.filter(|_| result_visible) {
        draw_rectangle(
            viewport.left,
            viewport.top,
            viewport.logical_size(ARENA_WIDTH),
            viewport.logical_size(ARENA_HEIGHT),
            Color::from_rgba(8, 12, 18, 155),
        );
        hud.combat_feedback.draw_trails(snapshot, viewport);
        let winner = match (result.winner(), hud.game_mode) {
            (dual_protocol::WinnerSide::SideOne, GameMode::VersusAi) => "YOU WIN THE ROUND",
            (dual_protocol::WinnerSide::SideTwo, GameMode::VersusAi) => "RIVAL WINS THE ROUND",
            (dual_protocol::WinnerSide::SideOne, GameMode::LocalTwoPlayer) => {
                "PLAYER 1 WINS THE ROUND"
            }
            (dual_protocol::WinnerSide::SideTwo, GameMode::LocalTwoPlayer) => {
                "PLAYER 2 WINS THE ROUND"
            }
            (dual_protocol::WinnerSide::SideOne, GameMode::Demo) => "AI 1 WINS THE ROUND",
            (dual_protocol::WinnerSide::SideTwo, GameMode::Demo) => "AI 2 WINS THE ROUND",
        };
        let winner_size = viewport.logical_size(42.0);
        let winner_measure = measure_text(winner, None, winner_size as u16, 1.0);
        draw_text(
            winner,
            viewport.left + (viewport.logical_size(ARENA_WIDTH) - winner_measure.width) * 0.5,
            viewport.top + viewport.logical_size(336.0),
            winner_size,
            WHITE,
        );
        if hud.game_mode != GameMode::Demo && !hud.paused {
            let completed = if result.match_complete() {
                "MATCH COMPLETE - PRESS R TO PLAY AGAIN"
            } else {
                "PRESS R TO START THE NEXT ROUND"
            };
            let hint_size = viewport.logical_size(20.0);
            let hint_measure = measure_text(completed, None, hint_size as u16, 1.0);
            draw_text(
                completed,
                viewport.left + (viewport.logical_size(ARENA_WIDTH) - hint_measure.width) * 0.5,
                viewport.top + viewport.logical_size(384.0),
                hint_size,
                Color::from_rgba(232, 192, 96, 255),
            );
        }
        if let Some(label) = combat_feedback::lethal_label(snapshot, hud.game_mode) {
            let font_size = viewport.logical_size(22.0);
            let measure = measure_text(&label, None, font_size as u16, 1.0);
            draw_text(
                &label,
                viewport.left + (viewport.logical_size(ARENA_WIDTH) - measure.width) * 0.5,
                viewport.top + viewport.logical_size(430.0),
                font_size,
                Color::from_rgba(240, 96, 88, 255),
            );
        }
        hud::draw_round_report(snapshot, viewport, hud.game_mode);
    }
    if let Some(feedback) = hud.tactical_feedback
        && snapshot.round_result.is_none()
    {
        hud::draw_tactical_feedback(
            feedback,
            viewport,
            snapshot.round_result.is_some(),
            hud.game_mode,
        );
    }
    if hud.paused {
        draw_rectangle(
            viewport.left,
            viewport.top,
            viewport.logical_size(ARENA_WIDTH),
            viewport.logical_size(ARENA_HEIGHT),
            Color::from_rgba(8, 12, 18, 155),
        );
        let label = "PAUSED - PRESS P TO RESUME";
        let font_size = viewport.logical_size(36.0);
        let measure = measure_text(label, None, font_size as u16, 1.0);
        let label_y = if snapshot.round_result.is_some() {
            270.0
        } else {
            360.0
        };
        draw_text(
            label,
            viewport.left + (viewport.logical_size(ARENA_WIDTH) - measure.width) * 0.5,
            viewport.top + viewport.logical_size(label_y),
            font_size,
            WHITE,
        );
    }
    if hud.settings_open {
        draw_settings_overlay(viewport, hud.audio_volume_label);
    }
    if let Some(number) = hud.round_countdown
        && !hud.paused
        && !hud.settings_open
        && hud.mode_menu.is_none()
        && snapshot.round_result.is_none()
    {
        draw_round_countdown(number, viewport);
    }
    if let Some(menu) = hud.mode_menu {
        mode_menu::draw_overlay(menu, viewport);
    }
}

/// Shows the current round-start number while combat input and simulation remain frozen.
fn draw_round_countdown(number: u8, viewport: Viewport) {
    let center = viewport.world_to_screen(WorldVec2::new(640.0, 360.0));
    let radius = viewport.logical_size(96.0);
    draw_circle_lines(
        center.x,
        center.y,
        radius,
        viewport.logical_size(4.0),
        Color::from_rgba(232, 192, 96, 224),
    );
    let label = number.to_string();
    let font_size = viewport.logical_size(72.0);
    let measure = measure_text(&label, None, font_size as u16, 1.0);
    draw_text(
        &label,
        center.x - measure.width * 0.5,
        center.y + measure.height * 0.35,
        font_size,
        WHITE,
    );
}

/// Shows volume controls above the frozen match without resetting the current round.
fn draw_settings_overlay(viewport: Viewport, audio_volume_label: &str) {
    draw_rectangle(
        viewport.left,
        viewport.top,
        viewport.logical_size(ARENA_WIDTH),
        viewport.logical_size(ARENA_HEIGHT),
        Color::from_rgba(8, 12, 18, 255),
    );
    let center_x = viewport.left + viewport.logical_size(ARENA_WIDTH) * 0.5;
    let title = "SETTINGS";
    let title_size = viewport.logical_size(38.0);
    let title_measure = measure_text(title, None, title_size as u16, 1.0);
    draw_text(
        title,
        center_x - title_measure.width * 0.5,
        viewport.top + viewport.logical_size(270.0),
        title_size,
        WHITE,
    );
    let volume = format!("VOLUME  {audio_volume_label}");
    let volume_size = viewport.logical_size(26.0);
    let volume_measure = measure_text(&volume, None, volume_size as u16, 1.0);
    draw_text(
        &volume,
        center_x - volume_measure.width * 0.5,
        viewport.top + viewport.logical_size(330.0),
        volume_size,
        Color::from_rgba(232, 192, 96, 255),
    );
    draw_menu_button(viewport, WorldVec2::new(500.0, 380.0), 116.0, 48.0, "-");
    draw_menu_button(viewport, WorldVec2::new(640.0, 380.0), 180.0, 48.0, "MUTE");
    draw_menu_button(viewport, WorldVec2::new(780.0, 380.0), 116.0, 48.0, "+");
    let controls = "Click - / + to change volume, M to mute";
    let controls_size = viewport.logical_size(18.0);
    let controls_measure = measure_text(controls, None, controls_size as u16, 1.0);
    draw_text(
        controls,
        center_x - controls_measure.width * 0.5,
        viewport.top + viewport.logical_size(444.0),
        controls_size,
        Color::from_rgba(224, 224, 224, 255),
    );
    draw_menu_button(viewport, WorldVec2::new(640.0, 500.0), 240.0, 48.0, "BACK");
}

/// Draws a scaled button that shares the hit-box coordinates used by the settings input path.
fn draw_menu_button(viewport: Viewport, center: WorldVec2, width: f32, height: f32, label: &str) {
    let top_left = viewport.world_to_screen(WorldVec2::new(
        center.x - width * 0.5,
        center.y - height * 0.5,
    ));
    draw_rectangle(
        top_left.x,
        top_left.y,
        viewport.logical_size(width),
        viewport.logical_size(height),
        Color::from_rgba(36, 44, 56, 240),
    );
    draw_rectangle_lines(
        top_left.x,
        top_left.y,
        viewport.logical_size(width),
        viewport.logical_size(height),
        viewport.logical_size(2.0),
        Color::from_rgba(96, 208, 232, 200),
    );
    let font_size = viewport.logical_size(18.0);
    let measurement = measure_text(label, None, font_size as u16, 1.0);
    let center_screen = viewport.world_to_screen(center);
    draw_text(
        label,
        center_screen.x - measurement.width * 0.5,
        center_screen.y + measurement.height * 0.35,
        font_size,
        WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_maps_full_hd_without_letterboxing() {
        let viewport = Viewport::for_size(1920.0, 1080.0);
        assert_eq!(viewport.scale, 1.5);
        assert_eq!(viewport.left, 0.0);
        assert_eq!(viewport.top, 0.0);
        assert_eq!(
            viewport.world_to_screen(WorldVec2::new(ARENA_WIDTH, ARENA_HEIGHT)),
            vec2(1920.0, 1080.0)
        );
    }

    #[test]
    fn viewport_letterboxes_and_round_trips_mouse_coordinates() {
        let viewport = Viewport::for_size(1000.0, 800.0);
        assert_eq!(viewport.left, 0.0);
        assert!(viewport.top > 0.0);
        let world_point = WorldVec2::new(314.0, 271.0);
        let screen_point = viewport.world_to_screen(world_point);
        let restored = viewport.screen_to_world(screen_point);
        assert!((restored.x - world_point.x).abs() < 0.001);
        assert!((restored.y - world_point.y).abs() < 0.001);
    }

    #[test]
    fn viewport_rejects_both_letterbox_orientations_and_exclusive_edges() {
        for (width, height) in [(1000.0, 800.0), (2000.0, 720.0)] {
            let viewport = Viewport::for_size(width, height);
            assert!(
                viewport
                    .arena_point(viewport.world_to_screen(WorldVec2::new(0.0, 0.0)))
                    .is_some()
            );
            for outside in [
                WorldVec2::new(-1.0, 100.0),
                WorldVec2::new(100.0, -1.0),
                WorldVec2::new(ARENA_WIDTH + 1.0, 100.0),
                WorldVec2::new(100.0, ARENA_HEIGHT + 1.0),
            ] {
                assert!(
                    viewport
                        .arena_point(viewport.world_to_screen(outside))
                        .is_none()
                );
            }
        }
        let viewport = Viewport::for_size(1280.0, 720.0);
        assert!(viewport.arena_point(vec2(1280.0, 100.0)).is_none());
        assert!(viewport.arena_point(vec2(100.0, 720.0)).is_none());
    }

    #[test]
    fn fixed_step_stops_at_round_result_even_with_remaining_catch_up_budget() {
        let accumulated = LOGICAL_STEP_SECONDS * 5.0;
        assert!(can_step_combat(true, false, accumulated, 0));
        assert!(!can_step_combat(true, true, accumulated, 1));
        assert!(!can_step_combat(false, false, accumulated, 0));
        assert!(!can_step_combat(
            true,
            false,
            accumulated,
            MAX_CATCH_UP_STEPS
        ));
        assert!(!can_step_combat(true, false, 0.0, 0));
    }

    #[test]
    fn result_round_number_remains_stable_until_round_reset() {
        let mut simulation = Simulation::new(
            SimulationConfig {
                spawn_positions: [WorldVec2::new(640.0, 620.0), WorldVec2::new(640.0, 120.0)],
                ..SimulationConfig::default()
            },
            MATCH_SEED,
        );
        let held = PlayerInput {
            longbow: true,
            aim_angle: Some(-std::f32::consts::FRAC_PI_2),
            ..PlayerInput::empty()
        };
        for round in 1..=3 {
            assert_eq!(displayed_round(&simulation.snapshot()), round);
            for _ in 0..dual_sim::LONGBOW_CHARGE_FRAMES {
                simulation.step([held, PlayerInput::empty()]);
            }
            simulation.step([PlayerInput::empty(); 2]);
            for _ in 0..20 {
                if simulation.round_result().is_some() {
                    break;
                }
                simulation.step([PlayerInput::empty(); 2]);
            }
            assert_eq!(simulation.round_result().unwrap().round_number(), round);
            assert_eq!(displayed_round(&simulation.snapshot()), round);
            assert!(!can_step_combat(true, true, LOGICAL_STEP_SECONDS * 4.0, 1));
            if round < 3 {
                simulation.reset_round();
            }
        }
        assert!(simulation.score().is_complete());
        simulation.reset_match();
        assert_eq!(displayed_round(&simulation.snapshot()), 1);
    }

    #[test]
    fn scoreboard_labels_follow_input_ownership() {
        assert_eq!(player_labels(GameMode::Demo), ("AI 1", "AI 2"));
        assert_eq!(player_labels(GameMode::VersusAi), ("YOU", "RIVAL"));
        assert_eq!(
            player_labels(GameMode::LocalTwoPlayer),
            ("PLAYER 1", "PLAYER 2")
        );
    }

    #[test]
    fn focus_loss_pauses_active_local_modes_but_not_demo_playback() {
        assert!(!should_pause_on_focus_loss(GameMode::Demo));
        assert!(should_pause_on_focus_loss(GameMode::VersusAi));
        assert!(should_pause_on_focus_loss(GameMode::LocalTwoPlayer));
    }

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

    #[test]
    fn settings_buttons_use_centered_world_space_hit_boxes() {
        let minus = WorldVec2::new(500.0, 380.0);
        assert!(point_in_button(minus, minus, 116.0, 48.0));
        assert!(point_in_button(
            WorldVec2::new(558.0, 404.0),
            minus,
            116.0,
            48.0
        ));
        assert!(!point_in_button(
            WorldVec2::new(558.1, 404.0),
            minus,
            116.0,
            48.0
        ));
        assert!(!point_in_button(
            WorldVec2::new(640.0, 380.0),
            minus,
            116.0,
            48.0
        ));
    }
}
