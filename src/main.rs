#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
mod audio;
mod chatgpt_auth;
mod config;
mod credentials;
mod engine;
#[path = "../web/src/gemini_grounding.rs"]
mod gemini_grounding;
mod history;
mod i18n;
mod instruction_profiles;
mod languages;
mod protocol;
mod rewrite;
mod screen_capture;

pub(crate) const MAIN_WINDOW_SIZE: [f32; 2] = [385.0, 360.0];
pub(crate) const MAIN_WINDOW_MIN: [f32; 2] = [320.0, 330.0];

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(eframe::egui::IconData {
                rgba: include_bytes!("../assets/icon.rgba").to_vec(),
                width: 64,
                height: 64,
            })
            .with_transparent(true)
            .with_maximize_button(false)
            .with_resizable(false)
            .with_inner_size(MAIN_WINDOW_SIZE)
            .with_min_inner_size(MAIN_WINDOW_MIN),
        ..Default::default()
    };
    eframe::run_native(
        "Speeching",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
