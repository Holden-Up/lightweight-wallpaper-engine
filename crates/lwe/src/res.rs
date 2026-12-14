//! Device-independent rendering resources and helpers: DirectWrite text
//! formats/layouts (with tabular digits), WIC image decoding (files, album
//! art bytes, shell icons) and colour conversion. Shared by every widget.

use lwe_common::config::{Color, Fit};
use lwe_common::layout::{RectF, image_plan};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::Vector2;

/// A decoded, prepared background image.
pub struct ImageRes {
    pub bitmap: ID2D1Bitmap,
    pub dst: D2D_RECT_F,
    pub tile: Option<ID2D1BitmapBrush>,
}


/// Device-independent factories, created once.
pub struct Res {
    pub(crate) dwrite: IDWriteFactory,
    /// Tabular (fixed-width) digits so clocks never shift as they tick.
    tabular: IDWriteTypography,
    pub(crate) wic: IWICImagingFactory,
}

impl Res {
    /// Needs COM initialized on this thread (for WIC).
    pub fn new() -> Result<Self> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let tabular = dwrite.CreateTypography()?;
            tabular.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            Ok(Self { dwrite, tabular, wic })
        }
    }

    pub(crate) fn text_format(&self, family: &str, size: f32, weight: u16) -> Result<IDWriteTextFormat> {
        unsafe {
            let fmt = self.dwrite.CreateTextFormat(
                &HSTRING::from(family),
                None,
                DWRITE_FONT_WEIGHT(weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size.max(1.0),
                w!("en-us"),
            )?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            // Never break a clock across lines, whatever the box shape.
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(fmt)
        }
    }

    pub(crate) fn layout(&self, text: &str, fmt: &IDWriteTextFormat, width: f32, height: f32) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&wide, fmt, width, height)?;
            layout.SetTypography(&self.tabular, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 })?;
            Ok(layout)
        }
    }

    /// Largest font size ≤ `preferred` at which every sample fits in `max_width`.
    pub(crate) fn fit_size(&self, family: &str, weight: u16, samples: &[String], preferred: f32, max_width: f32) -> Result<f32> {
        const PROBE: f32 = 100.0;
        let fmt = self.text_format(family, PROBE, weight)?;
        let mut widest = 1.0f32;
        for s in samples {
            widest = widest.max(metrics(&self.layout(s, &fmt, 100_000.0, 100_000.0)?)?.widthIncludingTrailingWhitespace);
        }
        Ok(preferred.min(PROBE * max_width / widest).max(1.0))
    }

    /// Decode `path`, cropped and scaled once to exactly what `fit` shows on a
    /// `w`×`h` monitor, so GPU memory never exceeds the monitor size.
    pub(crate) fn load_image(&self, rt: &ID2D1RenderTarget, path: &str, fit: Fit, w: u32, h: u32) -> Result<ImageRes> {
        unsafe {
            let decoder =
                self.wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            self.prepare(rt, &decoder.GetFrame(0)?, fit, w, h)
        }
    }

    /// Decode encoded image bytes (album art), filling a `w`×`h` box.
    pub fn decode_fill(&self, rt: &ID2D1RenderTarget, bytes: &[u8], w: u32, h: u32) -> Result<ID2D1Bitmap> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = self.wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            Ok(self.prepare(rt, &decoder.GetFrame(0)?, Fit::Fill, w.max(1), h.max(1))?.bitmap)
        }
    }

    /// The two dominant colours of encoded image bytes (for "match album art").
    pub fn art_colors(&self, bytes: &[u8], fallback: (Color, Color)) -> Option<(Color, Color)> {
        unsafe {
            let stream = self.wic.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            let decoder = self.wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
            let scaler = self.wic.CreateBitmapScaler().ok()?;
            scaler.Initialize(&decoder.GetFrame(0).ok()?, 32, 32, WICBitmapInterpolationModeFant).ok()?;
            let converter = self.wic.CreateFormatConverter().ok()?;
            converter.Initialize(&scaler, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
            let mut px = vec![0u8; 32 * 32 * 4];
            converter.CopyPixels(std::ptr::null(), 32 * 4, &mut px).ok()?;
            Some(lwe_common::dsp::dominant_colors(&px, fallback))
        }
    }

    /// An app's icon (from the shell) as a bitmap; None if it has none.
    pub fn icon(&self, rt: &ID2D1RenderTarget, target: &str, size: u32) -> Option<ID2D1Bitmap> {
        let (px, w, h) = lwe_common::shell::icon_bgra(target, size as i32)?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe { rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props).ok() }
    }

    /// Single-line text, left-aligned, ending in "…" if too long.
    pub fn trimmed_format(&self, family: &str, size: f32, weight: u16) -> Result<IDWriteTextFormat> {
        let fmt = self.text_format(family, size, weight)?;
        unsafe {
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            fmt.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
        }
        Ok(fmt)
    }

    /// Single-line centred text (icons glyphs, labels).
    pub fn centered_format(&self, family: &str, size: f32) -> Result<IDWriteTextFormat> {
        self.text_format(family, size, 400)
    }

    /// Centred, ending in "…" if too long (launcher labels).
    pub fn centered_trimmed(&self, family: &str, size: f32) -> Result<IDWriteTextFormat> {
        let fmt = self.trimmed_format(family, size, 400)?;
        unsafe { fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        Ok(fmt)
    }

    /// Draw single-line text in `r` (clipped), optionally overriding the
    /// format's alignment.
    pub fn draw_text(
        &self,
        rt: &ID2D1RenderTarget,
        text: &str,
        fmt: &IDWriteTextFormat,
        r: RectF,
        brush: &ID2D1SolidColorBrush,
        align: Option<DWRITE_TEXT_ALIGNMENT>,
    ) -> Result<()> {
        let layout = self.layout(text, fmt, r.w.max(1.0), r.h.max(1.0))?;
        unsafe {
            if let Some(a) = align {
                layout.SetTextAlignment(a)?;
            }
            rt.DrawTextLayout(Vector2 { x: r.x, y: r.y }, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    /// Crop/scale a decoded frame for `fit` on a `w`×`h` box.
    pub(crate) fn prepare(&self, rt: &ID2D1RenderTarget, frame: &IWICBitmapFrameDecode, fit: Fit, w: u32, h: u32) -> Result<ImageRes> {
        unsafe {
            let (mut iw, mut ih) = (0u32, 0u32);
            frame.GetSize(&mut iw, &mut ih)?;
            let plan = image_plan(iw as i64, ih as i64, w as i64, h as i64, fit);
            let clipper = self.wic.CreateBitmapClipper()?;
            let src = WICRect { X: plan.src.x as i32, Y: plan.src.y as i32, Width: plan.src.w as i32, Height: plan.src.h as i32 };
            clipper.Initialize(frame, &src)?;
            let source: IWICBitmapSource = if fit == Fit::Tile || (plan.src.w == plan.dst.w && plan.src.h == plan.dst.h) {
                clipper.cast()?
            } else {
                let scaler = self.wic.CreateBitmapScaler()?;
                scaler.Initialize(&clipper, plan.dst.w as u32, plan.dst.h as u32, WICBitmapInterpolationModeHighQualityCubic)?;
                scaler.cast()?
            };
            let converter = self.wic.CreateFormatConverter()?;
            converter.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            let bitmap = rt.CreateBitmapFromWicBitmap(&converter, None)?;
            let tile = if fit == Fit::Tile {
                let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                };
                Some(rt.CreateBitmapBrush(&bitmap, Some(&props), None)?)
            } else {
                None
            };
            let d = plan.dst;
            let dst = D2D_RECT_F { left: d.x as f32, top: d.y as f32, right: (d.x + d.w) as f32, bottom: (d.y + d.h) as f32 };
            Ok(ImageRes { bitmap, dst, tile })
        }
    }
}

pub(crate) fn metrics(layout: &IDWriteTextLayout) -> Result<DWRITE_TEXT_METRICS> {
    let mut m = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut m)? };
    Ok(m)
}

pub fn color_f(c: Color, opacity: f64) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: (c.a as f64 / 255.0 * opacity) as f32,
    }
}

pub(crate) const TRANSPARENT: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
pub(crate) const BLACK: D2D1_COLOR_F = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

