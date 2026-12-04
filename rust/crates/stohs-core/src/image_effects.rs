//! The pixel transforms and preset fields are based on the GPL Stohs/ShareX C# implementations.

use serde_json::Value;

use crate::config::TaskSettingsImage;
use crate::image_io::RgbaImage;
use crate::{CoreError, CoreResult};

pub enum Effect {
    Inverse,
    Alpha { scale: f32, add: f32 },
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    Saturation(f32),
    Sepia(f32),
    BlackWhite,
    Gamma(f32),
    PhotoBrightnessContrast(PhotoBrightnessContrast),
    Flip { horizontal: bool, vertical: bool },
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
    fn from_legacy(entry: &Value) -> CoreResult<Self> {
        let name = entry["$type"]
            .as_str()
            .and_then(|qualified| qualified.split(',').next())
            .and_then(|qualified| qualified.rsplit('.').next())
            .ok_or_else(|| CoreError::InvalidConfig("A preset effect has no type".into()))?;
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
                Self::Flip { .. } => {}
            }
            if pixel[3] == 0 {
                pixel.fill(0);
            }
        }
    }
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
    let effects = entries
        .iter()
        .filter(|entry| entry["Enabled"].as_bool() != Some(false))
        .map(Effect::from_legacy)
        .collect::<CoreResult<Vec<_>>>()?;
    for effect in effects {
        effect.apply(image);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn photo_brightness_uses_the_legacy_offset_and_the_modern_curve() {
        use super::PhotoBrightnessContrast;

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
    use serde_json::json;

    use super::*;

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
}
