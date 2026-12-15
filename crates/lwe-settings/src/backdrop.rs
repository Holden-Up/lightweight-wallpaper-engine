//! The real background behind the widget preview: image files are decoded on
//! a worker thread at preview size and kept as textures, and placed with the
//! same fit math as the engine (`lwe_common::layout::image_plan`).

use crate::app::SettingsApp;
use crate::preview::{paint_gradient, stripes};
use crate::tabs::to_color32;
use crate::theme::{ACCENT, MUTED};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Vec2};
use lwe_common::config::{Background, Fit};
use lwe_common::images::list_images;
use lwe_common::layout::image_plan;
use lwe_common::picture::{self, Picture, WindowsWallpaper};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// Sharp enough for a large preview; a 16:9 picture takes about 6 MB.
const MAX_SIDE: u32 = 1600;
const _: () = assert!(MAX_SIDE as usize <= crate::app::MAX_TEXTURE_SIDE);
/// Look for changed files, folders and Windows wallpapers this often.
const RECHECK: Duration = Duration::from_secs(3);
/// Pictures kept, so going back and forth between monitors is instant.
const KEEP: usize = 3;

enum State {
    Loading,
    Ready {
        texture: egui::TextureHandle,
        /// Pixel size of the file.
        size: (u32, u32),
    },
    Failed(String),
}

struct Entry {
    path: PathBuf,
    /// Tiled pictures need a repeating texture.
    tile: bool,
    modified: Option<SystemTime>,
    checked: Instant,
    state: State,
}

struct Loaded {
    path: PathBuf,
    tile: bool,
    picture: Result<Picture, String>,
}

/// Something looked up: what for, when, and the answer.
type Looked<T> = (String, Instant, Option<T>);

pub struct Backdrop {
    /// Most recently used last.
    entries: Vec<Entry>,
    send: mpsc::Sender<Loaded>,
    receive: mpsc::Receiver<Loaded>,
    /// Windows' wallpaper, for the monitor it was asked for.
    windows: Option<Looked<WindowsWallpaper>>,
    /// A slideshow folder's first picture and how many there are.
    folder: Option<Looked<(PathBuf, usize)>>,
}

impl Default for Backdrop {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            entries: Vec::new(),
            send,
            receive,
            windows: None,
            folder: None,
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Backdrop {
    /// Whether a picture is still being read.
    #[cfg(test)]
    pub fn loading(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e.state, State::Loading))
    }

    fn start_loading(&self, ctx: &egui::Context, path: &Path, tile: bool) {
        let (send, ctx, path) = (self.send.clone(), ctx.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            unsafe {
                use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let picture = picture::load(&path, MAX_SIDE);
            let _ = send.send(Loaded {
                path,
                tile,
                picture,
            });
            ctx.request_repaint();
        });
    }

    fn receive_loaded(&mut self, ctx: &egui::Context) {
        while let Ok(l) = self.receive.try_recv() {
            let Some(e) = self
                .entries
                .iter_mut()
                .find(|e| e.path == l.path && e.tile == l.tile)
            else {
                continue;
            };
            e.state = match l.picture {
                Ok(p) => {
                    let image = egui::ColorImage::from_rgba_premultiplied(
                        [p.size.0 as usize, p.size.1 as usize],
                        &p.rgba,
                    );
                    let options = egui::TextureOptions {
                        wrap_mode: if l.tile {
                            egui::TextureWrapMode::Repeat
                        } else {
                            egui::TextureWrapMode::ClampToEdge
                        },
                        ..egui::TextureOptions::LINEAR
                    };
                    State::Ready {
                        texture: ctx.load_texture("backdrop", image, options),
                        size: p.full_size,
                    }
                }
                Err(err) => State::Failed(err),
            };
        }
    }

    /// The picture at `path`: loaded on first use, again when the file changes.
    fn picture(&mut self, ctx: &egui::Context, path: &Path, tile: bool) -> &State {
        self.receive_loaded(ctx);
        match self
            .entries
            .iter()
            .position(|e| e.path == path && e.tile == tile)
        {
            Some(i) => {
                let mut e = self.entries.remove(i);
                if e.checked.elapsed() >= RECHECK {
                    e.checked = Instant::now();
                    let now = modified(path);
                    if now != e.modified {
                        e.modified = now;
                        self.start_loading(ctx, path, tile); // the old one stays up meanwhile
                    }
                }
                self.entries.push(e);
            }
            None => {
                if self.entries.len() >= KEEP {
                    self.entries.remove(0);
                }
                self.entries.push(Entry {
                    path: path.to_path_buf(),
                    tile,
                    modified: modified(path),
                    checked: Instant::now(),
                    state: State::Loading,
                });
                self.start_loading(ctx, path, tile);
            }
        }
        &self.entries.last().expect("just added").state
    }

    fn windows_wallpaper(&mut self, monitor: &str) -> Option<WindowsWallpaper> {
        let stale = |(id, at, _): &(String, Instant, _)| id != monitor || at.elapsed() >= RECHECK;
        if self.windows.as_ref().is_none_or(stale) {
            let w = picture::windows_wallpaper(monitor);
            self.windows = Some((monitor.to_string(), Instant::now(), w));
        }
        self.windows.as_ref().and_then(|w| w.2.clone())
    }

    fn first_in_folder(&mut self, folder: &str) -> Option<(PathBuf, usize)> {
        let stale = |(f, at, _): &(String, Instant, _)| f != folder || at.elapsed() >= RECHECK;
        if self.folder.as_ref().is_none_or(stale) {
            let files = list_images(folder).unwrap_or_default();
            let first = files.first().map(|f| (f.clone(), files.len()));
            self.folder = Some((folder.to_string(), Instant::now(), first));
        }
        self.folder.as_ref().and_then(|f| f.2.clone())
    }
}

