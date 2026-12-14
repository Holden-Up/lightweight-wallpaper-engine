//! Mouse input for clickable widgets. The wallpaper sits behind the desktop
//! icons, so Windows never sends it clicks; instead we read raw mouse input,
//! and only while the desktop itself is the active window (so there's no cost
//! while you use apps). A click acts when it lands on empty desktop: not on a
//! desktop icon, not on another window.

use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, UIA_ListItemControlTypeId};
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use lwe_common::sys::{SURFACE_CLASS_NAME, class_name};

pub enum MouseEvent {
    Move,
    LeftDown,
    LeftUp,
}

/// Classes that make up the desktop (icons layer, wallpaper hosts, our surfaces).
const DESKTOP_CLASSES: [&str; 5] = ["SysListView32", "SHELLDLL_DefView", "WorkerW", "Progman", SURFACE_CLASS_NAME];

/// True if the user is "on the desktop": it has focus.
pub fn desktop_is_foreground() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    !fg.is_invalid() && ["Progman", "WorkerW"].contains(&class_name(fg).as_str())
}

pub struct Input {
    registered: bool,
    uia: Option<IUIAutomation>,
}

impl Input {
    pub fn new() -> Self {
        Self { registered: false, uia: None }
    }

    /// Listen to the mouse only while `want` (desktop focused and something clickable exists).
    pub fn set_listening(&mut self, hwnd: HWND, want: bool) {
        if want == self.registered {
            return;
        }
        let device = RAWINPUTDEVICE {
            usUsagePage: 0x01, // generic desktop
            usUsage: 0x02,     // mouse
            dwFlags: if want { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if want { hwnd } else { HWND::default() },
        };
        match unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
            Ok(()) => self.registered = want,
            Err(e) => crate::log!("raw input: {e}"),
        }
    }

    /// Decode a WM_INPUT message into what we care about.
    pub fn read(lparam: LPARAM) -> Option<MouseEvent> {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let got = unsafe { GetRawInputData(HRAWINPUT(lparam.0 as *mut _), RID_INPUT, Some(&mut raw as *mut _ as *mut _), &mut size, size_of::<RAWINPUTHEADER>() as u32) };
        if got == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return None;
        }
        let flags = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags } as u32;
        Some(if flags & RI_MOUSE_LEFT_BUTTON_UP != 0 {
            MouseEvent::LeftUp
        } else if flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0 {
            MouseEvent::LeftDown
        } else {
            MouseEvent::Move
        })
    }

    pub fn cursor() -> POINT {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        p
    }

    /// The point shows the desktop (no other window over it). Cheap: used for hover.
    pub fn on_desktop(p: POINT) -> bool {
        DESKTOP_CLASSES.contains(&class_name(unsafe { WindowFromPoint(p) }).as_str())
    }

    /// The point is on bare desktop: no other window and no desktop icon there.
    pub fn on_bare_desktop(&mut self, p: POINT) -> bool {
        Self::on_desktop(p) && !self.icon_at(p)
    }

    /// Is a desktop icon under the point? Asked via UI Automation, only at click
    /// time. (A cross-process call: if Explorer were hung this would wait for
    /// UIA's timeout, but clicks on a hung desktop can't do anything anyway.)
    fn icon_at(&mut self, p: POINT) -> bool {
        if self.uia.is_none() {
            self.uia = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
        }
        let Some(uia) = &self.uia else { return false };
        unsafe { uia.ElementFromPoint(p).and_then(|e| e.CurrentControlType()) }.is_ok_and(|t| t == UIA_ListItemControlTypeId)
    }
}
