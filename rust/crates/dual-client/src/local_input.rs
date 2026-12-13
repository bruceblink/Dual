//! Local input adapter; maps window events to the rules-layer PlayerInput contract.
use crate::match_flow::GameMode;
use crate::viewport::Viewport;
use dual_sim::{FrameSnapshot, PlayerInput, Side, Vec2 as WorldVec2};
use macroquad::prelude::*;
use std::collections::HashSet;

const MAX_PRESS_EDGE_RENDER_FRAMES: u8 = 8;

/// Retains one-frame weapon presses until the next fixed simulation tick.
#[derive(Default)]
struct PressEdges {
    player_one_shortbow: bool,
    player_one_age: u8,
    player_two_shortbow: bool,
    player_two_age: u8,
}

impl PressEdges {
    /// Queues render-frame edges. Intentional hit stop must not age a buffered shot.
    fn capture(&mut self, player_one: bool, player_two: bool, hit_stopped: bool) {
        Self::capture_one(
            &mut self.player_one_shortbow,
            &mut self.player_one_age,
            player_one,
            hit_stopped,
        );
        Self::capture_one(
            &mut self.player_two_shortbow,
            &mut self.player_two_age,
            player_two,
            hit_stopped,
        );
    }

    fn capture_one(pending: &mut bool, age: &mut u8, pressed: bool, hit_stopped: bool) {
        if pressed {
            *pending = true;
            *age = MAX_PRESS_EDGE_RENDER_FRAMES;
        } else if *pending && !hit_stopped {
            *age = age.saturating_sub(1);
            if *age == 0 {
                *pending = false;
            }
        }
    }

    /// Delivers a queued player-one shot once, then clears its pending edge.
    fn take_player_one_shortbow(&mut self) -> bool {
        let pressed = self.player_one_shortbow;
        self.player_one_shortbow = false;
        self.player_one_age = 0;
        pressed
    }

    /// Delivers the queued player-two shot once, then clears its pending edge.
    fn take_player_two_shortbow(&mut self) -> bool {
        let pressed = self.player_two_shortbow;
        self.player_two_shortbow = false;
        self.player_two_age = 0;
        pressed
    }

    /// Drops queued shots while paused or after changing/resetting a match.
    fn clear(&mut self) {
        self.player_one_shortbow = false;
        self.player_one_age = 0;
        self.player_two_shortbow = false;
        self.player_two_age = 0;
    }
}

/// Isolates held physical keys across inactive gameplay and focus transitions.
#[derive(Default)]
struct KeyboardCombatInput {
    blocked: HashSet<KeyCode>,
    down: HashSet<KeyCode>,
    enabled: bool,
}

impl KeyboardCombatInput {
    fn sample(&mut self, enabled: bool, mut down: HashSet<KeyCode>) {
        self.blocked.retain(|key| down.contains(key));
        if !enabled || !self.enabled {
            self.blocked.extend(down.iter().copied());
        }
        self.enabled = enabled;
        down.retain(|key| enabled && !self.blocked.contains(key));
        self.down = down;
    }

    fn is_down(&self, key: KeyCode) -> bool {
        self.down.contains(&key)
    }

    fn accepts_press(&self, key: KeyCode) -> bool {
        self.enabled && !self.blocked.contains(&key)
    }
}

/// Accepts mouse combat input only from the logical arena, not the letterbox.
#[derive(Default)]
struct PointerCombatInput {
    aim_target: Option<WorldVec2>,
    longbow_held: bool,
}

impl PointerCombatInput {
    /// A drag outside the arena releases the mouse button; re-entry requires a fresh press.
    fn sample(
        &mut self,
        point: Option<WorldVec2>,
        shortbow_pressed: bool,
        longbow_pressed: bool,
        longbow_down: bool,
    ) -> bool {
        let Some(point) = point else {
            self.release();
            return false;
        };
        self.aim_target = Some(point);
        self.longbow_held = longbow_down && (self.longbow_held || longbow_pressed);
        shortbow_pressed
    }

    fn release(&mut self) {
        self.longbow_held = false;
    }

    fn aim_angle(&self, origin: WorldVec2) -> Option<f32> {
        self.aim_target
            .map(|target| (target.y - origin.y).atan2(target.x - origin.x))
    }
}