/// Paint the background of the selected monitor into `canvas`.
pub fn paint(app: &mut SettingsApp, p: &egui::Painter, canvas: Rect) {
    let p = &p.with_clip_rect(canvas.intersect(p.clip_rect()));
    let size = app.preview_size();
    let whole = (size, (0.0, 0.0));
    match app.background().clone() {
        Background::Color { color } => {
            p.rect_filled(canvas, 0.0, to_color32(color));
        }
        Background::Gradient { from, to, angle } => {
            paint_gradient(p, canvas, to_color32(from), to_color32(to), angle)
        }
        Background::Image { path, fit } => {
            p.rect_filled(canvas, 0.0, Color32::BLACK); // like the engine
            if path.is_empty() {
                message(p, canvas, "No image chosen yet (Background tab)");
            } else {
                picture_or_message(app, p, canvas, Path::new(&path), fit, whole);
            }
        }
        Background::Slideshow { folder, fit, .. } => {
            p.rect_filled(canvas, 0.0, Color32::BLACK);
            match app.backdrop.first_in_folder(&folder) {
                Some((first, count)) => {
                    picture_or_message(app, p, canvas, &first, fit, whole);
                    let text = format!("Slideshow: first of {count} pictures");
                    caption(p, canvas, &text);
                }
                None if folder.is_empty() => {
                    message(p, canvas, "No folder chosen yet (Background tab)")
                }
                None => message(p, canvas, "No pictures in the slideshow folder"),
            }
        }
        Background::Overlay => {
            let monitor = app.preview_monitor().cloned();
            let found = monitor
                .as_ref()
                .and_then(|m| app.backdrop.windows_wallpaper(&m.id));
            let Some(w) = found else {
                stripes(p, canvas);
                return message(p, canvas, "Your Windows wallpaper");
            };
            p.rect_filled(canvas, 0.0, to_color32(w.color));
            let Some(path) = w.path else { return };
            let area = match monitor {
                // "Span": one picture over all monitors; show this one's part.
                Some(m) if w.span => {
                    let edge = |f: fn(&lwe_common::geom::Rect) -> i32| {
                        app.monitors.iter().map(move |m| f(&m.bounds))
                    };
                    let left = edge(|b| b.left).min().unwrap_or(0);
                    let top = edge(|b| b.top).min().unwrap_or(0);
                    let right = edge(|b| b.right).max().unwrap_or(1);
                    let bottom = edge(|b| b.bottom).max().unwrap_or(1);
                    (
                        ((right - left) as f32, (bottom - top) as f32),
                        ((m.bounds.left - left) as f32, (m.bounds.top - top) as f32),
                    )
                }
                _ => whole,
            };
            picture_or_message(app, p, canvas, &path, w.fit, area);
        }
    }
}

/// `area`: the size the picture is fitted to, and where in it this monitor is.
fn picture_or_message(
    app: &mut SettingsApp,
    p: &egui::Painter,
    canvas: Rect,
    path: &Path,
    fit: Fit,
    area: ((f32, f32), (f32, f32)),
) {
    let scale = canvas.width() / app.preview_size().0.max(1.0);
    match app.backdrop.picture(p.ctx(), path, fit == Fit::Tile) {
        State::Ready { texture, size } => {
            let ((aw, ah), (ox, oy)) = area;
            let (iw, ih) = (size.0 as f32, size.1 as f32);
            let plan = image_plan(iw as i64, ih as i64, aw as i64, ah as i64, fit);
            let (src, mut dst) = (plan.src, plan.dst);
            let mut uv = Rect::from_min_max(
                Pos2::new(src.x as f32 / iw, src.y as f32 / ih),
                Pos2::new((src.x + src.w) as f32 / iw, (src.y + src.h) as f32 / ih),
            );
            if fit == Fit::Tile {
                // One quad over everything; the texture repeats.
                (dst.w, dst.h) = (aw as i64, ah as i64);
                uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(aw / iw, ah / ih));
            }
            let rect = Rect::from_min_size(
                canvas.min + Vec2::new(dst.x as f32 - ox, dst.y as f32 - oy) * scale,
                Vec2::new(dst.w as f32, dst.h as f32) * scale,
            );
            p.image(texture.id(), rect, uv, Color32::WHITE);
        }
        State::Loading => message(p, canvas, "Loading the picture…"),
        State::Failed(e) => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            message(p, canvas, &format!("Can't show {name}: {e}"));
        }
    }
}

fn message(p: &egui::Painter, canvas: Rect, text: &str) {
    p.text(
        canvas.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(13.0),
        MUTED,
    );
}

/// A small note in the corner, readable on any picture.
fn caption(p: &egui::Painter, canvas: Rect, text: &str) {
    let text = p.layout_no_wrap(text.to_string(), FontId::proportional(11.0), ACCENT);
    let at = canvas.left_bottom() + Vec2::new(8.0, -8.0 - text.size().y);
    let back = Rect::from_min_size(at, text.size()).expand2(Vec2::new(5.0, 2.0));
    p.rect_filled(back, 3.0, Color32::from_black_alpha(170));
    p.galley(at, text, ACCENT);
}
