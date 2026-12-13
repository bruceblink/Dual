//! Transactional local mode selector: draft changes do not mutate the live match.
use crate::match_flow::{MatchSelection, ModeChoice};
use crate::renderer::draw_menu_button;
use crate::viewport::{Viewport, point_in_button};
use dual_sim::{ARENA_HEIGHT, ARENA_WIDTH, ArenaKind, Vec2};
use macroquad::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuAction {
    ChooseMode(ModeChoice),
    ChooseArena(ArenaKind),
    Start,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuOutcome {
    Editing,
    Start(MatchSelection),
    Cancel,
}

#[derive(Clone, Copy)]
pub(super) struct ModeMenu {
    draft: MatchSelection,
}

impl ModeMenu {
    pub(super) fn new(selection: MatchSelection) -> Self {
        Self { draft: selection }
    }

    pub(super) fn apply(&mut self, action: MenuAction) -> MenuOutcome {
        match action {
            MenuAction::ChooseMode(choice) => self.draft.choice = choice,
            MenuAction::ChooseArena(arena) => self.draft.arena = arena,
            MenuAction::Start => return MenuOutcome::Start(self.draft),
            MenuAction::Cancel => return MenuOutcome::Cancel,
        }
        MenuOutcome::Editing
    }

    pub(super) fn keyboard_action(&self, pressed: impl Fn(KeyCode) -> bool) -> Option<MenuAction> {
        if pressed(KeyCode::Escape) || pressed(KeyCode::Tab) {
            Some(MenuAction::Cancel)
        } else if pressed(KeyCode::Enter) {
            Some(MenuAction::Start)
        } else if let Some(choice) = shortcut_choice(&pressed) {
            Some(MenuAction::ChooseMode(choice))
        } else if pressed(KeyCode::C) {
            let mut draft = self.draft;
            draft.toggle_arena();
            Some(MenuAction::ChooseArena(draft.arena))
        } else {
            None
        }
    }
}

pub(super) fn shortcut_choice(pressed: impl Fn(KeyCode) -> bool) -> Option<ModeChoice> {
    [
        (KeyCode::Key1, ModeChoice::Basic),
        (KeyCode::Key2, ModeChoice::Standard),
        (KeyCode::Key3, ModeChoice::Advanced),
        (KeyCode::Key4, ModeChoice::Local),
        (KeyCode::M, ModeChoice::Demo),
    ]
    .into_iter()
    .find_map(|(key, choice)| pressed(key).then_some(choice))
}

#[derive(Clone, Copy)]
struct Button {
    center: Vec2,
    width: f32,
    height: f32,
    label: &'static str,
    action: MenuAction,
}

impl Button {
    const fn new(x: f32, y: f32, width: f32, label: &'static str, action: MenuAction) -> Self {
        Self {
            center: Vec2::new(x, y),
            width,
            height: 48.0,
            label,
            action,
        }
    }

    fn hit(self, point: Vec2) -> bool {
        point_in_button(point, self.center, self.width, self.height)
    }
}

const OPEN_CENTER: Vec2 = Vec2::new(1008.0, 44.0);
const OPEN_WIDTH: f32 = 152.0;
const OPEN_HEIGHT: f32 = 40.0;

const BUTTONS: [Button; 9] = [
    Button::new(
        400.0,
        240.0,
        220.0,
        "1  BASIC AI",
        MenuAction::ChooseMode(ModeChoice::Basic),
    ),
    Button::new(
        640.0,
        240.0,
        220.0,
        "2  STANDARD AI",
        MenuAction::ChooseMode(ModeChoice::Standard),
    ),
    Button::new(
        880.0,
        240.0,
        220.0,
        "3  ADVANCED AI",
        MenuAction::ChooseMode(ModeChoice::Advanced),
    ),
    Button::new(
        520.0,
        304.0,
        220.0,
        "4  LOCAL DUEL",
        MenuAction::ChooseMode(ModeChoice::Local),
    ),
    Button::new(
        760.0,
        304.0,
        220.0,
        "M  DEMO",
        MenuAction::ChooseMode(ModeChoice::Demo),
    ),
    Button::new(
        520.0,
        420.0,
        220.0,
        "OPEN",
        MenuAction::ChooseArena(ArenaKind::Open),
    ),
    Button::new(
        760.0,
        420.0,
        220.0,
        "CENTRAL COVER",
        MenuAction::ChooseArena(ArenaKind::CentralCover),
    ),
    Button::new(520.0, 548.0, 220.0, "START / ENTER", MenuAction::Start),
    Button::new(760.0, 548.0, 220.0, "BACK / ESC", MenuAction::Cancel),
];

pub(super) fn open_button_hit(point: Option<Vec2>) -> bool {
    point.is_some_and(|point| point_in_button(point, OPEN_CENTER, OPEN_WIDTH, OPEN_HEIGHT))
}

pub(super) fn action_at(point: Option<Vec2>) -> Option<MenuAction> {
    let point = point?;
    BUTTONS
        .into_iter()
        .find(|button| button.hit(point))
        .map(|button| button.action)
}

pub(super) fn draw_open_button(viewport: Viewport) {
    draw_menu_button(
        viewport,
        OPEN_CENTER,
        OPEN_WIDTH,
        OPEN_HEIGHT,
        "MODES / TAB",
    );
}

pub(super) fn draw_overlay(menu: ModeMenu, viewport: Viewport) {
    draw_rectangle(
        viewport.left,
        viewport.top,
        viewport.logical_size(ARENA_WIDTH),
        viewport.logical_size(ARENA_HEIGHT),
        Color::from_rgba(8, 12, 18, 255),
    );
    centered(viewport, 148.0, "LOCAL MATCH", 38.0, WHITE);
    centered(viewport, 190.0, "SELECT MODE", 20.0, WHITE);
    centered(viewport, 368.0, "SELECT ARENA", 20.0, WHITE);
    centered(
        viewport,
        487.0,
        "START replaces the current match. BACK keeps it.",
        18.0,
        LIGHTGRAY,
    );
    for button in BUTTONS {
        draw_menu_button(
            viewport,
            button.center,
            button.width,
            button.height,
            button.label,
        );
        let selected = match button.action {
            MenuAction::ChooseMode(choice) => choice == menu.draft.choice,
            MenuAction::ChooseArena(arena) => arena == menu.draft.arena,
            _ => false,
        };
        if selected {
            let top_left = viewport.world_to_screen(Vec2::new(
                button.center.x - button.width * 0.5,
                button.center.y - button.height * 0.5,
            ));
            draw_rectangle_lines(
                top_left.x,
                top_left.y,
                viewport.logical_size(button.width),
                viewport.logical_size(button.height),
                viewport.logical_size(4.0),
                GOLD,
            );
        }
    }
}

fn centered(viewport: Viewport, y: f32, label: &str, size: f32, color: Color) {
    let size = viewport.logical_size(size);
    let center = viewport.world_to_screen(Vec2::new(640.0, y));
    let measurement = measure_text(label, None, size as u16, 1.0);
    draw_text(
        label,
        center.x - measurement.width * 0.5,
        center.y,
        size,
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_flow::LocalMatch;

    #[test]
    fn draft_changes_and_cancel_do_not_replace_live_match() {
        let mut live = LocalMatch::new(MatchSelection::default());
        live.step(|_| [dual_sim::PlayerInput::empty(); 2]);
        let before = live.simulation().snapshot();
        let mut menu = ModeMenu::new(live.selection());
        assert_eq!(
            menu.apply(MenuAction::ChooseMode(ModeChoice::Local)),
            MenuOutcome::Editing
        );
        assert_eq!(
            menu.apply(MenuAction::ChooseArena(ArenaKind::CentralCover)),
            MenuOutcome::Editing
        );
        assert_eq!(menu.apply(MenuAction::Cancel), MenuOutcome::Cancel);
        assert_eq!(live.simulation().snapshot(), before);
        assert_eq!(live.selection(), MatchSelection::default());
    }

    #[test]
    fn confirmation_returns_draft_and_only_confirmation_starts_match() {
        let mut live = LocalMatch::new(MatchSelection::default());
        let mut menu = ModeMenu::new(live.selection());
        menu.apply(MenuAction::ChooseMode(ModeChoice::Advanced));
        menu.apply(MenuAction::ChooseArena(ArenaKind::CentralCover));
        let MenuOutcome::Start(selection) = menu.apply(MenuAction::Start) else {
            panic!("expected start")
        };
        live.start(selection);
        assert_eq!(
            live.selection(),
            MatchSelection {
                choice: ModeChoice::Advanced,
                arena: ArenaKind::CentralCover
            }
        );
        assert_eq!(live.simulation().frame(), 0);
    }

    #[test]
    fn button_hitboxes_do_not_overlap_and_ignore_letterbox() {
        for button in BUTTONS {
            assert_eq!(action_at(Some(button.center)), Some(button.action));
            assert_eq!(
                BUTTONS
                    .iter()
                    .filter(|other| other.hit(button.center))
                    .count(),
                1
            );
        }
        assert_eq!(action_at(None), None);
        assert_eq!(action_at(Some(Vec2::new(100.0, 100.0))), None);
        assert!(open_button_hit(Some(OPEN_CENTER)));
        assert!(!open_button_hit(Some(Vec2::new(1180.0, 44.0))));
        assert!(!open_button_hit(None));
    }
}
