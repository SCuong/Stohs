//! Photo Editor adjustments ported from the GPL Stohs C# Adjustments and ColorMath.
use crate::image_io::RgbaImage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhotoBrightnessContrast {
    pub brightness: i16,
    pub contrast: i16,
    pub legacy: bool,
}

impl PhotoBrightnessContrast {
    /// Lookup table for the GPL C# Photo Editor's brightness/contrast adjustment.
    fn channel_curve(self) -> [f32; 256] {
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
            ((adjusted - 0.5) * factor + 0.5).clamp(0.0, 1.0)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoAdjustment {
    BrightnessContrast(PhotoBrightnessContrast),
    Exposure {
        stops_hundredths: i16,
        offset_ten_thousandths: i16,
        gamma_hundredths: u16,
    },
    Posterize(u8),
    Threshold(u8),
    Desaturate,
    Invert,
}

impl PhotoAdjustment {
    pub fn prepare(self) -> PreparedPhotoAdjustment {
        let curve = match self {
            Self::BrightnessContrast(settings) => settings.channel_curve(),
            Self::Exposure {
                stops_hundredths,
                offset_ten_thousandths,
                gamma_hundredths,
            } => {
                let exposure = (f32::from(stops_hundredths) / 100.0).exp2();
                let offset = f32::from(offset_ten_thousandths) / 10_000.0;
                let inverse_gamma = 100.0 / f32::from(gamma_hundredths.max(1));
                std::array::from_fn(|i| {
                    let linear = (i as f32 / 255.0).powf(2.2);
                    (linear * exposure + offset)
                        .max(0.0)
                        .powf(1.0 / 2.2)
                        .clamp(0.0, 1.0)
                        .powf(inverse_gamma)
                })
            }
            _ => [0.0; 256],
        };
        PreparedPhotoAdjustment {
            adjustment: self,
            curve,
        }
    }

    pub fn apply(self, image: &mut RgbaImage) {
        let prepared = self.prepare();
        for pixel in image.pixels.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            if alpha == 0 {
                continue;
            }
            let mut premultiplied = *pixel;
            for channel in &mut premultiplied[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
            prepared.apply_premultiplied(&mut premultiplied);
            for (channel, value) in pixel[..3].iter_mut().zip(premultiplied) {
                *channel = ((u16::from(value) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

pub struct PreparedPhotoAdjustment {
    adjustment: PhotoAdjustment,
    curve: [f32; 256],
}

impl PreparedPhotoAdjustment {
    /// Applies the same alpha-aware transform to the canvas preview and the committed pixels.
    pub fn apply_premultiplied(&self, pixel: &mut [u8; 4]) {
        let alpha = f32::from(pixel[3]);
        if alpha == 0.0 {
            return;
        }
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|v| (f32::from(v) / alpha).min(1.0));
        let luminance = || 0.299 * r + 0.587 * g + 0.114 * b;
        let output = match self.adjustment {
            PhotoAdjustment::BrightnessContrast(_) | PhotoAdjustment::Exposure { .. } => {
                [r, g, b].map(|v| self.curve[(v * 255.0).round() as usize])
            }
            PhotoAdjustment::Posterize(levels) => {
                let intervals = f32::from(levels.max(2) - 1);
                [r, g, b].map(|v| (v * intervals).round_ties_even() / intervals)
            }
            PhotoAdjustment::Threshold(level) => {
                [if luminance() >= f32::from(level) / 255.0 {
                    1.0
                } else {
                    0.0
                }; 3]
            }
            PhotoAdjustment::Desaturate => [luminance(); 3],
            PhotoAdjustment::Invert => [1.0 - r, 1.0 - g, 1.0 - b],
        };
        pixel[..3].copy_from_slice(&output.map(|v| (v.clamp(0.0, 1.0) * alpha).round() as u8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_adjustments_match_photo_editor_reference_pixels() {
        let fixture = [0, 191, 255, 255];
        for (adjustment, pixel) in [
            (
                PhotoAdjustment::BrightnessContrast(PhotoBrightnessContrast {
                    brightness: 60,
                    contrast: 0,
                    legacy: true,
                }),
                [51, 242, 255, 255],
            ),
            (
                PhotoAdjustment::BrightnessContrast(PhotoBrightnessContrast {
                    brightness: 60,
                    contrast: 0,
                    legacy: false,
                }),
                [0, 227, 255, 255],
            ),
            (
                PhotoAdjustment::Exposure {
                    stops_hundredths: 100,
                    offset_ten_thousandths: 0,
                    gamma_hundredths: 100,
                },
                [0, 255, 255, 255],
            ),
            (PhotoAdjustment::Posterize(4), [0, 170, 255, 255]),
            (PhotoAdjustment::Threshold(128), [255; 4]),
            (PhotoAdjustment::Threshold(160), [0, 0, 0, 255]),
            (PhotoAdjustment::Desaturate, [141, 141, 141, 255]),
        ] {
            let mut actual = fixture;
            adjustment.prepare().apply_premultiplied(&mut actual);
            assert_eq!(actual, pixel, "{adjustment:?}");
        }
    }

    #[test]
    fn applying_and_previewing_preserve_alpha_and_agree() {
        let mut actual = RgbaImage {
            width: 2,
            height: 1,
            pixels: vec![57, 121, 203, 127, 11, 22, 33, 0],
        };
        PhotoAdjustment::Posterize(4).apply(&mut actual);
        assert_eq!(actual.pixels, [84, 84, 171, 127, 11, 22, 33, 0]);
        let mut preview = [28, 60, 101, 127];
        PhotoAdjustment::Posterize(4)
            .prepare()
            .apply_premultiplied(&mut preview);
        assert_eq!(preview, [42, 42, 85, 127]);
    }
}
