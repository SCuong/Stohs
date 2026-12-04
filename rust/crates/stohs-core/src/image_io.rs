//! Checked image buffer representation, PNG/JPEG/BMP encoding, Auto-JPEG, and DIB conversion.

use std::fs::File;
use std::io::{Cursor, ErrorKind, Read, Write};

use image::ImageDecoder;
use std::path::Path;

use crate::config::{
    BmpBitDepth, ImageCombinerAlignment, ImageCombinerOptions, ImageFormat, PngBitDepth,
    TaskSettingsImage,
};
use crate::{CoreError, CoreResult};

/// Hard dimension guard against integer overflow or OOM from malformed inputs.
pub const MAX_IMAGE_DIM: u32 = 32_768;
/// Hard byte budget (256 MiB) for a single RGBA image buffer.
pub const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;

/// Integer rectangle in pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Owned 8-bit sRGB RGBA image buffer (`width * height * 4` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// Validate dimensions and allocate a zeroed RGBA buffer.
    pub fn new(width: u32, height: u32) -> CoreResult<Self> {
        let len = checked_rgba_len(width, height)?;
        Ok(Self {
            width,
            height,
            pixels: vec![0u8; len],
        })
    }

    /// Construct from an existing RGBA8888 buffer after strict length validation.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> CoreResult<Self> {
        let expected = checked_rgba_len(width, height)?;
        if pixels.len() != expected {
            return Err(CoreError::InvalidImage {
                width,
                height,
                reason: "pixel buffer length does not match width * height * 4",
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Convert top-down Win32 GDI BGRA bytes (for example from `CreateDIBSection`) into RGBA8888,
    /// forcing opaque alpha (`0xFF`) just like Stohs's `WindowsImageInterop` GDI path.
    pub fn from_bgra_opaque(width: u32, height: u32, bgra: &[u8]) -> CoreResult<Self> {
        let expected = checked_rgba_len(width, height)?;
        if bgra.len() != expected {
            return Err(CoreError::InvalidImage {
                width,
                height,
                reason: "BGRA buffer length mismatch",
            });
        }
        let mut rgba = vec![0u8; expected];
        for (src, dst) in bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        }
        Ok(Self {
            width,
            height,
            pixels: rgba,
        })
    }

    /// Convert premultiplied/straight BGRA bytes preserving alpha.
    pub fn from_bgra_alpha(width: u32, height: u32, bgra: &[u8]) -> CoreResult<Self> {
        let expected = checked_rgba_len(width, height)?;
        if bgra.len() != expected {
            return Err(CoreError::InvalidImage {
                width,
                height,
                reason: "BGRA buffer length mismatch",
            });
        }
        let mut rgba = vec![0u8; expected];
        for (src, dst) in bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        Ok(Self {
            width,
            height,
            pixels: rgba,
        })
    }

    /// Place another capture beside or below this one, using the first image's corner color.
    pub fn combine_with(&self, other: &Self, horizontal: bool) -> CoreResult<Self> {
        Self::combine_images(&[self, other], horizontal, &ImageCombinerOptions::default())
    }

    pub fn combine_images(
        images: &[&Self],
        horizontal: bool,
        options: &ImageCombinerOptions,
    ) -> CoreResult<Self> {
        let first = images
            .first()
            .ok_or_else(|| CoreError::InvalidConfig("Choose images to combine".into()))?;
        for image in images {
            if checked_rgba_len(image.width, image.height)? != image.pixels.len() {
                return Err(CoreError::InvalidImage {
                    width: image.width,
                    height: image.height,
                    reason: "invalid image buffer for combining",
                });
            }
        }
        let axes = |image: &Self| {
            if horizontal {
                (image.width, image.height)
            } else {
                (image.height, image.width)
            }
        };
        let gap = options.space.max(0) as u32;
        let wrap = usize::try_from(options.wrap_after)
            .ok()
            .filter(|count| *count > 0)
            .unwrap_or(images.len());
        let mut placements = Vec::with_capacity(images.len());
        let (mut width, mut height, mut cross_start) = (0_u32, 0_u32, 0_u32);
        for group in images.chunks(wrap) {
            let cross_size = group
                .iter()
                .map(|image| axes(image).1)
                .max()
                .unwrap_or_default();
            let mut start = 0_u32;
            for &image in group {
                let (length, breadth) = axes(image);
                let offset = match options.alignment {
                    ImageCombinerAlignment::LeftOrTop => 0,
                    ImageCombinerAlignment::Center => cross_size / 2 - breadth / 2,
                    ImageCombinerAlignment::RightOrBottom => cross_size - breadth,
                };
                let aligned = cross_start.saturating_add(offset);
                let (x, y) = if horizontal {
                    (start, aligned)
                } else {
                    (aligned, start)
                };
                width = width.max(x.saturating_add(image.width));
                height = height.max(y.saturating_add(image.height));
                placements.push((image, x, y));
                start = start.saturating_add(length).saturating_add(gap);
            }
            cross_start = cross_start.saturating_add(cross_size).saturating_add(gap);
        }
        let mut result = Self::new(width, height)?;
        if options.auto_fill_background {
            let background = &first.pixels[first.pixels.len() - 4..];
            for pixel in result.pixels.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(background);
            }
        }
        let stride = result.width as usize * 4;
        for (image, x, y) in placements {
            for (row, source_row) in image
                .pixels
                .chunks_exact(image.width as usize * 4)
                .enumerate()
            {
                let start = (row + y as usize) * stride + x as usize * 4;
                let dest_row = &mut result.pixels[start..start + source_row.len()];
                for (target, rgb) in dest_row
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(source_row.as_chunks::<4>().0)
                {
                    let alpha = u32::from(rgb[3]);
                    if alpha == 255 {
                        *target = *rgb;
                    } else if alpha != 0 {
                        let foreground = alpha * 255;
                        let remainder = u32::from(target[3]) * (255 - alpha);
                        let total = foreground + remainder;
                        for channel in 0..3 {
                            target[channel] = ((u32::from(rgb[channel]) * foreground
                                + u32::from(target[channel]) * remainder
                                + total / 2)
                                / total) as u8;
                        }
                        target[3] = ((total + 127) / 255) as u8;
                    }
                }
            }
        }
        Ok(result)
    }

    /// Produce a Windows `CF_DIB` payload (40-byte `BITMAPINFOHEADER` + bottom-up 32bpp BGRA).
    ///
    /// When `fill_white_background` is true, translucent pixels are composited onto white
    /// (matching `DefaultClipboardCopyImageFillBackground`).
    pub fn to_bottom_up_bgra_dib(&self, fill_white_background: bool) -> CoreResult<Vec<u8>> {
        let pixel_bytes = checked_rgba_len(self.width, self.height)?;
        let total = 40usize
            .checked_add(pixel_bytes)
            .ok_or(CoreError::InvalidImage {
                width: self.width,
                height: self.height,
                reason: "DIB size overflow",
            })?;

        let mut out = Vec::with_capacity(total);
        // BITMAPINFOHEADER (40 bytes)
        out.extend_from_slice(&40u32.to_le_bytes()); // biSize
        out.extend_from_slice(&(self.width as i32).to_le_bytes()); // biWidth
        out.extend_from_slice(&(self.height as i32).to_le_bytes()); // biHeight > 0 => bottom-up
        out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
        out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // biSizeImage
        out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
        out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
        out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        let row_bytes = (self.width as usize) * 4;
        for y in (0..self.height as usize).rev() {
            let row = &self.pixels[y * row_bytes..(y + 1) * row_bytes];
            for px in row.as_chunks::<4>().0 {
                if fill_white_background {
                    let (r, g, b) = composite_over_white(px[0], px[1], px[2], px[3]);
                    out.extend_from_slice(&[b, g, r, 255]);
                } else {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
        }
        Ok(out)
    }

    /// Crop a sub-rectangle clamped to image bounds.
    pub fn crop(&self, rect: PixelRect) -> CoreResult<Self> {
        let x0 = rect.x.min(self.width);
        let y0 = rect.y.min(self.height);
        let x1 = rect.x.saturating_add(rect.width).min(self.width);
        let y1 = rect.y.saturating_add(rect.height).min(self.height);
        let w = x1.saturating_sub(x0);
        let h = y1.saturating_sub(y0);
        if w == 0 || h == 0 {
            return Err(CoreError::InvalidImage {
                width: w,
                height: h,
                reason: "crop region is empty",
            });
        }

        let mut out = Self::new(w, h)?;
        let src_stride = (self.width as usize) * 4;
        let dst_stride = (w as usize) * 4;
        for row in 0..h as usize {
            let src_start = ((y0 as usize + row) * src_stride) + (x0 as usize * 4);
            let dst_start = row * dst_stride;
            out.pixels[dst_start..dst_start + dst_stride]
                .copy_from_slice(&self.pixels[src_start..src_start + dst_stride]);
        }
        Ok(out)
    }

    /// Resize image using bilinear interpolation (used for thumbnails).
    pub fn resize_bilinear(&self, target_w: u32, target_h: u32) -> CoreResult<Self> {
        let mut out = Self::new(target_w, target_h)?;
        let sw = self.width as f64;
        let sh = self.height as f64;
        let tw = target_w as f64;
        let th = target_h as f64;

        for dy in 0..target_h {
            let sy = ((dy as f64 + 0.5) * sh / th) - 0.5;
            let y0 = sy.floor().clamp(0.0, sh - 1.0) as u32;
            let y1 = (y0 + 1).min(self.height - 1);
            let fy = sy - (y0 as f64);
            let fy = fy.clamp(0.0, 1.0);

            for dx in 0..target_w {
                let sx = ((dx as f64 + 0.5) * sw / tw) - 0.5;
                let x0 = sx.floor().clamp(0.0, sw - 1.0) as u32;
                let x1 = (x0 + 1).min(self.width - 1);
                let fx = (sx - (x0 as f64)).clamp(0.0, 1.0);

                let p00 = self.pixel_at(x0, y0);
                let p10 = self.pixel_at(x1, y0);
                let p01 = self.pixel_at(x0, y1);
                let p11 = self.pixel_at(x1, y1);

                let dst_idx = ((dy * target_w + dx) as usize) * 4;
                for c in 0..4 {
                    let top = (p00[c] as f64) * (1.0 - fx) + (p10[c] as f64) * fx;
                    let bot = (p01[c] as f64) * (1.0 - fx) + (p11[c] as f64) * fx;
                    let val = top * (1.0 - fy) + bot * fy;
                    out.pixels[dst_idx + c] = val.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Ok(out)
    }

    pub fn has_transparency(&self) -> bool {
        self.pixels.as_chunks::<4>().0.iter().any(|px| px[3] < 255)
    }

    fn pixel_at(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * self.width + x) as usize) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }
}

/// Result of encoding an image according to `TaskSettingsImage` (including Auto-JPEG fallback).
#[derive(Debug, Clone)]
pub struct EncodedImage {
    pub format: ImageFormat,
    pub bytes: Vec<u8>,
}

/// Encode image honoring PNG/JPEG/BMP settings and `ImageAutoUseJPEG` size fallback.
pub fn encode_with_settings(
    img: &RgbaImage,
    settings: &TaskSettingsImage,
) -> CoreResult<EncodedImage> {
    match settings.image_format {
        ImageFormat::Png | ImageFormat::Webp | ImageFormat::Gif => {
            // Note: PNG is Stohs's default lossless path; WebP/GIF file saving falls back to PNG
            // in stohs-core unless dedicated GIF/WebP encoders are wired.
            let png_bytes = encode_png(
                img,
                settings.image_png_bit_depth,
                settings.image_png_compression_level,
            )?;
            if settings.image_format == ImageFormat::Png && settings.image_auto_use_jpeg {
                let threshold_bytes = (settings.image_auto_use_jpeg_size.max(1) as usize) * 1024;
                if png_bytes.len() > threshold_bytes {
                    let jpg = if settings.image_auto_jpeg_quality {
                        encode_jpeg_under_limit(img, threshold_bytes, settings.image_jpeg_quality)?
                    } else {
                        encode_jpeg(img, settings.image_jpeg_quality)?
                    };
                    return Ok(EncodedImage {
                        format: ImageFormat::Jpeg,
                        bytes: jpg,
                    });
                }
            }
            Ok(EncodedImage {
                format: ImageFormat::Png,
                bytes: png_bytes,
            })
        }
        ImageFormat::Jpeg => Ok(EncodedImage {
            format: ImageFormat::Jpeg,
            bytes: encode_jpeg(img, settings.image_jpeg_quality)?,
        }),
        ImageFormat::Bmp => Ok(EncodedImage {
            format: ImageFormat::Bmp,
            bytes: encode_bmp(img, settings.image_bmp_bit_depth)?,
        }),
    }
}

pub fn encode_png(
    img: &RgbaImage,
    bit_depth: PngBitDepth,
    compression_level: i32,
) -> CoreResult<Vec<u8>> {
    let mut out = Vec::new();
    let use_24 = match bit_depth {
        PngBitDepth::Bit24 => true,
        PngBitDepth::Bit32 => false,
        PngBitDepth::Default | PngBitDepth::Automatic => !img.has_transparency(),
    };

    let mut encoder = png::Encoder::new(&mut out, img.width, img.height);
    encoder.set_depth(png::BitDepth::Eight);
    let compression = match compression_level {
        0 => png::Compression::NoCompression,
        1..=3 => png::Compression::Fastest,
        4..=6 => png::Compression::Balanced,
        _ => png::Compression::High,
    };
    encoder.set_compression(compression);

    if use_24 {
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder
            .write_header()
            .map_err(|e| CoreError::Png(e.to_string()))?;
        let mut rgb = Vec::with_capacity((img.width as usize) * (img.height as usize) * 3);
        for px in img.pixels.as_chunks::<4>().0 {
            let (r, g, b) = composite_over_white(px[0], px[1], px[2], px[3]);
            rgb.extend_from_slice(&[r, g, b]);
        }
        writer
            .write_image_data(&rgb)
            .map_err(|e| CoreError::Png(e.to_string()))?;
    } else {
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder
            .write_header()
            .map_err(|e| CoreError::Png(e.to_string()))?;
        writer
            .write_image_data(&img.pixels)
            .map_err(|e| CoreError::Png(e.to_string()))?;
    }

    Ok(out)
}

pub fn decode_image_file(path: &Path) -> CoreResult<RgbaImage> {
    let meta = path.metadata()?;
    if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES as u64 {
        return Err(CoreError::ImageDecode(
            "Expected a regular image file up to 256 MiB".into(),
        ));
    }
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    decode_image(&data)
}

pub fn decode_image(bytes: &[u8]) -> CoreResult<RgbaImage> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CoreError::ImageDecode(
            "The image file exceeds 256 MiB".into(),
        ));
    }
    let format = image::guess_format(bytes).map_err(|e| CoreError::ImageDecode(e.to_string()))?;
    if format == image::ImageFormat::Png {
        return decode_png(bytes);
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM);
    limits.max_image_height = Some(MAX_IMAGE_DIM);
    limits.max_alloc = Some(MAX_IMAGE_BYTES as u64);
    reader.limits(limits);
    let decoder = reader
        .into_decoder()
        .map_err(|e| CoreError::ImageDecode(e.to_string()))?;
    decode_checked(decoder)
}

