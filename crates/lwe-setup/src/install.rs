//! The install and uninstall steps.

use crate::payload::Entry;
use crate::{APP_NAME, Options, VERSION, ask};
use lwe_common::sys::{self, CONTROLLER_CLASS, ENGINE_EXE, SETTINGS_EXE};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, w};

const UNINSTALL_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LightweightWallpaperEngine");
const SETUP_EXE: &str = "lwe-setup.exe";
const SHORTCUTS: [(&str, &str); 2] = [("Lightweight Wallpaper Engine.lnk", ENGINE_EXE), ("Lightweight Wallpaper Engine Settings.lnk", SETTINGS_EXE)];
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

pub fn default_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("Programs").join(APP_NAME))
}

fn start_menu_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Start Menu\Programs"))
}

fn reg_string(name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, UNINSTALL_KEY, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]))
}

pub fn installed_version() -> Option<String> {
    reg_string(w!("DisplayVersion"))
}

fn installed_dir() -> Option<PathBuf> {
    reg_string(w!("InstallLocation")).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Ask a running wallpaper to quit and wait for it (files can't be replaced while it runs).
fn stop_engine() -> bool {
    unsafe {
        let Ok(hwnd) = FindWindowW(CONTROLLER_CLASS, None) else { return false };
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        let start = Instant::now();
        while FindWindowW(CONTROLLER_CLASS, None).is_ok() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    // The window goes first; give the process a moment to exit.
    std::thread::sleep(Duration::from_millis(500));
    true
}

/// Run `op`, offering Retry while it fails (typically: a file is in use).
fn retrying<T>(opts: &Options, what: &str, mut op: impl FnMut() -> std::io::Result<T>) -> Result<T, String> {
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) => {
                let msg = format!("Couldn't {what}:\n{e}\n\nIf Lightweight Wallpaper Engine Settings is open, close it and click Retry.");
                if opts.silent || ask(opts, &msg, MB_RETRYCANCEL | MB_ICONWARNING) != IDRETRY {
                    return Err(format!("couldn't {what}: {e}"));
                }
            }
        }
    }
}

pub fn install(opts: &Options, dir: &Path, files: &[Entry]) -> Result<(), String> {
    stop_engine();
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    // Each bundled widget is replaced as a whole, so files removed from it in
    // this version don't linger (custom widgets live in %APPDATA%, not here).
    for name in widget_folders(files) {
        let old = dir.join("widgets").join(&name);
        if old.exists() {
            retrying(opts, "replace the bundled widgets", || std::fs::remove_dir_all(&old))?;
        }
    }
    for f in files {
        let path = dir.join(f.name.replace('/', "\\"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("couldn't create {}: {e}", parent.display()))?;
        }
        retrying(opts, &format!("write {}", path.display()), || std::fs::write(&path, &f.data))?;
    }
    // Keep a copy of this installer as the uninstaller.
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let setup = dir.join(SETUP_EXE);
    if !same_file(&me, &setup) {
        retrying(opts, "copy the uninstaller", || std::fs::copy(&me, &setup))?;
    }
    if let Err(e) = shortcuts(dir) {
        eprintln!("shortcuts: {e}"); // not fatal: the app works without them
    }
    register(dir, files).map_err(|e| format!("couldn't register the app with Windows: {e}"))?;
    // Hidden, and gone in half a second: saves memory in the first real window.
    launch(&dir.join(SETTINGS_EXE), &["--warm-up"]);
    Ok(())
}

/// The bundled widget folders in the payload (`widgets/<name>/...`).
fn widget_folders(files: &[Entry]) -> Vec<String> {
    let mut names: Vec<String> = files.iter().filter_map(|f| f.name.strip_prefix("widgets/")?.split('/').next().map(str::to_string)).collect();
    names.dedup();
    names
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn shortcuts(dir: &Path) -> windows::core::Result<()> {
    let Some(menu) = start_menu_dir() else { return Ok(()) };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        for (name, exe) in SHORTCUTS {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target = dir.join(exe);
            link.SetPath(&HSTRING::from(target.as_os_str()))?;
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
            let file: IPersistFile = link.cast()?;
            file.Save(&HSTRING::from(menu.join(name).as_os_str()), true)?;
        }
    }
    Ok(())
}

fn set_string(key: HKEY, name: &str, value: &str) -> Result<(), String> {
    let wide: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let r = unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(bytes)) };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("{name}: {r:?}")) }
}

