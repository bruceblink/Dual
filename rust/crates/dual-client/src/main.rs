use macroquad::prelude::*;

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
mod runtime;
mod settings;
mod viewport;
mod window_ui;

use audio_feedback::AudioFeedback;
use local_input::WindowInputEvents;
use runtime::{ClientRuntime, RuntimeFrame};
use viewport::Viewport;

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

/// Window adapter only: sample, advance runtime, render immutable view, present.
#[macroquad::main(window_conf)]
async fn main() {
    let audio = AudioFeedback::start();
    let mut runtime = ClientRuntime::default();
    let mut window_input = WindowInputEvents::default();
    let subscriber = macroquad::input::utils::register_input_subscriber();

    loop {
        let seconds = get_frame_time();
        let viewport = Viewport::from_window();
        window_input.begin_frame();
        macroquad::input::utils::repeat_all_miniquad_input(&mut window_input, subscriber);
        let focus_lost = window_input.take_lost_focus();
        let focused = window_input.focused();
        let input = window_input.frame(viewport);
        let command = if focused && !focus_lost {
            window_ui::command(runtime.ui_state(), &input)
        } else {
            None
        };
        runtime.advance(
            RuntimeFrame {
                seconds,
                focused,
                focus_lost,
                command,
                input,
            },
            &mut audio.as_ref(),
        );
        clear_background(Color::from_rgba(24, 28, 36, 255));
        let view = runtime.view();
        renderer::draw_snapshot(&view.snapshot, view.effects, viewport, view.hud);
        next_frame().await;
    }
}
