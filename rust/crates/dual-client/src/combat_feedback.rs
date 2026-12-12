//! Presentation clocks and confirmed lethal geometry. Never advances rules time.
use crate::match_flow::GameMode;
use crate::viewport::Viewport;
use dual_protocol::WinnerSide;
use dual_sim::{FPS, FrameSnapshot, LethalHitSnapshot, Side, SimEvent, TacticalEventKind, Vec2};
use macroquad::prelude::*;

const LETHAL_FREEZE: f32 = 12.0 / FPS as f32;
const RESULT_TRAIL: f32 = 18.0 / FPS as f32;
const INTERCEPT_STOP: f32 = 4.0 / FPS as f32;
const DISRUPT_STOP: f32 = 3.0 / FPS as f32;
const TIME_EPSILON: f32 = 0.000_001;

#[derive(Default)]
pub(super) struct CombatFeedback {
    stop_remaining: f32,
    lethal_elapsed: Option<f32>,
}

impl CombatFeedback {
    /// Consume exactly one newly completed rules tick; lethal takes priority.
    pub(super) fn record(&mut self, snapshot: &FrameSnapshot) {
        if snapshot.round_result.is_some() && snapshot.lethal_hits.iter().any(Option::is_some) {
            self.stop_remaining = 0.0;
            self.lethal_elapsed.get_or_insert(0.0);
            return;
        }
        let stop = snapshot.events.iter().fold(0.0_f32, |stop, event| {
            stop.max(match event {
                SimEvent::ArrowIntercepted { .. } => INTERCEPT_STOP,
                SimEvent::Tactical(event) if event.kind == TacticalEventKind::Disrupt => {
                    DISRUPT_STOP
                }
                _ => 0.0,
            })
        });
        self.stop_remaining = self.stop_remaining.max(stop);
    }

    pub(super) fn hit_stopped(&self) -> bool {
        self.stop_remaining > TIME_EPSILON
    }

    pub(super) fn lethal_freezing(&self) -> bool {
        self.lethal_elapsed
            .is_some_and(|elapsed| elapsed + TIME_EPSILON < LETHAL_FREEZE)
    }

    pub(super) fn result_visible(&self, has_result: bool) -> bool {
        has_result && !self.lethal_freezing()
    }

