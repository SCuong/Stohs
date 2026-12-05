//! The pixel transforms and preset fields are based on the GPL Stohs/ShareX C# implementations.

use serde_json::Value;

use crate::config::TaskSettingsImage;
use crate::image_io::{PixelRect, RgbaImage};
use crate::{CoreError, CoreResult};

pub enum Effect {
    Inverse,
    Alpha {
        scale: f32,
        add: f32,
    },
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    Saturation(f32),
    Sepia(f32),
    BlackWhite,
    Gamma(f32),
    PhotoBrightnessContrast(PhotoBrightnessContrast),
    ColorMatrix([[f32; 5]; 4]),
    ReplaceColor {
        source: Option<[u8; 4]>,
        target: [u8; 4],
        threshold: i64,
    },
    SelectiveColor {
        light: [u8; 4],
        dark: [u8; 4],
        levels: usize,
    },
    Flip {
        horizontal: bool,
        vertical: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhotoBrightnessContrast {
    pub brightness: i16,
    pub contrast: i16,
    pub legacy: bool,
}

impl PhotoBrightnessContrast {
    /// Lookup table for the GPL C# Photo Editor's brightness/contrast adjustment.
    pub fn channel_lut(self) -> [u8; 256] {
        let brightness = f32::from(self.brightness.clamp(-150, 150)) / 150.0;
        let contrast = f32::from(self.contrast.clamp(-50, 100)) / 100.0;
        let factor = if contrast >= 0.0 {
            1.0 / (1.0 - contrast * 0.99).max(0.01)
        } else {
            1.0 + contrast
        };
        std::array::from_fn(|index| {
            let pixel = index as f32 / 255.0;
            let adjusted = if self.legacy {
                pixel + brightness * 0.5
            } else if brightness >= 0.0 {
                1.0 - (1.0 - pixel).powf(1.0 + brightness * 1.5)
            } else {
                pixel.powf(1.0 - brightness * 1.5)
            };
            (((adjusted - 0.5) * factor + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
        })
    }
}

impl Effect {
    fn from_legacy(name: &str, entry: &Value) -> CoreResult<Self> {
        let number =
            |field: &str, default| entry[field].as_f64().map_or(default, |value| value as f32);
        let strength = || number("Value", 1.0);
        Ok(match name {
            "Inverse" => Self::Inverse,
            "Alpha" => Self::Alpha {
                scale: strength(),
                add: number("Addition", 0.0),
            },
            "Brightness" => Self::Brightness(number("Value", 0.0)),
            "Contrast" => Self::Contrast(strength()),
            "Grayscale" => Self::Grayscale(strength()),
            "Saturation" => Self::Saturation(strength()),
            "Sepia" => Self::Sepia(strength()),
            "BlackWhite" => Self::BlackWhite,
            "Gamma" => Self::Gamma(strength()),
            "MatrixColor" => {
                let keys = [
                    ["Rr", "Rg", "Rb", "Ra", "Ro"],
                    ["Gr", "Gg", "Gb", "Ga", "Go"],
                    ["Br", "Bg", "Bb", "Ba", "Bo"],
                    ["Ar", "Ag", "Ab", "Aa", "Ao"],
                ];
                Self::ColorMatrix(std::array::from_fn(|row| {
                    std::array::from_fn(|column| {
                        number(keys[row][column], if row == column { 1.0 } else { 0.0 })
                    })
                }))
            }
            "Polaroid" => Self::ColorMatrix([
                [1.438, -0.122, -0.016, 0.0, -0.03],
                [-0.062, 1.378, -0.016, 0.0, 0.05],
                [-0.062, -0.122, 1.483, 0.0, -0.02],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ]),
            "Hue" => {
                let [r, g, b] = [0.212671, 0.715160, 0.072169];
                let (s, c) = number("Angle", 0.0).to_radians().sin_cos();
                let mix = 1.0 - c;
                Self::ColorMatrix([
                    [
                        r * (mix - s) + c,
                        g * (mix - s),
                        b * mix + (1.0 - b) * s,
                        0.0,
                        0.0,
                    ],
                    [
                        r * mix + 0.143 * s,
                        g * mix + c + 0.14 * s,
                        b * mix - 0.283 * s,
                        0.0,
                        0.0,
                    ],
                    [
                        r * mix - (1.0 - r) * s,
                        g * (mix + s),
                        b * (mix + s) + c,
                        0.0,
                        0.0,
                    ],
                    [0.0, 0.0, 0.0, 1.0, 0.0],
                ])
            }
            "Colorize" => {
                let [red, green, blue, _] =
                    legacy_color(&entry["Color"], [255, 0, 0, 255])?.map(|v| f32::from(v) / 255.0);
                let strength = number("Value", 0.0);
                Self::ColorMatrix([
                    [
                        1.0 - strength + strength * red * 0.212671,
                        strength * red * 0.715160,
                        strength * red * 0.072169,
                        0.0,
                        0.0,
                    ],
                    [
                        strength * green * 0.212671,
                        1.0 - strength + strength * green * 0.715160,
                        strength * green * 0.072169,
                        0.0,
                        0.0,
                    ],
                    [
                        strength * blue * 0.212671,
                        strength * blue * 0.715160,
                        1.0 - strength + strength * blue * 0.072169,
                        0.0,
                        0.0,
                    ],
                    [0.0, 0.0, 0.0, 1.0, 0.0],
                ])
            }
            "ReplaceColor" => Self::ReplaceColor {
                source: if entry["AutoSourceColor"].as_bool() == Some(true) {
                    None
                } else {
                    Some(legacy_color(&entry["SourceColor"], [255; 4])?)
                },
                target: legacy_color(&entry["TargetColor"], [0; 4])?,
                threshold: entry["Threshold"].as_i64().unwrap_or_default(),
            },
            "SelectiveColor" => Self::SelectiveColor {
                light: legacy_color(&entry["LightColor"], [255; 4])?,
                dark: legacy_color(&entry["DarkColor"], [0, 0, 0, 255])?,
                levels: entry["PaletteSize"].as_i64().unwrap_or(10).clamp(2, 100) as usize,
            },
            "Flip" => Self::Flip {
                horizontal: entry["Horizontally"].as_bool().unwrap_or_default(),
                vertical: entry["Vertically"].as_bool().unwrap_or_default(),
            },
            _ => {
                return Err(CoreError::InvalidConfig(format!(
                    "The image effect {name} is not supported"
                )));
            }
        })
    }

    pub fn apply(self, image: &mut RgbaImage) {
        if let Self::Flip {
            horizontal,
            vertical,
        } = self
        {
            let stride = image.width as usize * 4;
            if horizontal {
                for row in image.pixels.chunks_exact_mut(stride) {
                    row.as_chunks_mut::<4>().0.reverse();
                }
            }
            if vertical {
                let half = image.height as usize / 2;
                let (upper, lower) = image.pixels.split_at_mut(half * stride);
                for (start, end) in upper
                    .chunks_exact_mut(stride)
                    .zip(lower.chunks_exact_mut(stride).rev())
                {
                    start.swap_with_slice(end);
                }
            }
            return;
        }

        if let Self::ReplaceColor {
            source,
            mut target,
            threshold,
        } = self
        {
            let Some(source) = source.or_else(|| image.pixels.first_chunk::<4>().copied()) else {
                return;
            };
            if target[3] == 0 {
                target = [0; 4];
            }
            for pixel in image.pixels.as_chunks_mut::<4>().0 {
                let matches = if threshold == 0 {
                    *pixel == source
                } else {
                    let distance: i64 = (0..3)
                        .map(|i| i64::from(pixel[i].abs_diff(source[i])))
                        .sum();
                    distance <= threshold
                };
                if matches {
                    *pixel = target;
                }
            }
            return;
        }
        if let Self::SelectiveColor {
            light,
            dark,
            levels,
        } = self
        {
            apply_selective_color(image, light, dark, levels);
            return;
        }

        let lut: [u8; 256] = match self {
            Self::Gamma(value) => {
                let exponent = 1.0 / f64::from(value.clamp(0.1, 5.0));
                std::array::from_fn(|i| {
                    (255.0 * (i as f64 / 255.0).powf(exponent)).round_ties_even() as u8
                })
            }
            Self::PhotoBrightnessContrast(settings) => settings.channel_lut(),
            _ => [0; 256],
        };
        let byte = |value: f32| value.round() as u8;
        for pixel in image.pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = pixel.map(f32::from);
            let luminance = || r * 0.212671 + g * 0.715160 + b * 0.072169;
            match self {
                Self::Inverse => {
                    *pixel = [255 - pixel[0], 255 - pixel[1], 255 - pixel[2], pixel[3]];
                }
                Self::Alpha { scale, add } => {
                    pixel[3] = byte(a * scale + add * 255.0);
                }
                Self::Brightness(value) => {
                    pixel[..3].copy_from_slice(&[r, g, b].map(|c| byte(c + value * 255.0)))
                }
                Self::Contrast(value) => {
                    pixel[..3].copy_from_slice(&[r, g, b].map(|c| byte(c * value)))
                }
                Self::Grayscale(value) => pixel[..3].fill(byte(luminance() * value)),
                Self::Saturation(value) => {
                    let gray = luminance() * (1.0 - value);
                    pixel[..3].copy_from_slice(&[r, g, b].map(|c| byte(c * value + gray)));
                }
                Self::Sepia(value) => {
                    pixel[..3].copy_from_slice(&[
                        byte((r * 0.393 + g * 0.769 + b * 0.189) * value),
                        byte((r * 0.349 + g * 0.686 + b * 0.168) * value),
                        byte((r * 0.272 + g * 0.534 + b * 0.131) * value),
                    ]);
                }
                Self::BlackWhite => pixel[..3].fill(byte((r + g + b) * 1.5 - 255.0)),
                Self::Gamma(_) | Self::PhotoBrightnessContrast(_) => pixel[..3]
                    .iter_mut()
                    .for_each(|channel| *channel = lut[usize::from(*channel)]),
                Self::ColorMatrix(matrix) => {
                    let output = matrix.map(|[red, green, blue, alpha, offset]| {
                        r * red + g * green + b * blue + a * alpha + 255.0 * offset
                    });
                    *pixel = output.map(byte);
                    if (1..255).contains(&pixel[3]) {
                        // Skia's 8-bit color filter rounds premultiplied channels before readback.
                        let scale = f32::from(pixel[3]) / 255.0;
                        for i in 0..3 {
                            pixel[i] =
                                byte(f32::from(byte(output[i].clamp(0.0, 255.0) * scale)) / scale);
                        }
                    }
                }
                Self::Flip { .. } | Self::ReplaceColor { .. } | Self::SelectiveColor { .. } => {}
            }
            if pixel[3] == 0 {
                pixel.fill(0);
            }
        }
    }
}

fn legacy_color(value: &Value, default: [u8; 4]) -> CoreResult<[u8; 4]> {
    if value.is_null() {
        return Ok(default);
    }
    if let Some(spec) = value.as_str() {
        let spec = spec.trim();
        if spec.eq_ignore_ascii_case("Transparent") || spec.is_empty() {
            return Ok([0; 4]);
        }
        if let Some((_, [red, green, blue])) = crate::named_colors::NAMED_COLORS
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(spec))
        {
            return Ok([*red, *green, *blue, 255]);
        }
        if let Ok(channels) = spec
            .split(',')
            .map(|part| part.trim().parse::<u8>())
            .collect::<Result<Vec<_>, _>>()
        {
            match channels.as_slice() {
                [red, green, blue] => return Ok([*red, *green, *blue, 255]),
                [alpha, red, green, blue] => return Ok([*red, *green, *blue, *alpha]),
                _ => {}
            }
        }
    }
    Err(CoreError::InvalidConfig(
        "A preset contains an unsupported color".into(),
    ))
}

fn perceived_brightness([red, green, blue, _]: [u8; 4]) -> u8 {
    let [red, green, blue] = [red, green, blue].map(f64::from);
    (0.299 * red * red + 0.587 * green * green + 0.114 * blue * blue).sqrt() as u8
}

fn apply_selective_color(image: &mut RgbaImage, light: [u8; 4], dark: [u8; 4], levels: usize) {
    let mut palette = Vec::with_capacity(levels);
    let mut seen = [false; 256];
    for level in 0..levels {
        let amount = level as f32 / (levels - 1) as f32;
        let color = std::array::from_fn(|i| {
            let light = f32::from(light[i]);
            (light + (f32::from(dark[i]) - light) * amount) as u8
        });
        let brightness = perceived_brightness(color);
        if !seen[usize::from(brightness)] {
            seen[usize::from(brightness)] = true;
            palette.push((brightness, color));
        }
    }
    let lookup: [[u8; 4]; 256] = std::array::from_fn(|brightness| {
        // C# chooses the later palette entry when brightness distances tie.
        palette
            .iter()
            .rev()
            .min_by_key(|(value, _)| value.abs_diff(brightness as u8))
            .map_or(light, |(_, color)| *color)
    });
    for pixel in image.pixels.as_chunks_mut::<4>().0 {
        if pixel[3] != 0 {
            let color = lookup[usize::from(perceived_brightness(*pixel))];
            pixel[..3].copy_from_slice(&color[..3]);
        }
    }
}

enum PreparedEffect {
    Pixel(Effect),
    Crop(PixelRect),
}

fn crop_margins(margin: &Value) -> CoreResult<[u32; 4]> {
    let invalid = || CoreError::InvalidConfig("Crop margins require one or four integers".into());
    let margins = match margin {
        Value::Null => [0; 4],
        Value::String(text) => {
            let values = text
                .split([',', ';'])
                .map(|part| part.trim().parse::<i32>().map_err(|_| invalid()))
                .collect::<CoreResult<Vec<_>>>()?;
            match values.as_slice() {
                [all] => [*all; 4],
                &[left, top, right, bottom] => [left, top, right, bottom],
                _ => return Err(invalid()),
            }
        }
        Value::Object(fields) => {
            let mut result = [0; 4];
            for (index, name) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                if let Some(value) = fields.get(*name) {
                    result[index] = value
                        .as_i64()
                        .and_then(|number| i32::try_from(number).ok())
                        .ok_or_else(invalid)?;
                }
            }
            result
        }
        _ => return Err(invalid()),
    };
    if margins.iter().any(|&margin| margin < 0) {
        return Ok([0; 4]);
    }
    Ok(margins.map(|margin| margin as u32))
}

pub fn selected_preset(settings: &TaskSettingsImage) -> Option<usize> {
    let count = settings.image_effect_presets.len();
    if count > 0
        && settings.use_random_image_effect
        && let Ok(value) = getrandom::u64()
    {
        return Some((value % count as u64) as usize);
    }
    usize::try_from(settings.selected_image_effect_preset)
        .ok()
        .filter(|index| *index < count)
}

pub fn apply_preset(image: &mut RgbaImage, preset: &Value) -> CoreResult<()> {
    let Some(entries) = preset.get("Effects").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let entries = entries
        .as_array()
        .ok_or_else(|| CoreError::InvalidConfig("The preset effect list is invalid".into()))?;
    // Validate the entire sequence first so an unsupported effect cannot partially change the image.
    let mut effects = Vec::with_capacity(entries.len());
    let (mut width, mut height) = (image.width, image.height);
    for entry in entries
        .iter()
        .filter(|entry| entry["Enabled"].as_bool() != Some(false))
    {
        let name = entry["$type"]
            .as_str()
            .and_then(|qualified| qualified.split(',').next())
            .and_then(|qualified| qualified.rsplit('.').next())
            .ok_or_else(|| CoreError::InvalidConfig("A preset effect has no type".into()))?;
        if name == "Crop" {
            let [left, top, right, bottom] = crop_margins(&entry["Margin"])?;
            if [left, top, right, bottom] == [0; 4] {
                continue;
            }
            width = width.saturating_sub(left).saturating_sub(right);
            height = height.saturating_sub(top).saturating_sub(bottom);
            if width == 0 || height == 0 {
                return Err(CoreError::InvalidConfig(
                    "Crop margins remove the entire image".into(),
                ));
            }
            effects.push(PreparedEffect::Crop(PixelRect {
                x: left,
                y: top,
                width,
                height,
            }));
        } else {
            effects.push(PreparedEffect::Pixel(Effect::from_legacy(name, entry)?));
        }
    }
    for effect in effects {
        match effect {
            PreparedEffect::Pixel(effect) => effect.apply(image),
            PreparedEffect::Crop(rect) => {
                let source_stride = image.width as usize * 4;
                let cropped_stride = rect.width as usize * 4;
                for row in 0..rect.height as usize {
                    let start = (rect.y as usize + row) * source_stride + rect.x as usize * 4;
                    image
                        .pixels
                        .copy_within(start..start + cropped_stride, row * cropped_stride);
                }
                image.pixels.truncate(cropped_stride * rect.height as usize);
                image.width = rect.width;
                image.height = rect.height;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn photo_brightness_uses_the_legacy_offset_and_the_modern_curve() {
        let modern = PhotoBrightnessContrast {
            brightness: 60,
            ..Default::default()
        };
        let legacy = PhotoBrightnessContrast {
            legacy: true,
            ..modern
        };
        assert_eq!(PhotoBrightnessContrast::default().channel_lut()[191], 191);
        assert_eq!(legacy.channel_lut()[191], 242);
        assert_eq!(modern.channel_lut()[191], 227);
        assert_eq!(modern.channel_lut()[0], 0);
        assert_eq!(modern.channel_lut()[255], 255);
    }
    #[test]
    fn legacy_color_matrices_preserve_column_order_and_normalized_offsets() -> CoreResult<()> {
        for (name, fields, expected) in [
            (
                "MatrixColor",
                serde_json::json!({"Rr":0,"Rb":1,"Br":1,"Bb":0,"Ao":-0.25}),
                [200, 150, 100, 191],
            ),
            ("Hue", serde_json::json!({"Angle":90}), [200, 122, 186, 255]),
            ("Polaroid", serde_json::json!({}), [115, 210, 255, 255]),
        ] {
            let mut image = RgbaImage {
                width: 1,
                height: 1,
                pixels: vec![100, 150, 200, 255],
            };
            Effect::from_legacy(name, &fields)?.apply(&mut image);
            assert_eq!(image.pixels, expected, "{name}");
        }
        Ok(())
    }

    #[test]
    fn legacy_colorize_replace_and_palette_match_csharp_pixels() -> CoreResult<()> {
        let fixture = vec![
            100, 150, 200, 255, 100, 152, 202, 255, 100, 152, 205, 255, 100, 150, 200, 128,
        ];
        for (name, settings, expected) in [
            (
                "Colorize",
                serde_json::json!({"Color":"128, 20, 40, 60","Value":1.0}),
                [
                    11, 22, 34, 255, 11, 23, 34, 255, 11, 23, 34, 255, 12, 22, 34, 128,
                ],
            ),
            (
                "ReplaceColor",
                serde_json::json!({"AutoSourceColor":true,"TargetColor":"7, 22, 41","Threshold":5}),
                [
                    7, 22, 41, 255, 7, 22, 41, 255, 100, 152, 205, 255, 7, 22, 41, 255,
                ],
            ),
            (
                "SelectiveColor",
                serde_json::json!({"LightColor":"White","DarkColor":"Black","PaletteSize":3}),
                [
                    127, 127, 127, 255, 127, 127, 127, 255, 127, 127, 127, 255, 127, 127, 127, 128,
                ],
            ),
        ] {
            let mut image = RgbaImage {
                width: 4,
                height: 1,
                pixels: fixture.clone(),
            };
            Effect::from_legacy(name, &settings)?.apply(&mut image);
            assert_eq!(image.pixels, expected, "{name}");
        }
        Ok(())
    }

    #[test]
    fn legacy_preset_maintains_order_alpha_and_disabled_effects() -> CoreResult<()> {
        let mut image = RgbaImage::from_rgba(2, 1, vec![12, 50, 100, 128, 112, 70, 50, 255])?;
        let preset = json!({"Effects": [
            {"$type": "Stohs.ImageEffectsLib.Inverse, Stohs.ImageEffectsLib"},
            {"$type": "Stohs.ImageEffectsLib.Flip, Stohs.ImageEffectsLib", "Horizontally": true},
            {"$type": "CustomEffect", "Enabled": false},
            {"$type": "Stohs.ImageEffectsLib.Alpha, Stohs.ImageEffectsLib", "Value": 0.5}
        ]});
        apply_preset(&mut image, &preset)?;
        assert_eq!(image.pixels, [143, 185, 205, 128, 243, 205, 155, 64]);
        let unchanged = image.clone();
        let invalid = json!({"Effects": [{"$type": "Inverse"}, {"$type": "UnknownEffect"}]});
        assert!(apply_preset(&mut image, &invalid).is_err());
        assert_eq!(image, unchanged);
        Ok(())
    }

    #[test]
    fn legacy_crops_preserve_order_and_validate_the_full_chain() -> CoreResult<()> {
        let pixels = (1..=6).flat_map(|red| [red, 20, 30, 255]).collect();
        let mut image = RgbaImage::from_rgba(3, 2, pixels)?;
        let original = image.clone();
        let invalid = json!({"Effects": [
            {"$type": "Inverse"},
            {"$type": "Crop", "Margin": "1, 0, 0, 0"},
            {"$type": "Crop", "Margin": {"Right": 2}}
        ]});
        assert!(apply_preset(&mut image, &invalid).is_err());
        assert_eq!(image, original);
        let valid = json!({"Effects": [
            {"$type": "Flip", "Horizontally": true},
            {"$type": "Crop", "Margin": "1; 0; 0; 0"},
            {"$type": "Crop", "Margin": {"Bottom": 1}}
        ]});
        apply_preset(&mut image, &valid)?;
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, [2, 20, 30, 255, 1, 20, 30, 255]);
        Ok(())
    }
}
