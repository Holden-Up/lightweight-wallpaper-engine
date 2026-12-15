//! `--render-test <dir>`: draws sample configs (including every widget type,
//! with a fake track and spectrum) to PNGs with the real content code, and
//! checks that clock text always fits its widget box.

use crate::audio::AudioFrame;
use crate::render::*;
use crate::render::Item;
use crate::widgets::{IconCache, Live};
use lwe_common::clock::ClockTime;
use lwe_common::config::{Background, ClockWidget, Color, MonitorConfig, Widget};
use std::path::Path;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::core::{HSTRING, Result};


/// Render sample configs to PNGs in `out_dir` with the real content code and
/// check that every clock line fits inside its widget box.
/// Returns the number of failed checks.
pub fn render_test(out_dir: &Path) -> Result<usize> {
    use lwe_common::config::{Anchor, DateFormat, Placement};
    let sizes = [(1920u32, 1080u32), (1080, 1920), (1280, 1024), (3440, 1440), (768, 1366), (800, 600)];
    let default = MonitorConfig::default();
    let corner = ClockWidget {
        placement: Placement { anchor: Anchor::BottomRight, x: -0.02, y: -0.03, width: 0.3, height: 0.16 },
        hour24: false,
        date_format: DateFormat::Short,
        label: "Tokyo".into(),
        time_zone: "Tokyo Standard Time".into(),
        weight: 600,
        ..Default::default()
    };
    let overlay = MonitorConfig {
        background: Background::Overlay,
        widgets: vec![Widget::Clock(ClockWidget::default()), Widget::Clock(corner)],
        ..Default::default()
    };
    let gradient = MonitorConfig {
        background: Background::Gradient { from: Color::rgb(0x40, 0x10, 0x60), to: Color::rgb(0x05, 0x30, 0x40), angle: 135.0 },
        widgets: vec![],
        ..Default::default()
    };
    use lwe_common::config::{LaunchItem, LauncherWidget, NowPlayingWidget, PcStatsWidget, VisualizerWidget, VizStyle};
    let mut apps: Vec<LaunchItem> = lwe_common::shell::installed_apps()
        .into_iter()
        .filter(|a| ["Calculator", "Settings", "Notepad", "Paint", "File Explorer"].contains(&a.name.as_str()))
        .map(|a| LaunchItem { name: a.name, target: a.target })
        .collect();
    apps.truncate(4);
    let widgets = MonitorConfig {
        background: Background::Gradient { from: Color::rgb(0x18, 0x1c, 0x2c), to: Color::rgb(0x08, 0x09, 0x10), angle: 180.0 },
        widgets: vec![
            Widget::NowPlaying(NowPlayingWidget::default()),
            Widget::Launcher(LauncherWidget { items: apps, ..Default::default() }),
            Widget::Visualizer(VisualizerWidget::default()),
            Widget::Visualizer(VisualizerWidget {
                style: VizStyle::Ring,
                placement: Placement { anchor: Anchor::Top, x: 0.0, y: 0.05, width: 0.25, height: 0.3 },
                ..Default::default()
            }),
        ],
        ..Default::default()
    };
    // Custom widgets: the bundled examples, plus a missing one (drawn as an error box).
    if std::env::var_os("LWE_WIDGETS_DIR").is_none()
        && let Some(dir) = find_repo_widgets()
    {
        // Single-threaded at this point.
        unsafe { std::env::set_var("LWE_WIDGETS_DIR", dir) };
    }
    use lwe_common::config::ScriptWidget;
    let script = |id: &str, anchor: Anchor, width: f64, height: f64| {
        Widget::Script(ScriptWidget { widget: id.into(), placement: Placement { anchor, x: 0.0, y: 0.0, width, height }, ..Default::default() })
    };
    let custom = MonitorConfig {
        background: Background::Gradient { from: Color::rgb(0x18, 0x1c, 0x2c), to: Color::rgb(0x08, 0x09, 0x10), angle: 180.0 },
        widgets: vec![
            script("analog-clock", Anchor::Left, 0.3, 0.45),
            script("focus-timer", Anchor::Center, 0.25, 0.4),
            script("audio-orb", Anchor::Right, 0.3, 0.5),
            script("no-such-widget", Anchor::Bottom, 0.3, 0.12),
        ],
        ..Default::default()
    };
    let stats_cfg = MonitorConfig {
        background: Background::Gradient { from: Color::rgb(0x30, 0x40, 0x60), to: Color::rgb(0x08, 0x09, 0x10), angle: 180.0 },
        widgets: vec![
            Widget::PcStats(PcStatsWidget::default()),
            Widget::PcStats(PcStatsWidget {
                show_cpu: false,
                show_disk_activity: false,
                show_bars: false,
                card: false,
                shadow: true,
                drive: "D:".into(), // not in the sample: shows a dash
                placement: Placement { anchor: Anchor::Left, x: 0.02, y: 0.0, width: 0.35, height: 0.12 },
                ..Default::default()
            }),
        ],
        ..Default::default()
    };
    let samples = [("default", &default), ("overlay", &overlay), ("gradient", &gradient), ("widgets", &widgets), ("custom", &custom), ("pcstats", &stats_cfg)];
    let media = crate::media::MediaState::sample();
    let stats = lwe_common::stats::Stats::sample('C');
    let live = Live { media: &media, stats: &stats, now: std::time::Instant::now(), hover: None };
    // A plausible music spectrum for drawing the animation layer.
    let frame = AudioFrame {
        bands: (0..crate::audio::BANDS).map(|i| (1.0 - i as f32 / crate::audio::BANDS as f32).powf(1.3) * 0.9).collect(),
        wave: (0..crate::audio::WAVE).map(|i| (i as f32 * 0.2).sin() * 0.6).collect(),
        level: 0.3,
        ..Default::default()
    };
    let icons = IconCache::default();
    // Widest digits (4 is the widest proportional digit) and both AM/PM.
    let times = [
        ClockTime { year: 2026, month: 9, day: 30, weekday: 3, hour: 4, minute: 44, second: 44, millis: 0 },
        ClockTime { year: 2026, month: 12, day: 13, weekday: 0, hour: 20, minute: 44, second: 4, millis: 0 },
        ClockTime { year: 2026, month: 5, day: 1, weekday: 6, hour: 23, minute: 59, second: 41, millis: 0 },
    ];
    let _ = std::fs::create_dir_all(out_dir);
    let mut failures = 0;
    let res = Res::new()?;
    unsafe {
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        for &(w, h) in &sizes {
            for (name, cfg) in samples {
                let bmp = res.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props)?;
                let content = Content::new(&rt, &res, &icons, cfg, w, h, None)?;
                let clocks = content.items.iter().filter_map(|i| if let Item::Clock(c) = i { Some(c) } else { None });
                for (ci, clock) in clocks.enumerate() {
                    for t in &times {
                        for (layout, _) in clock.layouts(&res, t)? {
                            let m = metrics(&layout)?;
                            // NO_WRAP makes lineCount always 1, so width/left carry the weight.
                            let ok = m.lineCount == 1 && m.width <= clock.width + 1.0 && m.left >= -0.5;
                            failures += usize::from(!ok);
                            println!(
                                "{} {w}x{h} {name} clock{ci} {:02}:{:02}:{:02}: lines={} width={:.0}/{:.0} left={:.0}",
                                if ok { "PASS" } else { "FAIL" },
                                t.hour,
                                t.minute,
                                t.second,
                                m.lineCount,
                                m.width,
                                clock.width,
                                m.left
                            );
                        }
                    }
                }
                rt.BeginDraw();
                // Let the visualizers' smoothing settle (these draws get covered by
                // the static layer), then draw static + one animation frame on top.
                // The live engine draws the animation on a separate small surface;
                // the drawing code is the same.
                for v in &content.viz {
                    for _ in 0..12 {
                        v.draw(&rt, &frame, false, None, (0.0, 0.0))?;
                    }
                }
                content.draw(&rt, &res, &live)?;
                for v in &content.viz {
                    v.draw(&rt, &frame, false, None, (0.0, 0.0))?;
                }
                for s in &content.anim_scripts {
                    s.draw_anim(&rt, &res, &live, &frame, false, (0.0, 0.0))?;
                }
                // Every bundled custom widget must run; only the missing one may fail.
                let scripts = content
                    .items
                    .iter()
                    .filter_map(|i| if let Item::Script(s) = i { Some(s) } else { None })
                    .chain(&content.anim_scripts);
                for s in scripts {
                    let ok = s.error().is_none() == (s.name() != "no-such-widget");
                    failures += usize::from(!ok);
                    println!("{} {w}x{h} {name} custom widget {}: {}", if ok { "PASS" } else { "FAIL" }, s.name(), s.error().unwrap_or_else(|| "ran".into()));
                }
                rt.EndDraw(None, None)?;
                let file = format!("{w}x{h}_{name}.png");
                save_png(&res.wic, &bmp, w, h, &out_dir.join(&file))?;
                println!("wrote {file}");
            }
        }
    }
    Ok(failures)
}

/// The repo's `widgets` folder, found from the executable's location
/// (`target/<triple>/<profile>/...`) or the working directory.
fn find_repo_widgets() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let cwd = std::env::current_dir().ok();
    exe.ancestors().chain(cwd.iter().flat_map(|c| c.ancestors())).map(|d| d.join("widgets")).find(|d| d.join("analog-clock").is_dir())
}

unsafe fn save_png(wic: &IWICImagingFactory, bmp: &IWICBitmap, w: u32, h: u32, path: &Path) -> Result<()> {
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("no frame");
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}
