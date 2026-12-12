//! Snapshot-only renderer. No reference to the mutable simulation or match session.
use crate::combat_feedback::CombatFeedback;
use crate::effects::VisualEffects;
use crate::match_flow::GameMode;
use crate::mode_menu::ModeMenu;
use crate::viewport::Viewport;
use crate::{aim_feedback, combat_feedback, hud, mode_menu};
use dual_sim::{
    ARENA_HEIGHT, ARENA_WIDTH, ArenaKind, FrameSnapshot, PLAYER_BODY_SIZE, PlayerPhase, Side,
    Vec2 as WorldVec2,
};
use macroquad::prelude::*;

/// Carries presentation-only state from the loop into the immutable-snapshot HUD.
pub(super) struct HudState<'a> {
    pub(super) mode_label: &'a str,
    pub(super) arena: ArenaKind,
    pub(super) game_mode: GameMode,
    pub(super) paused: bool,
    pub(super) settings_open: bool,
    pub(super) mode_menu: Option<ModeMenu>,
    pub(super) audio_volume_label: &'a str,
    pub(super) tactical_feedback: Option<hud::TacticalFeedbackDisplay>,
    pub(super) round_countdown: Option<u8>,
    pub(super) tactical_openings: [bool; 2],
    pub(super) combat_feedback: &'a CombatFeedback,
}

/// Renders a frame snapshot without changing simulation state.
pub(super) fn draw_snapshot(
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
    if hud.arena == ArenaKind::CentralCover {
        draw_cover(viewport);
    }
    if snapshot.round_result.is_none() {
        for player in snapshot.players {
            aim_feedback::draw_feedback(
                player,
                snapshot.players[player.side.opponent().index()],
                hud.arena,
                hud.tactical_openings[player.side.index()],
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
pub(super) fn draw_menu_button(
    viewport: Viewport,
    center: WorldVec2,
    width: f32,
    height: f32,
    label: &str,
) {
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
    use crate::match_flow::MATCH_SEED;
    use dual_sim::{PlayerInput, Simulation, SimulationConfig};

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
}
