//! Logical-to-window coordinate transform and common hit testing.
use dual_sim::{ARENA_HEIGHT, ARENA_WIDTH, Vec2 as WorldVec2};
use macroquad::prelude::*;

/// Maps the fixed 1280×720 rules world into a centered, aspect-preserving window.
#[derive(Clone, Copy)]
pub(super) struct Viewport {
    /// Window-space origin of the logical arena.
    pub(super) left: f32,
    /// Window-space top edge after aspect-ratio letterboxing.
    pub(super) top: f32,
    /// Uniform scale applied to world coordinates and drawing sizes.
    pub(super) scale: f32,
}

impl Viewport {
    /// Reads the current window dimensions and builds its logical-canvas transform.
    pub(super) fn from_window() -> Self {
        Self::for_size(screen_width(), screen_height())
    }

    /// Keeps the arena fully visible at any positive window size without stretching it.
    pub(super) fn for_size(width: f32, height: f32) -> Self {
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
    pub(super) fn world_to_screen(self, point: WorldVec2) -> macroquad::math::Vec2 {
        vec2(
            self.left + point.x * self.scale,
            self.top + point.y * self.scale,
        )
    }

    /// Converts mouse coordinates back into the simulation's fixed logical arena.
    pub(super) fn screen_to_world(self, point: macroquad::math::Vec2) -> WorldVec2 {
        WorldVec2::new(
            (point.x - self.left) / self.scale,
            (point.y - self.top) / self.scale,
        )
    }

    /// Rejects points in the letterbox, including the exclusive right/bottom edges.
    pub(super) fn arena_point(self, point: macroquad::math::Vec2) -> Option<WorldVec2> {
        let world = self.screen_to_world(point);
        ((0.0..ARENA_WIDTH).contains(&world.x) && (0.0..ARENA_HEIGHT).contains(&world.y))
            .then_some(world)
    }

    /// Scales one logical drawing dimension with the arena.
    pub(super) fn logical_size(self, size: f32) -> f32 {
        size * self.scale
    }
}

/// Checks a rules-world point against one centered menu button rectangle.
pub(super) fn point_in_button(
    point: WorldVec2,
    center: WorldVec2,
    width: f32,
    height: f32,
) -> bool {
    (center.x - width * 0.5..=center.x + width * 0.5).contains(&point.x)
        && (center.y - height * 0.5..=center.y + height * 0.5).contains(&point.y)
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
