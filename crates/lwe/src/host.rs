//! Desktop integration: finding the window behind the desktop icons, placing
//! our windows there, and testing which monitors are covered by other windows.
//! (Monitor enumeration lives in `lwe_common::sys`.)

use lwe_common::geom::{Rect, union_covers};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ScreenToClient};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

/// Where our per-monitor windows get parented.
#[derive(Clone, Copy, Debug)]
pub enum DesktopHost {
    /// Pre-24H2: a top-level WorkerW sits behind the one holding the icons.
    Legacy { workerw: HWND },
    /// Windows 11 24H2+: WorkerW and SHELLDLL_DefView are both children of
    /// Progman. We go between them in z-order (icons above, wallpaper below).
    Raised { progman: HWND, defview: HWND },
}

impl DesktopHost {
    pub fn parent(&self) -> HWND {
        match *self {
            DesktopHost::Legacy { workerw } => workerw,
            DesktopHost::Raised { progman, .. } => progman,
        }
    }

    /// Place a child window correctly in z-order for this host.
    pub fn insert_after(&self) -> Option<HWND> {
        match *self {
            DesktopHost::Legacy { .. } => None,
            DesktopHost::Raised { defview, .. } => Some(defview),
        }
    }

    /// Repaint the host after we remove our windows, so no stale frame stays behind.
    pub fn repaint(&self) {
        unsafe {
            let _ = RedrawWindow(Some(self.parent()), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
        }
    }
}

/// Ask Explorer to create the wallpaper WorkerW and find where to attach.
pub fn find_desktop_host() -> Option<DesktopHost> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        // Undocumented message that makes Explorer spawn the WorkerW layer.
        let mut result = 0usize;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut result));

        // 24H2+ layout: WorkerW is a child of Progman.
        if FindWindowExW(Some(progman), None, w!("WorkerW"), None).is_ok()
            && let Ok(defview) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
                return Some(DesktopHost::Raised { progman, defview });
            }

        // Legacy layout: find the top-level window holding SHELLDLL_DefView;
        // the WorkerW right after it is the wallpaper layer.
        let mut workerw = HWND::default();
        let _ = EnumWindows(Some(find_workerw_proc), LPARAM(&mut workerw as *mut HWND as isize));
        if !workerw.is_invalid() {
            return Some(DesktopHost::Legacy { workerw });
        }
        None
    }
}

unsafe extern "system" fn find_workerw_proc(top: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None).is_ok()
            && let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), None) {
                *(lparam.0 as *mut HWND) = worker;
                return BOOL(0);
            }
        TRUE
    }
}


/// Convert a screen-space rect to the host parent's client coordinates.
pub fn screen_to_parent(parent: HWND, r: Rect) -> Rect {
    let mut pts = [
        windows::Win32::Foundation::POINT { x: r.left, y: r.top },
        windows::Win32::Foundation::POINT { x: r.right, y: r.bottom },
    ];
    unsafe {
        let _ = ScreenToClient(parent, &mut pts[0]);
        let _ = ScreenToClient(parent, &mut pts[1]);
    }
    Rect::new(pts[0].x, pts[0].y, pts[1].x, pts[1].y)
}

/// For each work area, whether the visible top-level windows together hide at
/// least `threshold` of it.
pub fn occluded_monitors(work_areas: &[Rect], threshold: f64) -> Vec<bool> {
    let mut windows: Vec<Rect> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(occluder_proc), LPARAM(&mut windows as *mut _ as isize));
    }
    work_areas.iter().map(|a| union_covers(&windows, a, threshold)).collect()
}

const IGNORED_CLASSES: [&str; 5] =
    ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", lwe_common::sys::CONTROLLER_CLASS_NAME];

/// Collects the screen rects of windows that actually hide the desktop.
unsafe extern "system" fn occluder_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let windows = &mut *(lparam.0 as *mut Vec<Rect>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return TRUE;
        }
        // Click-through overlays (e.g. GPU overlays) and tool windows don't hide anything.
        let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TRANSPARENT) || ex.contains(WS_EX_TOOLWINDOW) {
            return TRUE;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok() && cloaked != 0 {
            return TRUE;
        }
        let class = lwe_common::sys::class_name(hwnd);
        if IGNORED_CLASSES.contains(&class.as_str()) {
            return TRUE;
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32)
            .is_err()
        {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        windows.push(r.into());
        TRUE
    }
}
