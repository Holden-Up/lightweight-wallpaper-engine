//! Pictures for the settings preview: reading image files at preview size, and
//! finding the wallpaper Windows itself shows on a monitor. Callers must have
//! COM initialized on the calling thread.

use crate::config::{Color, Fit};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PWSTR};

/// A decoded picture, possibly smaller than its file.
pub struct Picture {
    /// Premultiplied RGBA, top-down.
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
    /// Size in the file, which is what the fit modes work with.
    pub full_size: (u32, u32),
}

/// Decode `path` (its first frame, like the engine), shrunk so neither side
/// is over `max_side`.
pub fn load(path: &Path, max_side: u32) -> Result<Picture, String> {
    let decode = || unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = wic.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut fw, mut fh) = (0u32, 0u32);
        frame.GetSize(&mut fw, &mut fh)?;
        let k = (max_side as f64 / fw.max(fh).max(1) as f64).min(1.0);
        let (w, h) = (((fw as f64 * k) as u32).max(1), ((fh as f64 * k) as u32).max(1));
        let source: IWICBitmapSource = if k < 1.0 {
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            scaler.cast()?
        } else {
            frame.cast()?
        };
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(&source, &GUID_WICPixelFormat32bppPRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut rgba)?;
        Ok(Picture { rgba, size: (w, h), full_size: (fw, fh) })
    };
    decode().map_err(|e: windows::core::Error| e.message())
}

/// What Windows shows behind the desktop icons on one monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowsWallpaper {
    /// `None`: no picture, just the colour.
    pub path: Option<PathBuf>,
    pub fit: Fit,
    /// One picture stretched across all monitors ("Span").
    pub span: bool,
    pub color: Color,
}

/// Windows' own wallpaper on the monitor with device path `monitor_id`.
/// `None` if Windows won't say.
pub fn windows_wallpaper(monitor_id: &str) -> Option<WindowsWallpaper> {
    let (path, position, color) = unsafe {
        let dw: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let path = take(dw.GetWallpaper(&HSTRING::from(monitor_id)).ok()?);
        (path, dw.GetPosition().unwrap_or(DWPOS_FILL), dw.GetBackgroundColor().map_or(0, |c| c.0))
    };
    let path = match path.as_str() {
        "" => None,
        p if Path::new(p).exists() => Some(PathBuf::from(p)),
        // The original was moved or deleted: Windows shows its own copy.
        _ => transcoded_copy(),
    };
    let fit = match position {
        DWPOS_CENTER => Fit::Center,
        DWPOS_TILE => Fit::Tile,
        DWPOS_STRETCH => Fit::Stretch,
        DWPOS_FIT => Fit::Fit,
        _ => Fit::Fill,
    };
    let [r, g, b, _] = color.to_le_bytes(); // COLORREF is 0x00bbggrr
    Some(WindowsWallpaper { path, fit, span: position == DWPOS_SPAN, color: Color::rgb(r, g, b) })
}

fn transcoded_copy() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    p.exists().then_some(p)
}

fn take(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

#[cfg(test)]
mod tests {
    //! These run against the real Windows machine.
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    #[test]
    fn loads_and_shrinks() {
        com();
        // A 4x2 BMP: bottom row red, top row blue.
        let mut bmp = b"BM".to_vec();
        for v in [54u32 + 24, 0, 54, 40, 4, 2, 1 | 24 << 16, 0, 24, 0, 0, 0, 0] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.extend([0, 0, 255].repeat(4));
        bmp.extend([255, 0, 0].repeat(4));
        let path = std::env::temp_dir().join(format!("lwe-pic-{}.bmp", std::process::id()));
        std::fs::write(&path, bmp).unwrap();
        let p = load(&path, 100).unwrap();
        assert_eq!((p.size, p.full_size), ((4, 2), (4, 2)));
        assert_eq!(p.rgba[..4], [0, 0, 255, 255], "blue on top, RGBA order");
        let small = load(&path, 2).unwrap();
        assert_eq!((small.size, small.full_size), ((2, 1), (4, 2)));
        let _ = std::fs::remove_file(&path);
        assert!(load(&path, 100).is_err());
    }

    #[test]
    fn finds_the_windows_wallpaper() {
        com();
        for m in crate::sys::monitors() {
            let w = windows_wallpaper(&m.id);
            println!("{}: {w:?}", m.name);
            assert!(w.is_some(), "{}", m.name);
        }
    }
}