/// Resolves the second player's four independent digital aim keys.
fn keyboard_aim_angle(up: bool, down: bool, left: bool, right: bool) -> Option<f32> {
    if !(up || down || left || right) {
        return None;
    }
    let horizontal = f32::from(right) - f32::from(left);
    let vertical = f32::from(down) - f32::from(up);
    Some(vertical.atan2(horizontal))
}

/// Samples movement, aim, and the already-latched shortbow edge for player one.
fn read_local_input(
    snapshot: &FrameSnapshot,
    pointer: &PointerCombatInput,
    keyboard: &KeyboardCombatInput,
    shortbow_pressed: bool,
) -> PlayerInput {
    let player = snapshot.players[Side::One.index()];
    PlayerInput {
        up: keyboard.is_down(KeyCode::W) || keyboard.is_down(KeyCode::Up),
        down: keyboard.is_down(KeyCode::S) || keyboard.is_down(KeyCode::Down),
        left: keyboard.is_down(KeyCode::A) || keyboard.is_down(KeyCode::Left),
        right: keyboard.is_down(KeyCode::D) || keyboard.is_down(KeyCode::Right),
        shortbow: shortbow_pressed,
        longbow: keyboard.is_down(KeyCode::X) || pointer.longbow_held,
        aim_angle: pointer.aim_angle(player.position),
        intercept_aim: false,
    }
}

/// Maps IJKL/B/V controls to the same input intent used by AI and network players.
fn read_local_opponent_input(
    keyboard: &KeyboardCombatInput,
    shortbow_pressed: bool,
) -> PlayerInput {
    PlayerInput {
        up: keyboard.is_down(KeyCode::I),
        down: keyboard.is_down(KeyCode::K),
        left: keyboard.is_down(KeyCode::J),
        right: keyboard.is_down(KeyCode::L),
        shortbow: shortbow_pressed,
        longbow: keyboard.is_down(KeyCode::V),
        aim_angle: keyboard_aim_angle(
            keyboard.is_down(KeyCode::T),
            keyboard.is_down(KeyCode::G),
            keyboard.is_down(KeyCode::F),
            keyboard.is_down(KeyCode::H),
        ),
        intercept_aim: false,
    }
}

/// Physical keyboard state derived from the ordered Miniquad event stream.
/// Repeat events cannot recreate a held key that was discarded by focus loss.
pub(super) struct WindowInputEvents {
    focused: bool,
    lost_focus: bool,
    held: HashSet<KeyCode>,
    pressed: HashSet<KeyCode>,
}

impl Default for WindowInputEvents {
    fn default() -> Self {
        Self {
            focused: true,
            lost_focus: false,
            held: HashSet::new(),
            pressed: HashSet::new(),
        }
    }
}

impl WindowInputEvents {
    pub(super) fn begin_frame(&mut self) {
        self.pressed.clear();
    }

    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    pub(super) fn take_lost_focus(&mut self) -> bool {
        std::mem::take(&mut self.lost_focus)
    }

    pub(super) fn frame(&self, viewport: Viewport) -> PhysicalFrame {
        let (x, y) = mouse_position();
        PhysicalFrame {
            held: self.held.clone(),
            pressed: self.pressed.clone(),
            aim: viewport.arena_point(vec2(x, y)),
            shortbow_pressed: is_mouse_button_pressed(MouseButton::Left),
            longbow_pressed: is_mouse_button_pressed(MouseButton::Right),
            longbow_down: is_mouse_button_down(MouseButton::Right),
        }
    }
}

impl macroquad::miniquad::EventHandler for WindowInputEvents {
    fn update(&mut self) {}
    fn draw(&mut self) {}

    fn key_down_event(&mut self, key: KeyCode, _: macroquad::miniquad::KeyMods, repeat: bool) {
        if self.focused && !repeat && self.held.insert(key) {
            self.pressed.insert(key);
        }
    }

    fn key_up_event(&mut self, key: KeyCode, _: macroquad::miniquad::KeyMods) {
        self.held.remove(&key);
    }

    fn window_minimized_event(&mut self) {
        self.focused = false;
        self.lost_focus = true;
        self.held.clear();
        self.pressed.clear();
    }

    fn window_restored_event(&mut self) {
        self.focused = true;
    }
}

