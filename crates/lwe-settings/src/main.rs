//! LWE settings window. A separate process that only runs while open: it edits
//! `config.toml`, and the running engine live-reloads every save.

// No console window, in any build: this is a GUI app.
#![windows_subsystem = "windows"]

mod app;
mod backdrop;
mod custom;
mod preview;
mod profiles_tab;
mod snap;
mod tabs;
mod theme;
#[cfg(test)]
mod ui_test;
mod widget_props;
mod widgets_preview;

use eframe::egui;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::w;

pub const WINDOW_TITLE: &str = "Lightweight Wallpaper Engine – Settings";

/// If another settings window is open, bring it to the front and return true.
fn focus_existing_instance() -> bool {
    unsafe {
        // Held for the process lifetime; released by Windows on exit.
        let _mutex = CreateMutexW(None, true, w!("LWESettingsSingleInstance"));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if let Ok(hwnd) = FindWindowW(None, &windows::core::HSTRING::from(WINDOW_TITLE)) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }
}

fn main() -> eframe::Result<()> {
    if focus_existing_instance() {
        return Ok(());
    }
    // Shell APIs (installed apps, icons) need COM on this thread.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
    }
    let icon = egui::IconData {
        rgba: include_bytes!("../../../assets/lwe-64.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([820.0, 560.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(app::SettingsApp::new(&cc.egui_ctx)))),
    )
}
