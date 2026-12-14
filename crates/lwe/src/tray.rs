//! Notification-area (tray) icon and its right-click menu.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::{PCWSTR, w};

pub const WM_APP_TRAY: u32 = WM_APP + 10;
const TRAY_ID: u32 = 1;

pub const CMD_TOGGLE_PAUSE: usize = 1;
pub const CMD_QUIT: usize = 2;
pub const CMD_SETTINGS: usize = 3;

fn data(hwnd: HWND, paused: bool) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: app_icon(),
        ..Default::default()
    };
    let tip = if paused { "Lightweight Wallpaper Engine (paused)" } else { "Lightweight Wallpaper Engine" };
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16()) {
        *dst = src;
    }
    nid
}

/// The embedded LWE icon (resource id 1) at the small-icon size for this DPI.
/// Loaded once and reused, so repeated tray updates don't leak icon handles.
fn app_icon() -> HICON {
    thread_local! { static ICON: std::cell::Cell<isize> = const { std::cell::Cell::new(0) }; }
    let cached = ICON.with(|c| c.get());
    if cached != 0 {
        return HICON(cached as *mut _);
    }
    let icon = load_icon();
    ICON.with(|c| c.set(icon.0 as isize));
    icon
}

fn load_icon() -> HICON {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        match LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
            Ok(h) => HICON(h.0),
            Err(_) => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        }
    }
}

/// Add the icon (also call again after Explorer restarts).
pub fn add(hwnd: HWND, paused: bool) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &data(hwnd, paused));
    }
}

/// Update the tooltip to reflect the pause state.
pub fn update(hwnd: HWND, paused: bool) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data(hwnd, paused));
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd, false));
    }
}

/// Show the menu at the cursor; returns the chosen command id (0 if dismissed).
pub fn show_menu(hwnd: HWND, paused: bool) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let pause_label = if paused { w!("Resume") } else { w!("Pause") };
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("Settings…"));
        let _ = SetMenuDefaultItem(menu, CMD_SETTINGS as u32, 0);
        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_PAUSE, pause_label);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Required so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    }
}
