use std::ptr;

use stohs_core::image_io::RgbaImage;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::w;
use windows_numerics::Vector2;

use crate::raii::ComGuard;

pub fn render_sticker(text: &str, width: f32, height: f32) -> Option<RgbaImage> {
    let text = text.trim();
    if text.is_empty() || text.len() > 512 {
        return None;
    }
    let text: Vec<_> = text.encode_utf16().collect();
    let scale = 512.0 / width.max(height).max(512.0);
    let width = (width * scale).ceil().clamp(1.0, 512.0) as u32;
    let height = (height * scale).ceil().clamp(1.0, 512.0) as u32;
    let mut pixels = vec![0; (width * height * 4) as usize];
    let _com = ComGuard::sta();

    // SAFETY: All COM objects live on this thread, and the copy buffer covers the whole bitmap.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bitmap = wic
            .CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .ok()?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = d2d.CreateWicBitmapRenderTarget(&bitmap, &properties).ok()?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let font_size = height.min(width) as f32 * 0.82;
        let format = write
            .CreateTextFormat(
                w!("Segoe UI Emoji"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                w!("en-US"),
            )
            .ok()?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER).ok()?;
        format
            .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
            .ok()?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        let layout = write
            .CreateTextLayout(&text, &format, width as f32, height as f32)
            .ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;
        if metrics.width > width as f32 {
            layout
                .SetFontSize(
                    font_size * width as f32 / metrics.width,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text.len() as u32,
                    },
                )
                .ok()?;
        }
        let brush = target
            .CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )
            .ok()?;
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        target.BeginDraw();
        target.Clear(Some(&D2D1_COLOR_F::default()));
        target.DrawTextLayout(
            Vector2::default(),
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
        target.EndDraw(None, None).ok()?;
        bitmap
            .CopyPixels(ptr::null(), width * 4, &mut pixels)
            .ok()?;
    }

    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    RgbaImage::from_rgba(width, height, pixels).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_sticker_keeps_color_and_transparency() -> Result<(), &'static str> {
        let image = render_sticker("🙂", 80.0, 48.0).ok_or("could not rasterize Segoe UI Emoji")?;
        assert_eq!((image.width, image.height), (80, 48));
        assert_eq!(&image.pixels[..4], &[0, 0, 0, 0]);
        assert!(image.pixels.as_chunks::<4>().0.iter().any(|pixel| {
            pixel[0] > 150
                && pixel[1] > 95
                && pixel[0].saturating_sub(pixel[2]) > 30
                && pixel[3] == 255
        }));
        Ok(())
    }
}
