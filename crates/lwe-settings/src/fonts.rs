//! Windows' own fonts for the settings window, without loading them: the
//! files are mapped, so only the parts actually drawn take up memory, and
//! Windows can share or drop those at any time. (The emoji font alone is
//! 12 MB, for a handful of icons.)

use eframe::egui::{self, FontFamily};
use egui::epaint::text::{FontData, FontInsert, FontPriority, InsertFontFamily};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, GetFileSizeEx, OPEN_EXISTING,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
};
use windows::core::HSTRING;

/// Use Windows' UI font, with its symbol fonts as fallbacks for icons like
/// ✓ ⚙ 🖼.
pub fn install(ctx: &egui::Context) {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = PathBuf::from(windir).join("Fonts");
    for (file, priority) in [
        ("segoeui.ttf", FontPriority::Highest),
        ("seguisym.ttf", FontPriority::Lowest),
        ("seguiemj.ttf", FontPriority::Lowest),
    ] {
        if let Ok(bytes) = map(&dir.join(file)) {
            let family = InsertFontFamily {
                family: FontFamily::Proportional,
                priority,
            };
            let data = FontData::from_static(bytes);
            ctx.add_font(FontInsert::new(file, data, vec![family]));
        }
    }
}

/// Map a file read-only for the rest of the process's life.
fn map(path: &Path) -> windows::core::Result<&'static [u8]> {
    unsafe {
        // Sharing only reads keeps others from changing the file, which Rust
        // needs for the slice to be sound. That lasts while the handle is
        // open, so on success it's left open until the process exits.
        let file = CreateFileW(
            &HSTRING::from(path),
            GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )?;
        let bytes = map_file(file);
        if bytes.is_err() {
            let _ = CloseHandle(file);
        }
        bytes
    }
}

unsafe fn map_file(file: HANDLE) -> windows::core::Result<&'static [u8]> {
    unsafe {
        let mut size = 0i64;
        GetFileSizeEx(file, &mut size)?;
        let mapping = CreateFileMappingW(file, None, PAGE_READONLY, 0, 0, None)?;
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        let error = windows::core::Error::from_thread();
        let _ = CloseHandle(mapping);
        if view.Value.is_null() {
            return Err(error);
        }
        Ok(std::slice::from_raw_parts(
            view.Value as *const u8,
            size as usize,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_files_read_like_files() {
        let path = std::env::temp_dir().join(format!("lwe-map-{}", std::process::id()));
        std::fs::write(&path, b"hello").unwrap();
        assert_eq!(map(&path).unwrap(), b"hello");
        assert!(map(Path::new("Z:\\no\\such.ttf")).is_err());
        let write = std::fs::OpenOptions::new().write(true).open(&path);
        assert!(write.is_err(), "nobody may change it while it's mapped");
    }
}
