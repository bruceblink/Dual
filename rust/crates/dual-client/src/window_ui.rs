//! Translates a sampled physical frame into at most one UI command.
use crate::local_input::PhysicalFrame;
use crate::mode_menu;
use crate::runtime::{Command, Overlay, SettingsAction, UiState};
use crate::viewport::point_in_button;
use dual_sim::Vec2;
use macroquad::prelude::KeyCode;

fn settings_action_at(point: Option<Vec2>) -> Option<SettingsAction> {
    let point = point?;
    [
        (
            SettingsAction::DecreaseVolume,
            Vec2::new(500.0, 380.0),
            116.0,
            48.0,
        ),
        (
            SettingsAction::ToggleMute,
            Vec2::new(640.0, 380.0),
            180.0,
            48.0,
        ),
        (
            SettingsAction::IncreaseVolume,
            Vec2::new(780.0, 380.0),
            116.0,
            48.0,
        ),
        (SettingsAction::Close, Vec2::new(640.0, 500.0), 240.0, 48.0),
    ]
    .into_iter()
    .find_map(|(action, center, width, height)| {
        point_in_button(point, center, width, height).then_some(action)
    })
}

pub(super) fn command(state: UiState, input: &PhysicalFrame) -> Option<Command> {
    let pressed = |key| input.is_pressed(key);
    let click = input.click_point();
    match state.overlay {
        Overlay::Modes(menu) => menu
            .keyboard_action(pressed)
            .or_else(|| mode_menu::action_at(click))
            .map(Command::Mode),
        Overlay::Settings => {
            let action = if pressed(KeyCode::Escape) {
                Some(SettingsAction::Close)
            } else if pressed(KeyCode::Equal) || pressed(KeyCode::KpAdd) {
                Some(SettingsAction::IncreaseVolume)
            } else if pressed(KeyCode::Minus) || pressed(KeyCode::KpSubtract) {
                Some(SettingsAction::DecreaseVolume)
            } else if pressed(KeyCode::M) {
                Some(SettingsAction::ToggleMute)
            } else {
                settings_action_at(click)
            };
            action.map(Command::Settings)
        }
        Overlay::None => {
            if pressed(KeyCode::O)
                || click.is_some_and(|point| {
                    point_in_button(point, Vec2::new(1180.0, 44.0), 152.0, 40.0)
                })
            {
                Some(Command::OpenSettings)
            } else if pressed(KeyCode::Tab) || mode_menu::open_button_hit(click) {
                Some(Command::OpenModes)
            } else if pressed(KeyCode::P) {
                Some(Command::TogglePause)
            } else if !state.paused {
                let choice = mode_menu::shortcut_choice(pressed);
                let toggle_arena = pressed(KeyCode::C);
                if choice.is_some() || toggle_arena {
                    Some(Command::Configure {
                        choice,
                        toggle_arena,
                    })
                } else if pressed(KeyCode::R) {
                    Some(Command::RestartRound)
                } else {
                    None
                }
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_flow::{MatchSelection, ModeChoice};
    use crate::mode_menu::{MenuAction, ModeMenu};

    #[test]
    fn simultaneous_commands_route_to_one_modal_action() {
        let input = PhysicalFrame::test_input(&[KeyCode::Escape, KeyCode::R, KeyCode::M], None);
        let state = UiState {
            paused: false,
            overlay: Overlay::Settings,
        };
        assert_eq!(
            command(state, &input),
            Some(Command::Settings(SettingsAction::Close))
        );
        let state = UiState {
            paused: true,
            overlay: Overlay::Modes(ModeMenu::new(MatchSelection::default())),
        };
        assert_eq!(
            command(state, &input),
            Some(Command::Mode(MenuAction::Cancel))
        );
    }

    #[test]
    fn settings_click_and_shortcut_priorities_are_preserved() {
        let state = UiState {
            paused: false,
            overlay: Overlay::None,
        };
        let input =
            PhysicalFrame::test_input(&[KeyCode::Key4, KeyCode::C], Some(Vec2::new(1180.0, 44.0)));
        assert_eq!(command(state, &input), Some(Command::OpenSettings));
        let input = PhysicalFrame::test_input(&[KeyCode::Key4, KeyCode::C], None);
        assert_eq!(
            command(state, &input),
            Some(Command::Configure {
                choice: Some(ModeChoice::Local),
                toggle_arena: true
            })
        );
        let state = UiState {
            paused: true,
            overlay: Overlay::None,
        };
        assert_eq!(command(state, &input), None);
    }
}
