//! Live reload: a thread blocked in `ReadDirectoryChangesW` (no CPU while idle)
//! that calls `notify` whenever a watched file changes: `config.toml`, or
//! anything in the custom widgets folder (`file_name` = None, with subfolders).

use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::core::HSTRING;

pub fn spawn(dir: PathBuf, file_name: Option<&'static str>, notify: impl Fn() + Send + 'static) {
    let _ = std::fs::create_dir_all(&dir);
    std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || unsafe {
            let handle = match CreateFileW(
                &HSTRING::from(dir.as_os_str()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            ) {
                Ok(h) => h,
                Err(e) => {
                    crate::log!("config watcher: cannot open {}: {e}", dir.display());
                    return;
                }
            };
            watch(handle, file_name, &notify);
            let _ = CloseHandle(handle);
        })
        .ok();
}

unsafe fn watch(handle: HANDLE, file_name: Option<&str>, notify: &dyn Fn()) {
    // DWORD-aligned buffer, as the API requires.
    let mut buf = vec![0u32; 2048];
    loop {
        let mut bytes = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 4) as u32,
                file_name.is_none(),
                FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE,
                Some(&mut bytes),
                None,
                None,
            )
        };
        if ok.is_err() {
            crate::log!("config watcher stopped: {ok:?}");
            return;
        }
        if bytes == 0 {
            // Buffer overflowed: we don't know what changed, so assume the config did.
            notify();
            continue;
        }
        if unsafe { names_changed(buf.as_ptr() as *const u8, bytes as usize) }.any(|n| file_name.is_none_or(|f| n.eq_ignore_ascii_case(f))) {
            notify();
        }
    }
}

/// Iterate the file names in a FILE_NOTIFY_INFORMATION chain.
unsafe fn names_changed(base: *const u8, len: usize) -> impl Iterator<Item = String> {
    let mut names = Vec::new();
    let mut offset = 0usize;
    while offset + size_of::<FILE_NOTIFY_INFORMATION>() <= len {
        let info = unsafe { &*(base.add(offset) as *const FILE_NOTIFY_INFORMATION) };
        let chars = info.FileNameLength as usize / 2;
        let name = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), chars) };
        names.push(String::from_utf16_lossy(name));
        if info.NextEntryOffset == 0 {
            break;
        }
        offset += info.NextEntryOffset as usize;
    }
    names.into_iter()
}
