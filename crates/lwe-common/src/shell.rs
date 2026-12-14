//! Shell helpers: installed apps (the Start menu's list), app icons, friendly
//! names for app ids. Used by the settings app (picker) and the engine
//! (launcher icons, "now playing" source names). Callers must have COM
//! initialized on the calling thread.

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PWSTR};

/// Prefix of launch targets for installed (Start menu / Store) apps.
pub const APPS_FOLDER: &str = "shell:AppsFolder\\";

/// An installed app as listed in the Start menu.
#[derive(Clone, Debug)]
pub struct InstalledApp {
    pub name: String,
    /// Launch target: `shell:AppsFolder\<AppUserModelID>`.
    pub target: String,
}

fn take_pwstr(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

fn shell_item(target: &str) -> Option<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(target), None).ok() }
}

/// Every app in the Start menu's "All apps" list, sorted by name.
pub fn installed_apps() -> Vec<InstalledApp> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else { return out };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut fetched = 0u32;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            for item in batch.into_iter().take(fetched as usize).flatten() {
                let (Ok(name), Ok(id)) = (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else {
                    continue;
                };
                let (name, id) = (take_pwstr(name), take_pwstr(id));
                if !name.is_empty() && !id.is_empty() {
                    out.push(InstalledApp { name, target: format!("{APPS_FOLDER}{id}") });
                }
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// The shell's display name for a launch target or an AppUserModelID.
pub fn display_name(target_or_app_id: &str) -> Option<String> {
    let target = if target_or_app_id.contains('\\') || target_or_app_id.contains(':') {
        target_or_app_id.to_string()
    } else {
        format!("{APPS_FOLDER}{target_or_app_id}")
    };
    let item = shell_item(&target)?;
    let name = take_pwstr(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?);
    (!name.is_empty()).then_some(name)
}

/// An app's icon as premultiplied BGRA pixels (top-down), about `size` px.
pub fn icon_bgra(target: &str, size: i32) -> Option<(Vec<u8>, u32, u32)> {
    let item = shell_item(target)?;
    let factory: IShellItemImageFactory = windows::core::Interface::cast(&item).ok()?;
    let hbmp = unsafe { factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
    let pixels = bitmap_bgra(hbmp);
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
    }
    pixels
}

fn bitmap_bgra(hbmp: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(HGDIOBJ(hbmp.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, hbmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        premultiply_if_needed(&mut px);
        Some((px, w as u32, h as u32))
    }
}

/// Shell bitmaps are usually premultiplied, but not always; if any colour
/// channel exceeds alpha, the pixels are straight alpha, so premultiply them.
/// An image with no alpha at all (all zero) is treated as opaque.
pub fn premultiply_if_needed(bgra: &mut [u8]) {
    if bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        for p in bgra.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        return;
    }
    if bgra.as_chunks::<4>().0.iter().any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
        for p in bgra.as_chunks_mut::<4>().0 {
            let a = p[3] as u16;
            for c in &mut p[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiply_rules() {
        let mut straight = vec![200, 100, 50, 128];
        premultiply_if_needed(&mut straight);
        assert_eq!(straight, vec![100, 50, 25, 128]);
        let mut already = vec![60, 40, 20, 128];
        premultiply_if_needed(&mut already);
        assert_eq!(already, vec![60, 40, 20, 128]);
        let mut no_alpha = vec![10, 20, 30, 0];
        premultiply_if_needed(&mut no_alpha);
        assert_eq!(no_alpha, vec![10, 20, 30, 255]);
    }

    #[test]
    fn lists_installed_apps_with_icons() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let apps = installed_apps();
        assert!(apps.len() > 5, "{}", apps.len());
        let calc = apps.iter().find(|a| a.target.contains("Calculator")).or(apps.first()).unwrap();
        let (px, w, h) = icon_bgra(&calc.target, 48).expect("icon");
        assert!(w >= 16 && h >= 16 && px.len() == (w * h * 4) as usize);
        assert!(display_name(&calc.target).is_some());
    }
}
