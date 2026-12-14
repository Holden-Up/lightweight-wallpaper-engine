//! Windows helpers shared by the engine and the settings app: stable monitor
//! ids, time zones, installed fonts and the start-with-Windows registry value.

use crate::clock::ClockTime;
use crate::geom::Rect;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, LPARAM, RECT, SYSTEMTIME, TRUE};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

/// Window class of the engine's hidden controller window (also how the settings
/// app and `--quit` find a running engine).
pub const CONTROLLER_CLASS: windows::core::PCWSTR = w!("LWWallpaperController");
/// The same name as a Rust string (`w!` needs a literal, so it's spelled twice;
/// a test keeps them equal).
pub const CONTROLLER_CLASS_NAME: &str = "LWWallpaperController";
/// Window class of the engine's per-monitor wallpaper windows.
pub const SURFACE_CLASS_NAME: &str = "LWWallpaperSurface";
pub const ENGINE_EXE: &str = "lightweight-wallpaper.exe";
pub const SETTINGS_EXE: &str = "lwe-settings.exe";

/// The other LWE program, expected next to the running one.
pub fn sibling_exe(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.exists().then_some(path)
}

pub fn engine_running() -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(CONTROLLER_CLASS, None).is_ok() }
}

/// A window's class name.
pub fn class_name(hwnd: windows::Win32::Foundation::HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// A running process: (pid, parent pid, lowercased exe name).
#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

/// Snapshot of all running processes.
pub fn processes() -> Vec<ProcessInfo> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                out.push(ProcessInfo { pid: e.th32ProcessID, parent: e.th32ParentProcessID, exe: wstr(&e.szExeFile).to_lowercase() });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

/// The root of the process tree running `exe` (e.g. a browser's main process,
/// which owns the helper processes that actually play audio).
pub fn root_process(exe: &str) -> Option<u32> {
    let exe = exe.to_lowercase();
    let procs = processes();
    let same: Vec<&ProcessInfo> = procs.iter().filter(|p| p.exe == exe).collect();
    same.iter().find(|p| !same.iter().any(|q| q.pid == p.parent)).map(|p| p.pid)
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Rect::new(r.left, r.top, r.right, r.bottom)
    }
}

fn wstr(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

// ------------------------------------------------------------------ monitors

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorDesc {
    /// Stable hardware id (monitor device path); falls back to the GDI name.
    pub id: String,
    /// Friendly name from the monitor's EDID, e.g. "DELL U2720Q".
    pub name: String,
    /// GDI device name, e.g. `\\.\DISPLAY1` (changes when monitors are re-plugged).
    pub gdi_name: String,
    pub bounds: Rect,
    pub work: Rect,
    pub primary: bool,
}

/// Map GDI device names to (device path, friendly name) via the display-config API.
fn display_config_names() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    unsafe {
        // The topology can change between sizing and querying; retry a few times.
        let mut paths = Vec::new();
        for _ in 0..3 {
            let (mut np, mut nm) = (0u32, 0u32);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
                return out;
            }
            paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            match QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) {
                ERROR_SUCCESS => {
                    paths.truncate(np as usize);
                    break;
                }
                ERROR_INSUFFICIENT_BUFFER => paths.clear(),
                _ => return out,
            }
        }
        for p in &paths {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = p.sourceInfo.adapterId;
            source.header.id = p.sourceInfo.id;
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = p.targetInfo.adapterId;
            target.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) == 0 && DisplayConfigGetDeviceInfo(&mut target.header) == 0 {
                out.push((
                    wstr(&source.viewGdiDeviceName),
                    wstr(&target.monitorDevicePath),
                    wstr(&target.monitorFriendlyDeviceName),
                ));
            }
        }
    }
    out
}

pub fn monitors() -> Vec<MonitorDesc> {
    let mut list: Vec<MonitorDesc> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(monitor_proc), LPARAM(&mut list as *mut _ as isize));
    }
    let names = display_config_names();
    for (i, m) in list.iter_mut().enumerate() {
        if let Some((_, path, friendly)) = names.iter().find(|(gdi, ..)| *gdi == m.gdi_name) {
            if !path.is_empty() {
                m.id = path.clone();
            }
            if !friendly.is_empty() {
                m.name = friendly.clone();
            }
        }
        if m.name.is_empty() {
            m.name = format!("Display {}", i + 1);
        }
    }
    list
}

unsafe extern "system" fn monitor_proc(hmon: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lparam.0 as *mut Vec<MonitorDesc>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info.monitorInfo).as_bool() {
            let gdi = wstr(&info.szDevice);
            out.push(MonitorDesc {
                id: gdi.clone(),
                name: String::new(),
                gdi_name: gdi,
                bounds: info.monitorInfo.rcMonitor.into(),
                work: info.monitorInfo.rcWork.into(),
                primary: info.monitorInfo.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
            });
        }
        TRUE
    }
}

// ------------------------------------------------------------------ time

fn to_clock(t: SYSTEMTIME) -> ClockTime {
    ClockTime {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        weekday: t.wDayOfWeek,
        hour: t.wHour,
        minute: t.wMinute,
        second: t.wSecond,
        millis: t.wMilliseconds,
    }
}

pub fn local_now() -> ClockTime {
    to_clock(unsafe { GetLocalTime() })
}

