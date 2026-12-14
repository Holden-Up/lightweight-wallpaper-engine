//! Opening apps from the launcher widget on the monitor it sits on.
//! Windows is asked to open the app there (`SEE_MASK_HMONITOR`); since many
//! apps ignore that, the first new window that appears soon after is moved to
//! the right monitor if it opened elsewhere.

use lwe_common::geom::Rect;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_HMONITOR, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PWSTR, w};

/// How long after launching a new window is still considered "the app".
const WATCH_FOR: Duration = Duration::from_secs(15);

/// A launch whose window we may still need to move.
pub struct Pending {
    target_work: Rect,
    started: Instant,
    /// Expected executable name, when the target is a program.
    exe: Option<String>,
    /// Windows and processes that existed before the launch (never moved: the
    /// window to move must come from a process the launch started).
    existing: HashSet<isize>,
    existing_pids: HashSet<u32>,
}

fn top_level_windows() -> HashSet<isize> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe { (*(lparam.0 as *mut HashSet<isize>)).insert(hwnd.0 as isize) };
        TRUE
    }
    let mut set = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

/// Open `target` (program, shortcut, or `shell:AppsFolder\<id>`) on the monitor
/// whose work area is `work`.
pub fn launch(target: &str, work: Rect) -> Result<Pending, String> {
    let existing = top_level_windows();
    let existing_pids = lwe_common::sys::processes().into_iter().map(|p| p.pid).collect();
    let center = POINT { x: (work.left + work.right) / 2, y: (work.top + work.bottom) / 2 };
    let file = HSTRING::from(target);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_HMONITOR | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    info.Anonymous.hMonitor = windows::Win32::Foundation::HANDLE(unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) }.0);
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| format!("could not open {target}: {e}"))?;
    let exe = target
        .to_lowercase()
        .ends_with(".exe")
        .then(|| std::path::Path::new(target).file_name().map(|f| f.to_string_lossy().to_lowercase()))
        .flatten();
    Ok(Pending { target_work: work, started: Instant::now(), exe, existing, existing_pids })
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn process_exe(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(process);
        ok.then(|| {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.rsplit('\\').next().unwrap_or(&path).to_lowercase()
        })
    }
}

/// Whether `hwnd` looks like an app's main window (not a tooltip, splash...).
fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        IsWindowVisible(hwnd).as_bool()
            && GetAncestor(hwnd, GA_ROOT) == hwnd
            && !ex.contains(WS_EX_TOOLWINDOW)
            && (style.contains(WS_CAPTION) || ex.contains(WS_EX_APPWINDOW))
    }
}

fn monitor_work(hwnd: HWND) -> Option<Rect> {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() }.then(|| mi.rcWork.into())
}

/// Offset `r` from monitor work area `from` into `to`, keeping it inside `to`.
fn translate(r: RECT, from: Rect, to: Rect) -> RECT {
    let (w, h) = ((r.right - r.left).min(to.width()), (r.bottom - r.top).min(to.height()));
    let x = (r.left - from.left + to.left).clamp(to.left, to.right - w);
    let y = (r.top - from.top + to.top).clamp(to.top, to.bottom - h);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

impl Pending {
    pub fn expired(&self) -> bool {
        self.started.elapsed() > WATCH_FOR
    }

    /// A window was shown. Returns true once the launched app's window has been
    /// dealt with (moved, or already on the right monitor).
    pub fn window_shown(&self, hwnd: HWND) -> bool {
        if self.existing.contains(&(hwnd.0 as isize)) || !is_app_window(hwnd) {
            return false;
        }
        let pid = window_pid(hwnd);
        let ours = match &self.exe {
            Some(exe) => process_exe(pid).as_deref() == Some(exe.as_str()),
            // Unknown program (Start-menu app, shortcut): only a window from a
            // process that didn't exist before the click can be the app's.
            None => !self.existing_pids.contains(&pid),
        };
        if !ours {
            return false;
        }
        let Some(current) = monitor_work(hwnd) else { return false };
        if current == self.target_work {
            return true;
        }
        unsafe {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut wp).is_err() {
                return true;
            }
            // Workspace coordinates are relative to the work area, so translate
            // via the normal (restored) rectangle and re-apply the show state.
            let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || IsZoomed(hwnd).as_bool();
            if maximized {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let moved = translate(r, current, self.target_work);
            let _ = SetWindowPos(hwnd, None, moved.left, moved.top, moved.right - moved.left, moved.bottom - moved.top, SWP_NOZORDER | SWP_NOACTIVATE);
            if maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
        crate::log!("moved launched window to its monitor");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_keeps_offset_and_clamps() {
        let from = Rect::new(0, 0, 1920, 1040);
        let to = Rect::new(-1080, -836, 0, 1044);
        let r = translate(RECT { left: 100, top: 50, right: 900, bottom: 650 }, from, to);
        assert_eq!((r.left, r.top), (-980, -786));
        // A window wider than the target is shrunk to fit.
        let r = translate(RECT { left: 0, top: 0, right: 1900, bottom: 600 }, from, to);
        assert_eq!((r.left, r.right), (-1080, 0));
    }
}
