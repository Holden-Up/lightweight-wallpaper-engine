//! `lwe-setup.exe`: installs Lightweight Wallpaper Engine for the current user
//! (no admin rights), and uninstalls it (`--uninstall`, which is what Windows'
//! "Installed apps" runs).
//!
//! Install: `%LOCALAPPDATA%\Programs\Lightweight Wallpaper Engine` gets both
//! programs, the example widgets and a copy of this installer (the
//! uninstaller). Start-menu shortcuts and an "Installed apps" entry are added,
//! then the wallpaper starts. Settings in `%APPDATA%\lightweight-wallpaper`
//! are never touched by an install or update.
//!
//! Options (mainly for scripted use and testing):
//! `--silent` (no questions; errors go to the exit code), `--dir <folder>`,
//! `--no-launch`, `--uninstall`, `--purge` (with `--uninstall --silent`: also
//! delete settings and custom widgets).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install;
mod payload;

use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

pub const APP_NAME: &str = "Lightweight Wallpaper Engine";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const TITLE: &str = "Lightweight Wallpaper Engine Setup";

static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));

pub struct Options {
    pub silent: bool,
    pub dir: Option<PathBuf>,
    pub launch: bool,
    pub uninstall: bool,
    pub purge: bool,
}

impl Options {
    fn parse() -> Options {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let has = |f: &str| args.iter().any(|a| a.eq_ignore_ascii_case(f));
        let dir = args.iter().position(|a| a.eq_ignore_ascii_case("--dir")).and_then(|i| args.get(i + 1)).map(PathBuf::from);
        Options { silent: has("--silent"), dir, launch: !has("--no-launch"), uninstall: has("--uninstall"), purge: has("--purge") }
    }
}

/// A message box (or, when silent, nothing). Returns the button pressed.
pub fn ask(opts: &Options, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    if opts.silent {
        return if style.0 & MB_YESNO.0 != 0 { IDYES } else { IDOK };
    }
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(TITLE), style | MB_SETFOREGROUND) }
}

fn fail(opts: &Options, msg: &str) -> ! {
    eprintln!("{msg}");
    ask(opts, msg, MB_OK | MB_ICONERROR);
    std::process::exit(1);
}

fn main() {
    let opts = Options::parse();
    let result = if opts.uninstall { payload::unpack(PAYLOAD).and_then(|files| install::uninstall(&opts, &files)) } else { run_install(&opts) };
    if let Err(e) = result {
        fail(&opts, &e);
    }
}

fn run_install(opts: &Options) -> Result<(), String> {
    let files = payload::unpack(PAYLOAD)?;
    if files.is_empty() {
        return Err("This installer was built without the program files. Build it with tools/package.".into());
    }
    let dir = opts.dir.clone().map_or_else(install::default_dir, Ok)?;
    let question = match install::installed_version() {
        Some(v) if v == VERSION => format!("Reinstall {APP_NAME} {VERSION}?"),
        Some(v) => format!("Update {APP_NAME} from {v} to {VERSION}?"),
        None => format!(
            "Install {APP_NAME} {VERSION}?\n\nIt installs for your user only (no admin rights needed) in:\n{}\n\n\
             You can remove it any time from Settings › Apps › Installed apps.",
            dir.display()
        ),
    };
    if ask(opts, &question, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    install::install(opts, &dir, &files)?;
    if opts.launch {
        install::launch(&dir.join(lwe_common::sys::ENGINE_EXE), &[]);
        let done = format!(
            "{APP_NAME} is installed and running.\n\nLook for the LWE icon in the taskbar's tray (click ^ if it's hidden). \
             Click it to open Settings.\n\nOpen Settings now?"
        );
        if !opts.silent && ask(opts, &done, MB_YESNO | MB_ICONINFORMATION) == IDYES {
            install::launch(&dir.join(lwe_common::sys::SETTINGS_EXE), &["--tab", "widgets"]);
        }
    }
    Ok(())
}
