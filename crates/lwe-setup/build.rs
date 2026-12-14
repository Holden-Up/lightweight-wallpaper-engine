//! Packs the files to install into `$OUT_DIR/payload.bin`:
//! - `lightweight-wallpaper.exe` and `lwe-settings.exe` from `LWE_PAYLOAD_DIR`
//!   (default: this build's own `target/<triple>/release` folder), which must
//!   be built first: `tools/package.sh` / `tools/package.ps1` do that;
//! - the example widgets from the repo's `widgets/` folder.

#[path = "src/payload.rs"]
mod payload;

use payload::Entry;
use std::path::{Path, PathBuf};

const PROGRAMS: [&str; 2] = ["lightweight-wallpaper.exe", "lwe-settings.exe"];

fn add_dir(entries: &mut Vec<Entry>, root: &Path, dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            add_dir(entries, root, &p);
        } else {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            println!("cargo:rerun-if-changed={}", p.display());
            entries.push(Entry { name: format!("widgets/{rel}"), data: std::fs::read(&p).unwrap() });
        }
    }
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=LWE_PAYLOAD_DIR");
    // OUT_DIR is target/<triple>/<profile>/build/<crate>-<hash>/out: the
    // programs are in the folder above `build`.
    let profile_dir = || out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(Path::parent).unwrap().to_path_buf();
    let programs = std::env::var_os("LWE_PAYLOAD_DIR").map(PathBuf::from).unwrap_or_else(profile_dir);
    let mut entries = Vec::new();
    for name in PROGRAMS {
        let path = programs.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        match std::fs::read(&path) {
            Ok(data) => entries.push(Entry { name: name.into(), data }),
            // Only release builds are meant to be shipped; test builds need no payload.
            Err(_) if std::env::var("PROFILE").as_deref() == Ok("release") => {
                println!("cargo:warning={} not found: this installer has no payload. Build with tools/package.", path.display())
            }
            Err(_) => {}
        }
    }
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let widgets = manifest_dir.join("../../widgets");
    println!("cargo:rerun-if-changed={}", widgets.display());
    add_dir(&mut entries, &widgets, &widgets);
    if entries.iter().filter(|e| PROGRAMS.contains(&e.name.as_str())).count() < PROGRAMS.len() {
        entries.clear(); // incomplete: the installer refuses to run
    }
    std::fs::write(out.join("payload.bin"), payload::pack(&entries)).unwrap();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("../../assets/lwe.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
    println!("cargo:rerun-if-changed=../../assets/lwe.ico");
}
