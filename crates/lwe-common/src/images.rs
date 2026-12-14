//! Which files count as images (shared by the engine's slideshow and the
//! settings app's file picker and image counter).

use std::path::{Path, PathBuf};

/// Formats Windows' built-in WIC codecs can decode.
pub const IMAGE_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp"];

pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| IMAGE_EXTENSIONS.iter().any(|e| x.eq_ignore_ascii_case(e)))
}

/// Images directly inside `folder`, sorted; `None` if the folder can't be read.
pub fn list_images(folder: &str) -> Option<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> =
        std::fs::read_dir(folder).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| is_image(p)).collect();
    files.sort();
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_case_insensitive() {
        assert!(is_image(Path::new("a/b.JPG")));
        assert!(is_image(Path::new("c.webp")));
        assert!(!is_image(Path::new("notes.txt")));
        assert!(!is_image(Path::new("noext")));
    }

    #[test]
    fn missing_folder_is_none() {
        assert!(list_images("Z:\\definitely\\not\\here").is_none());
    }
}