    /// Tick once per render frame, except the triggering frame and while overlays freeze time.
    pub(super) fn advance(&mut self, seconds: f32, frozen: bool) {
        if frozen {
            return;
        }
        let delta = seconds.clamp(0.0, 0.25);
        self.stop_remaining = (self.stop_remaining - delta).max(0.0);
        if let Some(elapsed) = &mut self.lethal_elapsed {
            *elapsed = (*elapsed + delta).min(LETHAL_FREEZE + RESULT_TRAIL);
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn trail_style(&self) -> Option<(f32, f32)> {
        let elapsed = self.lethal_elapsed?;
        if elapsed < LETHAL_FREEZE {
            Some((1.0, (elapsed / LETHAL_FREEZE).clamp(0.0, 1.0)))
        } else {
            let alpha = (1.0 - (elapsed - LETHAL_FREEZE) / RESULT_TRAIL).clamp(0.0, 1.0);
            (alpha > TIME_EPSILON).then_some((alpha, 1.0))
        }
    }

    pub(super) fn draw_trails(&self, snapshot: &FrameSnapshot, viewport: Viewport) {
        if let Some((alpha, progress)) = self.trail_style() {
            for hit in snapshot.lethal_hits.iter().flatten() {
                draw_trail(*hit, viewport, alpha, progress);
            }
        }
    }
}

/// Score was already committed by the simulation; reveal it only on the result page.
pub(super) fn visible_wins(snapshot: &FrameSnapshot, result_visible: bool) -> (u8, u8) {
    let mut one = snapshot.score.player_one_wins;
    let mut two = snapshot.score.player_two_wins;
    if !result_visible && let Some(result) = snapshot.round_result {
        match result.winner() {
            WinnerSide::SideOne => one = one.saturating_sub(1),
            WinnerSide::SideTwo => two = two.saturating_sub(1),
        }
    }
    (one, two)
}

/// Only a confirmed FINISH event for the winning attacker earns that label.
pub(super) fn lethal_label(snapshot: &FrameSnapshot, mode: GameMode) -> Option<String> {
    let result = snapshot.round_result?;
    let winner = match result.winner() {
        WinnerSide::SideOne => Side::One,
        WinnerSide::SideTwo => Side::Two,
    };
    snapshot.lethal_hits[winner.index()]?;
    let finish = snapshot.events.iter().any(|event| {
        matches!(event, SimEvent::Tactical(event)
            if event.kind == TacticalEventKind::Finish && event.attacker == Some(winner))
    });
    let name = match (mode, winner) {
        (GameMode::Demo, Side::One) => "AI 1",
        (GameMode::Demo, Side::Two) => "AI 2",
        (GameMode::VersusAi, Side::One) => "YOU",
        (GameMode::VersusAi, Side::Two) => "RIVAL",
        (GameMode::LocalTwoPlayer, Side::One) => "P1",
        (GameMode::LocalTwoPlayer, Side::Two) => "P2",
    };
    Some(format!(
        "{name}: {}",
        if finish { "FINISH" } else { "LETHAL HIT" }
    ))
}

fn draw_trail(hit: LethalHitSnapshot, viewport: Viewport, alpha: f32, progress: f32) {
    let launch = viewport.world_to_screen(hit.launch_position);
    let impact = viewport.world_to_screen(hit.impact_position);
    let color = Color::new(0.90, 0.22, 0.22, alpha * 0.9);
    draw_line(
        launch.x,
        launch.y,
        impact.x,
        impact.y,
        viewport.logical_size(12.0),
        Color::new(0.90, 0.22, 0.22, alpha * 0.19),
    );
    draw_line(
        launch.x,
        launch.y,
        impact.x,
        impact.y,
        viewport.logical_size(4.0),
        color,
    );
    let target = viewport.world_to_screen(hit.target_position);
    let size = viewport.logical_size(dual_sim::PLAYER_BODY_SIZE);
    let body = if hit.target == Side::One { 0.95 } else { 0.08 };
    draw_rectangle(
        target.x - size * 0.5,
        target.y - size * 0.5,
        size,
        size,
        Color::new(body, body, body, alpha * 0.82),
    );
    draw_rectangle_lines(
        target.x - size * 0.5,
        target.y - size * 0.5,
        size,
        size,
        viewport.logical_size(2.0),
        Color::new(1.0 - body, 1.0 - body, 1.0 - body, alpha * 0.88),
    );
    let half = (72.0 + 32.0 * progress) * 0.5;
    let segment = half * 0.36;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = hit.impact_position.plus(Vec2::new(sx * half, sy * half));
        let p = viewport.world_to_screen(corner);
        let horizontal = viewport.world_to_screen(corner.minus(Vec2::new(sx * segment, 0.0)));
        let vertical = viewport.world_to_screen(corner.minus(Vec2::new(0.0, sy * segment)));
        let width = viewport.logical_size(3.0);
        draw_line(p.x, p.y, horizontal.x, horizontal.y, width, color);
        draw_line(p.x, p.y, vertical.x, vertical.y, width, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dual_sim::{PlayerInput, Simulation, SimulationConfig, TacticalEvent};

    fn terminal() -> FrameSnapshot {
        let mut simulation = Simulation::new(SimulationConfig::default(), 42);
        let held = PlayerInput {
            longbow: true,
            ..PlayerInput::empty()
        };
        for _ in 0..dual_sim::LONGBOW_CHARGE_FRAMES {
            simulation.step([held, PlayerInput::empty()]);
        }
        for _ in 0..20 {
            simulation.step([PlayerInput::empty(); 2]);
            if simulation.round_result().is_some() {
                break;
            }
        }
        let snapshot = simulation.snapshot();
        assert!(snapshot.round_result.is_some());
        snapshot
    }

    #[test]
    fn lethal_freeze_defers_score_then_fades_and_clears() {
        let snapshot = terminal();
        let mut feedback = CombatFeedback::default();
        feedback.record(&snapshot);
        assert!(feedback.lethal_freezing());
        assert_eq!(visible_wins(&snapshot, false), (0, 0));
        assert_eq!(feedback.trail_style(), Some((1.0, 0.0)));
        feedback.advance(0.25, true);
        assert!(feedback.lethal_freezing());
        for _ in 0..11 {
            feedback.advance(1.0 / FPS as f32, false);
        }
        assert!(!feedback.result_visible(true));
        feedback.advance(1.0 / FPS as f32, false);
        assert!(feedback.result_visible(true));
        assert_eq!(visible_wins(&snapshot, true), (1, 0));
        assert!(feedback.trail_style().is_some());
        for _ in 0..18 {
            feedback.advance(1.0 / FPS as f32, false);
        }
        assert!(feedback.trail_style().is_none());
        feedback.clear();
        assert!(!feedback.lethal_freezing());
        assert!(feedback.trail_style().is_none());
    }

    #[test]
    fn intercept_and_disrupt_use_longest_stop_and_never_stop_for_cover() {
        let simulation = Simulation::new(SimulationConfig::default(), 1);
        let mut snapshot = simulation.snapshot();
        let mut feedback = CombatFeedback::default();
        snapshot.events = vec![SimEvent::CoverImpact {
            position: Vec2::default(),
            normal: Vec2::default(),
        }];
        feedback.record(&snapshot);
        assert!(!feedback.hit_stopped());
        snapshot.events = vec![SimEvent::Tactical(TacticalEvent::for_side(
            Side::One,
            TacticalEventKind::Disrupt,
            1,
        ))];
        feedback.record(&snapshot);
        feedback.advance(2.0 / FPS as f32, false);
        assert!(feedback.hit_stopped());
        feedback.advance(1.0 / FPS as f32, false);
        assert!(!feedback.hit_stopped());
        snapshot.events.push(SimEvent::ArrowIntercepted {
            position: Vec2::default(),
        });
        feedback.record(&snapshot);
        feedback.advance(0.25, true);
        assert!(feedback.hit_stopped());
        for _ in 0..3 {
            feedback.advance(1.0 / FPS as f32, false);
        }
        assert!(feedback.hit_stopped());
        feedback.advance(1.0 / FPS as f32, false);
        assert!(!feedback.hit_stopped());
    }

    #[test]
    fn winner_label_requires_matching_confirmed_finish() {
        let mut snapshot = terminal();
        assert_eq!(
            lethal_label(&snapshot, GameMode::LocalTwoPlayer).as_deref(),
            Some("P1: LETHAL HIT")
        );
        snapshot
            .events
            .push(SimEvent::Tactical(TacticalEvent::for_side(
                Side::Two,
                TacticalEventKind::Finish,
                snapshot.frame,
            )));
        assert_eq!(
            lethal_label(&snapshot, GameMode::Demo).as_deref(),
            Some("AI 1: LETHAL HIT")
        );
        snapshot
            .events
            .push(SimEvent::Tactical(TacticalEvent::for_side(
                Side::One,
                TacticalEventKind::Finish,
                snapshot.frame,
            )));
        assert_eq!(
            lethal_label(&snapshot, GameMode::VersusAi).as_deref(),
            Some("YOU: FINISH")
        );
    }
}