#[derive(Default)]
pub(super) struct PhysicalFrame {
    held: HashSet<KeyCode>,
    pressed: HashSet<KeyCode>,
    aim: Option<WorldVec2>,
    shortbow_pressed: bool,
    longbow_pressed: bool,
    longbow_down: bool,
}

impl PhysicalFrame {
    pub(super) fn is_pressed(&self, key: KeyCode) -> bool {
        self.pressed.contains(&key)
    }

    pub(super) fn click_point(&self) -> Option<WorldVec2> {
        if self.shortbow_pressed {
            self.aim
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(super) fn test_input(keys: &[KeyCode], click: Option<WorldVec2>) -> Self {
        Self {
            held: keys.iter().copied().collect(),
            pressed: keys.iter().copied().collect(),
            aim: click,
            shortbow_pressed: click.is_some(),
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub(super) struct LocalInput {
    keyboard: KeyboardCombatInput,
    pointer: PointerCombatInput,
    edges: PressEdges,
}

impl LocalInput {
    pub(super) fn sample(
        &mut self,
        enabled: bool,
        mode: GameMode,
        hit_stopped: bool,
        frame: PhysicalFrame,
    ) {
        let enabled = enabled && mode != GameMode::Demo;
        self.keyboard.sample(enabled, frame.held);
        if !enabled {
            self.clear_actions();
            return;
        }
        let mouse_shot = self.pointer.sample(
            frame.aim,
            frame.shortbow_pressed,
            frame.longbow_pressed,
            frame.longbow_down,
        );
        self.edges.capture(
            mouse_shot
                || (self.keyboard.accepts_press(KeyCode::Z) && frame.pressed.contains(&KeyCode::Z)),
            mode == GameMode::LocalTwoPlayer
                && self.keyboard.accepts_press(KeyCode::B)
                && frame.pressed.contains(&KeyCode::B),
            hit_stopped,
        );
    }

    /// No window APIs are used at the fixed-step boundary; each edge is consumed once.
    pub(super) fn next_inputs(
        &mut self,
        snapshot: &FrameSnapshot,
        mode: GameMode,
    ) -> [PlayerInput; 2] {
        if !self.keyboard.enabled || mode == GameMode::Demo {
            return [PlayerInput::empty(); 2];
        }
        let one = read_local_input(
            snapshot,
            &self.pointer,
            &self.keyboard,
            self.edges.take_player_one_shortbow(),
        );
        let two = if mode == GameMode::LocalTwoPlayer {
            read_local_opponent_input(&self.keyboard, self.edges.take_player_two_shortbow())
        } else {
            PlayerInput::empty()
        };
        [one, two]
    }

    pub(super) fn clear_actions(&mut self) {
        self.edges.clear();
        self.pointer.release();
    }

    pub(super) fn reset_round(&mut self) {
        self.clear_actions();
        self.pointer = PointerCombatInput::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_rejects_letterbox_presses_and_retains_last_valid_aim() {
        let mut pointer = PointerCombatInput::default();
        let origin = WorldVec2::new(100.0, 100.0);
        assert!(!pointer.sample(None, true, true, true));
        assert!(!pointer.longbow_held);
        assert_eq!(pointer.aim_angle(origin), None);
        assert!(pointer.sample(Some(WorldVec2::new(200.0, 100.0)), true, false, false));
        assert_eq!(pointer.aim_angle(origin), Some(0.0));
        assert!(!pointer.sample(None, true, true, true));
        assert_eq!(pointer.aim_angle(origin), Some(0.0));
        assert!(!pointer.longbow_held);
    }

    #[test]
    fn pointer_releases_drag_and_requires_a_fresh_press_after_reentry_or_pause() {
        let mut pointer = PointerCombatInput::default();
        let point = Some(WorldVec2::new(200.0, 100.0));
        pointer.sample(point, false, true, true);
        assert!(pointer.longbow_held);
        pointer.sample(point, false, false, true);
        assert!(pointer.longbow_held);
        pointer.sample(None, false, false, true);
        assert!(!pointer.longbow_held);
        pointer.sample(point, false, false, true);
        assert!(!pointer.longbow_held);
        pointer.sample(point, false, true, true);
        assert!(pointer.longbow_held);
        pointer.release();
        pointer.sample(point, false, false, true);
        assert!(!pointer.longbow_held);
        pointer.sample(point, false, true, true);
        pointer.sample(point, false, false, false);
        assert!(!pointer.longbow_held);
    }

    #[test]
    fn second_player_digital_aim_supports_cardinal_and_diagonal_directions() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        assert_eq!(keyboard_aim_angle(false, false, false, false), None);
        assert_eq!(keyboard_aim_angle(false, false, false, true), Some(0.0));
        assert_eq!(
            keyboard_aim_angle(true, false, false, false),
            Some(-FRAC_PI_2)
        );
        assert_eq!(
            keyboard_aim_angle(false, true, false, false),
            Some(FRAC_PI_2)
        );
        assert_eq!(keyboard_aim_angle(false, false, true, false), Some(PI));
        assert_eq!(
            keyboard_aim_angle(true, false, false, true),
            Some(-FRAC_PI_4)
        );
    }

    #[test]
    fn held_keyboard_inputs_require_release_after_pause_and_countdown() {
        let mut input = KeyboardCombatInput::default();
        let held = HashSet::from([KeyCode::W, KeyCode::X, KeyCode::I, KeyCode::V]);
        input.sample(false, held.clone());
        input.sample(true, held.clone());
        for key in &held {
            assert!(!input.is_down(*key));
            assert!(!input.accepts_press(*key));
        }
        // Releasing one key rearms only that key; other keys remain isolated.
        input.sample(true, HashSet::from([KeyCode::X, KeyCode::I, KeyCode::V]));
        input.sample(true, held.clone());
        assert!(input.is_down(KeyCode::W));
        assert!(!input.is_down(KeyCode::X));
        input.sample(false, held.clone());
        input.sample(true, held);
        assert!(!input.is_down(KeyCode::W));
        input.sample(true, HashSet::new());
        input.sample(true, HashSet::from([KeyCode::X, KeyCode::V]));
        assert!(input.is_down(KeyCode::X));
        assert!(input.is_down(KeyCode::V));
    }

    #[test]
    fn keyboard_gate_does_not_deliver_shots_from_inactive_frames() {
        let mut input = KeyboardCombatInput::default();
        input.sample(false, HashSet::from([KeyCode::Z, KeyCode::B]));
        assert!(!input.accepts_press(KeyCode::Z));
        input.sample(true, HashSet::from([KeyCode::Z, KeyCode::B]));
        assert!(!input.accepts_press(KeyCode::Z));
        assert!(!input.accepts_press(KeyCode::B));
        input.sample(true, HashSet::new());
        assert!(input.accepts_press(KeyCode::Z));
        assert!(input.accepts_press(KeyCode::B));
    }

    #[test]
    fn queued_weapon_presses_survive_until_one_fixed_tick() {
        let mut edges = PressEdges::default();
        edges.capture(true, true, false);
        assert!(edges.take_player_one_shortbow());
        assert!(!edges.take_player_one_shortbow());
        assert!(edges.take_player_two_shortbow());
        assert!(!edges.take_player_two_shortbow());
    }

    #[test]
    fn clearing_pressed_edges_drops_paused_or_reset_shots() {
        let mut edges = PressEdges::default();
        edges.capture(true, true, false);
        edges.clear();
        assert!(!edges.take_player_one_shortbow());
        assert!(!edges.take_player_two_shortbow());
    }

    #[test]
    fn hit_stop_preserves_buffered_shots_without_replaying_them() {
        let mut edges = PressEdges::default();
        edges.capture(true, false, false);
        for _ in 0..32 {
            edges.capture(false, false, true);
        }
        edges.capture(false, true, true);
        for _ in 0..32 {
            edges.capture(false, false, true);
        }
        edges.capture(false, false, false);
        assert!(edges.take_player_one_shortbow());
        assert!(edges.take_player_two_shortbow());
        assert!(!edges.take_player_one_shortbow());
        assert!(!edges.take_player_two_shortbow());
    }

    #[test]
    fn queued_weapon_press_expires_after_a_stalled_fixed_step() {
        let mut edges = PressEdges::default();
        edges.capture(true, false, false);
        for _ in 0..MAX_PRESS_EDGE_RENDER_FRAMES {
            edges.capture(false, false, false);
        }
        assert!(!edges.take_player_one_shortbow());
    }

    #[test]
    fn window_focus_loss_is_reported_once_to_the_pause_loop() {
        let mut events = WindowInputEvents::default();
        macroquad::miniquad::EventHandler::window_minimized_event(&mut events);
        assert!(events.take_lost_focus());
        assert!(!events.take_lost_focus());
    }

    #[test]
    fn focus_loss_rejects_repeat_and_unfocused_keys_until_fresh_press() {
        use macroquad::miniquad::{EventHandler, KeyMods};
        let mut events = WindowInputEvents::default();
        let mods = KeyMods::default();
        events.key_down_event(KeyCode::W, mods, false);
        assert!(events.held.contains(&KeyCode::W));
        events.window_minimized_event();
        assert!(!events.focused());
        assert!(events.held.is_empty());
        assert!(events.pressed.is_empty());
        events.key_down_event(KeyCode::I, mods, false);
        assert!(events.held.is_empty());
        events.window_restored_event();
        events.begin_frame();
        events.key_down_event(KeyCode::W, mods, true);
        assert!(events.held.is_empty());
        assert!(events.pressed.is_empty());
        events.key_up_event(KeyCode::W, mods);
        events.key_down_event(KeyCode::W, mods, false);
        assert!(events.held.contains(&KeyCode::W));
        assert!(events.pressed.contains(&KeyCode::W));
        events.begin_frame();
        events.key_down_event(KeyCode::W, mods, true);
        assert!(events.held.contains(&KeyCode::W));
        assert!(events.pressed.is_empty());
    }

    #[test]
    fn simultaneous_local_inputs_are_isolated_and_shot_edges_are_consumed_once() {
        let simulation = dual_sim::Simulation::new(dual_sim::SimulationConfig::default(), 1);
        let snapshot = simulation.snapshot();
        let mode = GameMode::LocalTwoPlayer;
        let mut input = LocalInput::default();
        input.sample(true, mode, false, PhysicalFrame::default());
        input.sample(
            true,
            mode,
            false,
            PhysicalFrame {
                held: HashSet::from([
                    KeyCode::W,
                    KeyCode::L,
                    KeyCode::Z,
                    KeyCode::B,
                    KeyCode::X,
                    KeyCode::V,
                    KeyCode::T,
                    KeyCode::H,
                ]),
                pressed: HashSet::from([KeyCode::Z, KeyCode::B]),
                aim: Some(WorldVec2::new(640.0, 100.0)),
                ..PhysicalFrame::default()
            },
        );
        let [one, two] = input.next_inputs(&snapshot, mode);
        assert!(one.up && one.shortbow && one.longbow && !one.right);
        assert!(two.right && two.shortbow && two.longbow && !two.up);
        assert_eq!(two.aim_angle, Some(-std::f32::consts::FRAC_PI_4));
        let [one, two] = input.next_inputs(&snapshot, mode);
        assert!(!one.shortbow && !two.shortbow);
        assert!(one.up && two.right);
        input.sample(false, mode, false, PhysicalFrame::default());
        assert_eq!(
            input.next_inputs(&snapshot, mode),
            [PlayerInput::empty(); 2]
        );
    }

    #[test]
    fn ai_and_demo_never_receive_local_opponent_input() {
        let simulation = dual_sim::Simulation::new(dual_sim::SimulationConfig::default(), 1);
        let snapshot = simulation.snapshot();
        let mut input = LocalInput::default();
        input.sample(true, GameMode::VersusAi, false, PhysicalFrame::default());
        input.sample(
            true,
            GameMode::VersusAi,
            false,
            PhysicalFrame {
                held: HashSet::from([KeyCode::I, KeyCode::B, KeyCode::V]),
                pressed: HashSet::from([KeyCode::B]),
                ..PhysicalFrame::default()
            },
        );
        assert_eq!(
            input.next_inputs(&snapshot, GameMode::VersusAi)[1],
            PlayerInput::empty()
        );
        input.sample(true, GameMode::Demo, false, PhysicalFrame::default());
        assert_eq!(
            input.next_inputs(&snapshot, GameMode::Demo),
            [PlayerInput::empty(); 2]
        );
    }
}