/// A Windows time zone, resolved once and reused for every tick.
#[derive(Clone)]
pub struct TimeZone {
    /// Registry key name, e.g. "Tokyo Standard Time" (what the config stores).
    pub key: String,
    /// Display name, e.g. "(UTC+09:00) Osaka, Sapporo, Tokyo".
    pub display: String,
    info: DYNAMIC_TIME_ZONE_INFORMATION,
}

impl TimeZone {
    pub fn now(&self) -> ClockTime {
        unsafe {
            let utc = GetSystemTime();
            let mut local = SYSTEMTIME::default();
            match SystemTimeToTzSpecificLocalTimeEx(Some(&self.info), &utc, &mut local) {
                Ok(()) => to_clock(local),
                Err(_) => local_now(),
            }
        }
    }
}

fn tz_display_name(key: &str) -> String {
    let sub = HSTRING::from(format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{key}"));
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &sub, w!("Display"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
    };
    if r == ERROR_SUCCESS { wstr(&buf) } else { key.to_string() }
}

/// All time zones Windows knows, sorted by UTC offset as Windows lists them.
pub fn time_zones() -> Vec<TimeZone> {
    let mut out = Vec::new();
    for i in 0.. {
        let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { EnumDynamicTimeZoneInformation(i, &mut info) } != ERROR_SUCCESS.0 {
            break;
        }
        let key = wstr(&info.TimeZoneKeyName);
        out.push(TimeZone { display: tz_display_name(&key), key, info });
    }
    out
}

pub fn find_time_zone(key: &str) -> Option<TimeZone> {
    if key.is_empty() {
        return None;
    }
    time_zones().into_iter().find(|z| z.key.eq_ignore_ascii_case(key))
}

// ------------------------------------------------------------------ fonts

/// Installed font family names (localized to en-us where available), sorted.
pub fn font_families() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return out };
        let mut coll = None;
        if factory.GetSystemFontCollection(&mut coll, false).is_err() {
            return out;
        }
        let Some(coll) = coll else { return out };
        for i in 0..coll.GetFontFamilyCount() {
            let Ok(family) = coll.GetFontFamily(i) else { continue };
            let Ok(names) = family.GetFamilyNames() else { continue };
            let mut index = 0u32;
            let mut exists = BOOL(0);
            let _ = names.FindLocaleName(w!("en-us"), &mut index, &mut exists);
            if !exists.as_bool() {
                index = 0;
            }
            let Ok(len) = names.GetStringLength(index) else { continue };
            let mut buf = vec![0u16; len as usize + 1];
            if names.GetString(index, &mut buf).is_ok() {
                out.push(wstr(&buf));
            }
        }
    }
    out.sort_by_key(|s| s.to_lowercase());
    out.dedup();
    out
}

// ------------------------------------------------------------------ autostart

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("LightweightWallpaperEngine");

/// The command currently registered to start with Windows, if any.
pub fn autostart_command() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then(|| wstr(&buf))
}

/// Register (`Some(command)`) or remove (`None`) the start-with-Windows entry.
pub fn set_autostart(command: Option<&str>) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        // The Run key always exists for a user profile.
        let r = RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_SET_VALUE, &mut key);
        if r != ERROR_SUCCESS {
            return Err(format!("open Run key: {r:?}"));
        }
        let r = match command {
            Some(cmd) => {
                let wide: Vec<u16> = cmd.encode_utf16().chain(Some(0)).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                RegSetValueExW(key, RUN_VALUE, None, REG_SZ, Some(bytes))
            }
            None => match RegDeleteValueW(key, RUN_VALUE) {
                r if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                r => r,
            },
        };
        let _ = RegCloseKey(key);
        if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("write Run value: {r:?}")) }
    }
}

#[cfg(test)]
mod tests {
    //! These run against the real Windows machine (tests execute on Windows).
    use super::*;

    #[test]
    fn monitors_have_ids_and_names() {
        let ms = monitors();
        assert!(!ms.is_empty());
        for m in &ms {
            println!("{:?} {:?} {} {:?}", m.name, m.id, m.gdi_name, m.bounds);
            assert!(!m.id.is_empty() && !m.name.is_empty());
        }
        assert_eq!(ms.iter().filter(|m| m.primary).count(), 1);
    }

    #[test]
    fn time_zones_resolve() {
        let zones = time_zones();
        assert!(zones.len() > 50, "{}", zones.len());
        let tokyo = find_time_zone("tokyo standard time").expect("Tokyo zone");
        assert!(tokyo.display.contains("Tokyo"), "{}", tokyo.display);
        let t = tokyo.now();
        assert!(t.year >= 2024 && t.hour < 24);
        assert!(find_time_zone("Nowhere Standard Time").is_none());
    }

    #[test]
    fn fonts_listed() {
        let f = font_families();
        assert!(f.iter().any(|n| n == "Segoe UI"), "{} families", f.len());
    }

    #[test]
    fn process_list_includes_this_test() {
        let me = std::process::id();
        assert!(processes().iter().any(|p| p.pid == me));
        let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(root_process(&exe), Some(me));
    }

    #[test]
    fn controller_class_names_match() {
        assert_eq!(unsafe { CONTROLLER_CLASS.to_string() }.unwrap(), CONTROLLER_CLASS_NAME);
    }

    #[test]
    fn autostart_read_does_not_fail() {
        let _ = autostart_command(); // write path is exercised manually, not in tests
    }
}