pub fn decode_dib(bytes: &[u8]) -> CoreResult<RgbaImage> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(CoreError::ImageDecode(
            "The clipboard bitmap exceeds 256 MiB".into(),
        ));
    }
    use image::codecs::bmp::BmpDecoder;

    if let (Some([header_size @ (108 | 124), 0, 0, 0]), Some([3, 0, 0, 0])) =
        (bytes.get(..4), bytes.get(16..20))
        && let Some(&[b0, b1, b2, b3]) = bytes.get(32..36)
    {
        // V4/V5 embed the color masks. Provide the pixel offset explicitly to the BMP decoder.
        let colors = u32::from_le_bytes([b0, b1, b2, b3]);
        let offset = colors
            .saturating_mul(4)
            .saturating_add(u32::from(*header_size) + 14);
        let len = bytes.len() + 14;
        if offset as usize >= len {
            return Err(CoreError::ImageDecode(
                "Bitmap color table exceeds the clipboard data".into(),
            ));
        }
        let mut bmp = Vec::with_capacity(len);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(len as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&offset.to_le_bytes());
        bmp.extend_from_slice(bytes);
        let decoder =
            BmpDecoder::new(Cursor::new(bmp)).map_err(|e| CoreError::ImageDecode(e.to_string()))?;
        return decode_checked(decoder);
    }
    let decoder = BmpDecoder::new_without_file_header(Cursor::new(bytes))
        .map_err(|e| CoreError::ImageDecode(e.to_string()))?;
    decode_checked(decoder)
}

