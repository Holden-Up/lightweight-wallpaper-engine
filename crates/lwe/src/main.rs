// Release builds have no console window; debug builds log to the console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod host;
mod input;
mod launch;
mod media;
mod render;
mod render_test;
mod res;
mod script_widget;
mod slideshow;
mod tray;
mod watcher;
mod widgets;

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { eprintln!("[lw] {}", format!($($t)*)) };
}

fn main() -> windows::core::Result<()> {
    app::run()
}
