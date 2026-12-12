//! Read-only battle feedback derived from the rules snapshot and shared cover geometry.
use crate::viewport::Viewport;
use dual_sim::{
    ARENA_HEIGHT, ARENA_WIDTH, ArenaKind, DAMAGED_END_FEEDBACK_FRAMES, DAMAGED_FRAMES,
    LONGBOW_AUTO_AIM_RANGE, LONGBOW_CHARGE_FRAMES, LONGBOW_COMPONENT_RADIUS, PlayerPhase,
    PlayerSnapshot, Vec2,
};
use macroquad::prelude::*;

const PREVIEW_LENGTH: f32 = 800.0;
const CHARGE_RADIUS: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetLock {
    OutsideRange,
    Blocked,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct AimPreview {
    end: Vec2,
    lock: TargetLock,
}

fn aim_preview(player: PlayerSnapshot, opponent: PlayerSnapshot, arena: ArenaKind) -> AimPreview {
    let within_range = opponent.phase != PlayerPhase::Dead
        && opponent.position.minus(player.position).length_squared()
            <= LONGBOW_AUTO_AIM_RANGE.powi(2);
    let lock = if !within_range {
        TargetLock::OutsideRange
    } else if arena.has_clear_projectile_path(
        player.position,
        opponent.position,
        LONGBOW_COMPONENT_RADIUS,
    ) {
        TargetLock::Locked
    } else {
        TargetLock::Blocked
    };
    let direction = Vec2::from_angle(player.aim_angle);
    let end = arena_endpoint(player.position, direction);
    let end = arena
        .first_cover_impact(player.position, end, LONGBOW_COMPONENT_RADIUS)
        .map_or(end, |impact| impact.point);
    AimPreview { end, lock }
}

/// Limit the preview to the logical arena, even when the physical window is letterboxed.
fn arena_endpoint(origin: Vec2, direction: Vec2) -> Vec2 {
    let mut length = PREVIEW_LENGTH;
    for (position, axis, extent) in [
        (origin.x, direction.x, ARENA_WIDTH),
        (origin.y, direction.y, ARENA_HEIGHT),
    ] {
        let distance = if axis > f32::EPSILON {
            (extent - position) / axis
        } else if axis < -f32::EPSILON {
            -position / axis
        } else {
            continue;
        };
        length = length.min(distance.max(0.0));
    }
    origin.plus(direction.scale(length))
}

fn ring_arc(viewport: Viewport, center: Vec2, radius: f32, progress: f32, color: Color) {
    let segments = 64;
    let sweep = std::f32::consts::TAU * progress.clamp(0.0, 1.0);
    let mut last = viewport.world_to_screen(center.plus(Vec2::new(0.0, -radius)));
    for index in 1..=segments {
        let angle = -std::f32::consts::FRAC_PI_2 + sweep * index as f32 / segments as f32;
        let next = viewport.world_to_screen(center.plus(Vec2::from_angle(angle).scale(radius)));
        draw_line(
            last.x,
            last.y,
            next.x,
            next.y,
            viewport.logical_size(3.0),
            color,
        );
        last = next;
    }
}

pub(super) fn draw_feedback(
    player: PlayerSnapshot,
    opponent: PlayerSnapshot,
    arena: ArenaKind,
    opening: bool,
    viewport: Viewport,
) {
    let center = viewport.world_to_screen(player.position);
    if player.phase == PlayerPhase::LongbowCharge {
        let preview = aim_preview(player, opponent, arena);
        let endpoint = viewport.world_to_screen(preview.end);
        let progress = f32::from(player.longbow_charge_frames) / f32::from(LONGBOW_CHARGE_FRAMES);
        let color = if progress >= 1.0 {
            Color::from_rgba(240, 80, 72, 255)
        } else {
            Color::from_rgba(28, 32, 40, 220)
        };
        draw_line(
            center.x,
            center.y,
            endpoint.x,
            endpoint.y,
            viewport.logical_size(2.0),
            color,
        );
        ring_arc(viewport, player.position, CHARGE_RADIUS, progress, color);
        if opening {
            draw_circle_lines(
                center.x,
                center.y,
                viewport.logical_size(CHARGE_RADIUS + 4.0),
                viewport.logical_size(2.0),
                GOLD,
            );
        }
        if progress >= 1.0 {
            draw_circle_lines(
                center.x,
                center.y,
                viewport.logical_size(CHARGE_RADIUS + 7.0),
                viewport.logical_size(2.0),
                color,
            );
        }
        let target = viewport.world_to_screen(opponent.position);
        match preview.lock {
            TargetLock::Locked => draw_circle_lines(
                target.x,
                target.y,
                viewport.logical_size(24.0),
                viewport.logical_size(2.0),
                if opening {
                    GOLD
                } else {
                    Color::from_rgba(64, 224, 144, 255)
                },
            ),
            TargetLock::Blocked => {
                let gray = Color::from_rgba(160, 184, 192, 255);
                let r = viewport.logical_size(24.0);
                let arm = viewport.logical_size(8.0);
                let w = viewport.logical_size(2.0);
                draw_circle_lines(target.x, target.y, r, w, gray);
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    draw_line(
                        target.x + x * r,
                        target.y + y * r,
                        target.x + x * arm,
                        target.y + y * arm,
                        w,
                        gray,
                    );
                }
            }
            TargetLock::OutsideRange => {}
        }
    } else if player.phase == PlayerPhase::Damaged {
        ring_arc(
            viewport,
            player.position,
            32.0,
            f32::from(player.damage_remaining_frames) / f32::from(DAMAGED_FRAMES),
            Color::from_rgba(255, 198, 80, 255),
        );
    } else if player.damage_end_feedback_frames > 0 && player.phase != PlayerPhase::Dead {
        let alpha =
            f32::from(player.damage_end_feedback_frames) / f32::from(DAMAGED_END_FEEDBACK_FRAMES);
        draw_circle_lines(
            center.x,
            center.y,
            viewport.logical_size(32.0),
            viewport.logical_size(2.0),
            Color::new(0.85, 0.95, 1.0, alpha.clamp(0.0, 1.0)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dual_sim::{Simulation, SimulationConfig};

    fn players() -> [PlayerSnapshot; 2] {
        Simulation::new(SimulationConfig::default(), 1).players()
    }

    #[test]
    fn preview_stops_at_wall_surface_and_reports_blocked_lock() {
        let [mut player, opponent] = players();
        player.aim_angle = -std::f32::consts::FRAC_PI_2;
        let preview = aim_preview(player, opponent, ArenaKind::CentralCover);
        assert_eq!(preview.lock, TargetLock::Blocked);
        assert!((preview.end.x - 640.0).abs() < 0.001);
        assert!((preview.end.y - 400.0).abs() < 0.001);
    }

    #[test]
    fn open_arena_lock_and_boundary_clipping_use_snapshot_geometry() {
        let [mut player, mut opponent] = players();
        player.aim_angle = -std::f32::consts::FRAC_PI_2;
        let preview = aim_preview(player, opponent, ArenaKind::Open);
        assert_eq!(preview.lock, TargetLock::Locked);
        assert!(preview.end.y.abs() < 0.001);
        opponent.position.y -= 1.0;
        assert_eq!(
            aim_preview(player, opponent, ArenaKind::Open).lock,
            TargetLock::OutsideRange
        );
        opponent.position.y += 1.0;
        opponent.phase = PlayerPhase::Dead;
        assert_eq!(
            aim_preview(player, opponent, ArenaKind::Open).lock,
            TargetLock::OutsideRange
        );
    }

    #[test]
    fn manual_aim_can_point_away_from_a_blocked_target() {
        let [mut player, opponent] = players();
        player.aim_angle = 0.0;
        let preview = aim_preview(player, opponent, ArenaKind::CentralCover);
        assert_eq!(preview.lock, TargetLock::Blocked);
        assert_eq!(preview.end, Vec2::new(ARENA_WIDTH, player.position.y));
    }
}