fn decode_checked(mut decoder: impl ImageDecoder) -> CoreResult<RgbaImage> {
    let (width, height) = decoder.dimensions();
    checked_rgba_len(width, height)?;
    let orientation = decoder
        .orientation()
        .map_err(|e| CoreError::ImageDecode(e.to_string()))?;
    let mut decoded = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| CoreError::ImageDecode(e.to_string()))?;
    decoded.apply_orientation(orientation);
    let rgba = decoded.into_rgba8();
    RgbaImage::from_rgba(rgba.width(), rgba.height(), rgba.into_raw())
}

pub fn decode_png(bytes: &[u8]) -> CoreResult<RgbaImage> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::ALPHA | png::Transformations::STRIP_16,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| CoreError::Png(e.to_string()))?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;
    let expected = checked_rgba_len(width, height)?;
    let out_size = reader
        .output_buffer_size()
        .ok_or_else(|| CoreError::Png("unknown PNG output buffer size".to_string()))?;
    if out_size > MAX_IMAGE_BYTES {
        return Err(CoreError::InvalidImage {
            width,
            height,
            reason: "PNG exceeds memory budget",
        });
    }
    let mut buf = vec![0u8; out_size];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| CoreError::Png(e.to_string()))?;
    let raw = &buf[..frame.buffer_size()];
    match frame.color_type {
        png::ColorType::Rgba => RgbaImage::from_rgba(width, height, raw.to_vec()),
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity(expected);
            for px in raw.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            RgbaImage::from_rgba(width, height, rgba)
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity(expected);
            for px in raw.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            RgbaImage::from_rgba(width, height, rgba)
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity(expected);
            for &g in raw {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
            RgbaImage::from_rgba(width, height, rgba)
        }
        png::ColorType::Indexed => Err(CoreError::Png(
            "unexpected indexed PNG after EXPAND".to_string(),
        )),
    }
}