fn set_dword(key: HKEY, name: &str, value: u32) -> Result<(), String> {
    let r = unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_DWORD, Some(&value.to_le_bytes())) };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(format!("{name}: {r:?}")) }
}

/// The "Installed apps" entry (per user, so no admin rights are needed).
fn register(dir: &Path, files: &[Entry]) -> Result<(), String> {
    let mut key = HKEY::default();
    let r = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, UNINSTALL_KEY, None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None) };
    if r != ERROR_SUCCESS {
        return Err(format!("{r:?}"));
    }
    let setup = dir.join(SETUP_EXE);
    let kb = (files.iter().map(|f| f.data.len()).sum::<usize>() / 1024) as u32;
    let result = (|| {
        set_string(key, "DisplayName", APP_NAME)?;
        set_string(key, "DisplayVersion", VERSION)?;
        set_string(key, "Publisher", "Lightweight Wallpaper Engine")?;
        set_string(key, "DisplayIcon", &dir.join(ENGINE_EXE).display().to_string())?;
        set_string(key, "InstallLocation", &dir.display().to_string())?;
        set_string(key, "UninstallString", &format!("\"{}\" --uninstall", setup.display()))?;
        set_string(key, "QuietUninstallString", &format!("\"{}\" --uninstall --silent", setup.display()))?;
        set_dword(key, "NoModify", 1)?;
        set_dword(key, "NoRepair", 1)?;
        set_dword(key, "EstimatedSize", kb)
    })();
    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}

pub fn launch(exe: &Path, args: &[&str]) {
    let _ = std::process::Command::new(exe).args(args).creation_flags(DETACHED_PROCESS).spawn();
}

pub fn uninstall(opts: &Options, files: &[Entry]) -> Result<(), String> {
    let dir = match &opts.dir {
        Some(d) => d.clone(),
        None => installed_dir().map_or_else(default_dir, Ok)?,
    };
    if ask(opts, &format!("Remove {APP_NAME} from this PC?"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let data = lwe_common::config::config_path().and_then(|p| p.parent().map(Path::to_path_buf));
    let purge = if opts.silent {
        opts.purge
    } else {
        let q = "Also delete your settings, profiles and custom widgets?\n\nChoose No to keep them for a later reinstall.";
        data.as_ref().is_some_and(|d| d.exists()) && ask(opts, q, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
    };

    stop_engine();
    // Start-with-Windows entry, if it points at this copy.
    if sys::autostart_command().is_some_and(|c| c.to_lowercase().contains(&dir.display().to_string().to_lowercase())) {
        let _ = sys::set_autostart(None);
    }
    if let Some(menu) = start_menu_dir() {
        for (name, _) in SHORTCUTS {
            let _ = std::fs::remove_file(menu.join(name));
        }
    }
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL_KEY);
    }
    // Only what was installed is removed (never a whole folder), so nothing
    // else that happens to be in the install folder is lost.
    for f in files {
        let path = dir.join(f.name.replace('/', "\\"));
        if path.exists() {
            retrying(opts, &format!("remove {}", path.display()), || std::fs::remove_file(&path))?;
        }
    }
    for name in widget_folders(files) {
        let _ = std::fs::remove_dir(dir.join("widgets").join(name)); // only if now empty
    }
    let _ = std::fs::remove_dir(dir.join("widgets"));
    if purge && let Some(d) = &data {
        let _ = std::fs::remove_dir_all(d);
    }

    // A running program can't delete itself: when the uninstaller is inside
    // the folder, a hidden shell removes the folder once this process exits.
    let me = std::env::current_exe().ok();
    if me.as_ref().is_some_and(|m| m.starts_with(&dir) || same_file(m, &dir.join(SETUP_EXE))) {
        let cmd = format!("ping 127.0.0.1 -n 3 > nul & del /f /q \"{}\" & rmdir \"{}\"", dir.join(SETUP_EXE).display(), dir.display());
        let _ = std::process::Command::new("cmd.exe").raw_arg("/c").raw_arg(&cmd).creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS).spawn();
    } else {
        let _ = std::fs::remove_file(dir.join(SETUP_EXE));
        let _ = std::fs::remove_dir(&dir);
    }
    if !opts.silent {
        let kept = if purge || data.is_none() { "" } else { "\n\nYour settings were kept." };
        ask(opts, &format!("{APP_NAME} was removed.{kept}"), MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}