pub fn encode_jpeg(img: &RgbaImage, quality: i32) -> CoreResult<Vec<u8>> {
    let q = quality.clamp(1, 100) as u8;
    let width_u16 = u16::try_from(img.width).map_err(|_| CoreError::InvalidImage {
        width: img.width,
        height: img.height,
        reason: "JPEG width exceeds u16::MAX",
    })?;
    let height_u16 = u16::try_from(img.height).map_err(|_| CoreError::InvalidImage {
        width: img.width,
        height: img.height,
        reason: "JPEG height exceeds u16::MAX",
    })?;

    let mut rgb = Vec::with_capacity((img.width as usize) * (img.height as usize) * 3);
    for px in img.pixels.as_chunks::<4>().0 {
        let (r, g, b) = composite_over_white(px[0], px[1], px[2], px[3]);
        rgb.extend_from_slice(&[r, g, b]);
    }

    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, q);
    encoder
        .encode(&rgb, width_u16, height_u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| CoreError::Jpeg(e.to_string()))?;
    Ok(out)
}

fn encode_jpeg_under_limit(img: &RgbaImage, limit_bytes: usize, max_q: i32) -> CoreResult<Vec<u8>> {
    let hi_start = max_q.clamp(70, 100);
    let best = encode_jpeg(img, hi_start)?;
    if best.len() <= limit_bytes {
        return Ok(best);
    }

    let mut lo = 70i32;
    let mut hi = hi_start;
    let mut chosen = encode_jpeg(img, lo)?;
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let candidate = encode_jpeg(img, mid)?;
        if candidate.len() <= limit_bytes {
            chosen = candidate;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    Ok(chosen)
}

/// Encode uncompressed Windows BMP (24-bit BGR or 32-bit BGRA).
pub fn encode_bmp(img: &RgbaImage, depth: BmpBitDepth) -> CoreResult<Vec<u8>> {
    let use_32 = match depth {
        BmpBitDepth::Bit32 => true,
        BmpBitDepth::Bit24 => false,
        BmpBitDepth::Automatic => img.has_transparency(),
    };
    let w = img.width as usize;
    let h = img.height as usize;

    let (bpp, row_stride) = if use_32 {
        (32u16, w * 4)
    } else {
        let raw_row = w * 3;
        (24u16, (raw_row + 3) & !3)
    };

    let image_size = row_stride.checked_mul(h).ok_or(CoreError::InvalidImage {
        width: img.width,
        height: img.height,
        reason: "BMP size overflow",
    })?;
    let file_size = 14usize
        .checked_add(40)
        .and_then(|s| s.checked_add(image_size))
        .ok_or(CoreError::InvalidImage {
            width: img.width,
            height: img.height,
            reason: "BMP file size overflow",
        })?;

    let mut out = Vec::with_capacity(file_size);
    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(img.width as i32).to_le_bytes());
    out.extend_from_slice(&(img.height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&bpp.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    let src_stride = w * 4;
    for y in (0..h).rev() {
        let row = &img.pixels[y * src_stride..(y + 1) * src_stride];
        if use_32 {
            for px in row.as_chunks::<4>().0 {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        } else {
            let start_len = out.len();
            for px in row.as_chunks::<4>().0 {
                let (r, g, b) = composite_over_white(px[0], px[1], px[2], px[3]);
                out.extend_from_slice(&[b, g, r]);
            }
            let written = out.len() - start_len;
            out.extend(std::iter::repeat_n(0, row_stride.saturating_sub(written)));
        }
    }

    Ok(out)
}

/// Generate a thumbnail resized cleanly keeping aspect ratio when `height == 0` or `width == 0`.
pub fn generate_thumbnail(
    img: &RgbaImage,
    target_w: i32,
    target_h: i32,
    check_size: bool,
) -> CoreResult<Option<RgbaImage>> {
    if target_w <= 0 && target_h <= 0 {
        return Ok(None);
    }

    let (w, h) = match (target_w > 0, target_h > 0) {
        (true, true) => (target_w as u32, target_h as u32),
        (true, false) => {
            let w = target_w as u32;
            let h = (((u64::from(w) * u64::from(img.height)) + u64::from(img.width) / 2)
                / u64::from(img.width))
            .max(1) as u32;
            (w, h)
        }
        (false, true) => {
            let h = target_h as u32;
            let w = (((u64::from(h) * u64::from(img.width)) + u64::from(img.height) / 2)
                / u64::from(img.height))
            .max(1) as u32;
            (w, h)
        }
        (false, false) => unreachable!(),
    };

    if check_size && img.width <= w && img.height <= h {
        return Ok(None);
    }

    img.resize_bilinear(w, h).map(Some)
}

pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    write_output(path, bytes, true)
}

pub fn write_new_bytes_atomic(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    write_output(path, bytes, false)
}

fn write_output(path: &Path, bytes: &[u8], overwrite: bool) -> CoreResult<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    if overwrite {
        staged.persist(path).map_err(|err| err.error)?;
    } else {
        staged.persist_noclobber(path).map_err(|err| {
            if err.error.kind() == ErrorKind::AlreadyExists {
                CoreError::FileAlreadyExists(path.display().to_string())
            } else {
                err.error.into()
            }
        })?;
    }
    Ok(())
}

fn checked_rgba_len(width: u32, height: u32) -> CoreResult<usize> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
        return Err(CoreError::InvalidImage {
            width,
            height,
            reason: "dimension out of allowed range 1..=32768",
        });
    }
    let bytes = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|px| px.checked_mul(4))
        .ok_or(CoreError::InvalidImage {
            width,
            height,
            reason: "pixel buffer byte count overflow",
        })?;
    if bytes > MAX_IMAGE_BYTES {
        return Err(CoreError::InvalidImage {
            width,
            height,
            reason: "pixel buffer exceeds 256 MiB limit",
        });
    }
    Ok(bytes)
}

fn composite_over_white(r: u8, g: u8, b: u8, a: u8) -> (u8, u8, u8) {
    if a == 255 {
        return (r, g, b);
    }
    if a == 0 {
        return (255, 255, 255);
    }
    let alpha = u16::from(a);
    let inv = 255 - alpha;
    let mix = |c: u8| -> u8 { ((u16::from(c) * alpha + 255 * inv + 127) / 255) as u8 };
    (mix(r), mix(g), mix(b))
}
