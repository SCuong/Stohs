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
pub struct PhotoLevels {
    pub input_black: u8,
    pub input_white: u8,
    pub gamma_hundredths: u16,
    pub output_black: u8,
    pub output_white: u8,
}

impl Default for PhotoLevels {
    fn default() -> Self {
        Self {
            input_black: 0,
            input_white: 255,
            gamma_hundredths: 100,
            output_black: 0,
            output_white: 255,
        }
    }
}

impl PhotoLevels {
    fn map(self, index: usize) -> f32 {
        let input_black = f32::from(self.input_black);
        let output_black = f32::from(self.output_black);
        let input_range = (f32::from(self.input_white) - input_black).max(1.0);
        let output_range = f32::from(self.output_white) - output_black;
        let normalized = ((index as f32 - input_black) / input_range).clamp(0.0, 1.0);
        let gamma = f32::from(self.gamma_hundredths.max(1)) / 100.0;
        (output_black + normalized.powf(1.0 / gamma) * output_range) / 255.0
    }

    pub fn set_auto_input_range(&mut self, histogram: &[u32; 256]) {
        let total: u32 = histogram.iter().sum();
        let cutoff = (total as f32 * 0.001) as u32;
        let mut accumulated = 0;
        let low = histogram.iter().position(|count| {
            accumulated += count;
            accumulated > cutoff
        });
        accumulated = 0;
        let high = histogram.iter().rposition(|count| {
            accumulated += count;
            accumulated > cutoff
        });
        (self.input_black, self.input_white) = match (low, high) {
            (Some(low), Some(high)) if low < high => (low as u8, high as u8),
            _ => (0, 255),
        };
    }
}

pub type PhotoHistogram = [[u32; 256]; 4];

pub fn photo_histogram(image: &RgbaImage) -> PhotoHistogram {
    let mut result = [[0; 256]; 4];
    let step =
        ((f64::from(image.width) * f64::from(image.height) / 1_000_000.0).sqrt() as usize).max(1);
    if image.width == 0 {
        return result;
    }
    for row in image
        .pixels
        .chunks_exact(image.width as usize * 4)
        .step_by(step)
    {
        for pixel in row.as_chunks::<4>().0.iter().step_by(step) {
            if pixel[3] == 0 {
                continue;
            }
            let alpha = u16::from(pixel[3]);
            let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|channel| {
                f32::from((u16::from(channel) * alpha + 127) / 255) / f32::from(alpha)
            });
            for (counts, channel) in result.iter_mut().zip([luminance(r, g, b), r, g, b]) {
                counts[(channel.clamp(0.0, 1.0) * 255.0) as usize] += 1;
            }
        }
    }
    result
}

fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let light = (max + min) / 2.0;
    let spread = max - min;
    if spread < 1e-6 {
        return (0.0, 0.0, light);
    }
    let saturation = if light > 0.5 {
        spread / (2.0 - max - min)
    } else {
        spread / (max + min)
    };
    let hue = if max == r {
        (g - b) / spread + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    (hue * 60.0, saturation, light)
}

fn hsl_to_rgb(hue: f32, saturation: f32, light: f32) -> [f32; 3] {
    if saturation <= 0.0 {
        return [light; 3];
    }
    let hue = ((hue % 360.0 + 360.0) % 360.0) / 360.0;
    let q = if light < 0.5 {
        light * (1.0 + saturation)
    } else {
        light + saturation - light * saturation
    };
    let p = 2.0 * light - q;
    [hue + 1.0 / 3.0, hue, hue - 1.0 / 3.0].map(|t| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoAdjustment {
    BrightnessContrast(PhotoBrightnessContrast),
    Exposure {
        stops_hundredths: i16,
        offset_ten_thousandths: i16,
        gamma_hundredths: u16,
    },
    Levels([PhotoLevels; 4]),
    Vibrance {
        vibrance: i8,
        saturation: i8,
    },
    HueSaturation {
        hue: i16,
        saturation: i8,
        lightness: i8,
        colorize: bool,
    },
    ColorBalance {
        ranges: [[i8; 3]; 3],
        preserve_luminosity: bool,
    },
    BlackAndWhite {
        weights: [i16; 6],
        tint: bool,
        color: [u8; 3],
    },
    PhotoFilter {
        color: [u8; 3],
        density: u8,
        preserve_luminosity: bool,
    },
    ChannelMixer {
        channels: [[i16; 4]; 3],
        monochrome: bool,
    },
    Posterize(u8),
    Threshold(u8),
    Desaturate,
    Invert,
}

impl PhotoAdjustment {
    pub const BLACK_AND_WHITE: Self = Self::BlackAndWhite {
        weights: [40, 60, 40, 60, 20, 80],
        tint: false,
        color: [128; 3],
    };

    pub fn prepare(self) -> PreparedPhotoAdjustment {
        let curves = match self {
            Self::BrightnessContrast(settings) => [settings.channel_curve(); 3],
            Self::Exposure {
                stops_hundredths,
                offset_ten_thousandths,
                gamma_hundredths,
            } => {
                let exposure = (f32::from(stops_hundredths) / 100.0).exp2();
                let offset = f32::from(offset_ten_thousandths) / 10_000.0;
                let inverse_gamma = 100.0 / f32::from(gamma_hundredths.max(1));
                [std::array::from_fn(|i| {
                    let linear = (i as f32 / 255.0).powf(2.2);
                    (linear * exposure + offset)
                        .max(0.0)
                        .powf(1.0 / 2.2)
                        .clamp(0.0, 1.0)
                        .powf(inverse_gamma)
                }); 3]
            }
            Self::Levels([master, red, green, blue]) => {
                let master: [f32; 256] = std::array::from_fn(|index| master.map(index));
                [red, green, blue].map(|channel| {
                    std::array::from_fn(|index| {
                        master[(channel.map(index) * 255.0).round() as usize]
                    })
                })
            }
            _ => [[0.0; 256]; 3],
        };
        PreparedPhotoAdjustment {
            adjustment: self,
            curves,
        }
    }

    pub fn apply(self, image: &mut RgbaImage) {
        self.apply_weighted(image, |_, _| 255);
    }

    pub fn apply_weighted(self, image: &mut RgbaImage, weight: impl Fn(u32, u32) -> u8) {
        let prepared = self.prepare();
        let width = image.width;
        for (index, pixel) in image.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let alpha = u16::from(pixel[3]);
            if alpha == 0 {
                continue;
            }
            let weight = weight(index as u32 % width, index as u32 / width);
            if weight == 0 {
                continue;
            }
            let mut premultiplied = *pixel;
            for channel in &mut premultiplied[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
            let before = premultiplied;
            prepared.apply_masked_premultiplied(&mut premultiplied, weight);
            if premultiplied == before {
                continue;
            }
            for (channel, value) in pixel[..3].iter_mut().zip(premultiplied) {
                *channel = ((u16::from(value) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

pub struct PreparedPhotoAdjustment {
    adjustment: PhotoAdjustment,
    curves: [[f32; 256]; 3],
}

impl PreparedPhotoAdjustment {
    pub fn apply_masked_premultiplied(&self, pixel: &mut [u8; 4], opacity: u8) {
        if opacity == 0 {
            return;
        }
        if opacity == 255 {
            return self.apply_premultiplied(pixel);
        }
        let before = *pixel;
        self.apply_premultiplied(pixel);
        let opacity = u16::from(opacity);
        for (channel, source) in pixel[..3].iter_mut().zip(before) {
            *channel = ((u16::from(source) * (255 - opacity) + u16::from(*channel) * opacity + 127)
                / 255) as u8;
        }
    }

    /// Applies the same alpha-aware transform to the canvas preview and the committed pixels.
    pub fn apply_premultiplied(&self, pixel: &mut [u8; 4]) {
        let alpha = f32::from(pixel[3]);
        if alpha == 0.0 {
            return;
        }
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(|v| (f32::from(v) / alpha).min(1.0));
        let lightness = || luminance(r, g, b);
        let output = match self.adjustment {
            PhotoAdjustment::BrightnessContrast(_)
            | PhotoAdjustment::Exposure { .. }
            | PhotoAdjustment::Levels(_) => {
                let channels = [r, g, b];
                std::array::from_fn(|i| self.curves[i][(channels[i] * 255.0).round() as usize])
            }
            PhotoAdjustment::Vibrance {
                vibrance,
                saturation,
            } => {
                let spread = r.max(g).max(b) - r.min(g).min(b);
                let light = lightness();
                let skin_protection = if r > g && g > b { 0.5 } else { 1.0 };
                let factor = 1.0
                    + f32::from(vibrance) / 100.0 * (1.0 - spread) * skin_protection
                    + f32::from(saturation) / 100.0;
                [r, g, b].map(|v| light + (v - light) * factor)
            }
            PhotoAdjustment::HueSaturation {
                hue,
                saturation,
                lightness,
                colorize,
            } => {
                let hue = f32::from(hue);
                let saturation = f32::from(saturation) / 100.0;
                let lightness = f32::from(lightness) / 100.0;
                let (source_hue, source_saturation, light) = rgb_to_hsl(r, g, b);
                let light = if lightness >= 0.0 {
                    light + (1.0 - light) * lightness
                } else {
                    light * (1.0 + lightness)
                };
                if colorize {
                    hsl_to_rgb(
                        if hue < 0.0 { hue + 360.0 } else { hue },
                        (0.25 + saturation * 0.75).clamp(0.0, 1.0),
                        light,
                    )
                } else {
                    let sat = if saturation >= 0.0 {
                        source_saturation
                            + (1.0 - source_saturation) * saturation * source_saturation * 2.0
                    } else {
                        source_saturation * (1.0 + saturation)
                    };
                    hsl_to_rgb(source_hue + hue, sat.clamp(0.0, 1.0), light)
                }
            }
            PhotoAdjustment::ColorBalance {
                ranges,
                preserve_luminosity,
            } => {
                let light = lightness();
                let shadows = (1.0 - light * 3.0).clamp(0.0, 1.0);
                let highlights = ((light - 0.66) * 3.0).clamp(0.0, 1.0);
                let midtones = 1.0 - shadows - highlights;
                let input = [r, g, b];
                let [red, green, blue] = std::array::from_fn(|i| {
                    let delta = (f32::from(ranges[0][i]) / 100.0 * shadows
                        + f32::from(ranges[1][i]) / 100.0 * midtones
                        + f32::from(ranges[2][i]) / 100.0 * highlights)
                        * 0.4;
                    (input[i] + delta).clamp(0.0, 1.0)
                });
                let correction = if preserve_luminosity {
                    light - luminance(red, green, blue)
                } else {
                    0.0
                };
                [red, green, blue].map(|v| v + correction)
            }
            PhotoAdjustment::BlackAndWhite {
                weights,
                tint,
                color,
            } => {
                let (hue, saturation, _) = rgb_to_hsl(r, g, b);
                let gray = if saturation < 0.001 {
                    lightness()
                } else {
                    let sector = hue / 60.0;
                    let index = sector as usize % 6;
                    let fraction = sector.fract();
                    let weight = (f32::from(weights[index]) * (1.0 - fraction)
                        + f32::from(weights[(index + 1) % 6]) * fraction)
                        / 100.0;
                    let min = r.min(g).min(b);
                    (min + (r.max(g).max(b) - min) * weight).clamp(0.0, 1.0)
                };
                if tint {
                    let [red, green, blue] = color.map(|channel| f32::from(channel) / 255.0);
                    let (hue, saturation, _) = rgb_to_hsl(red, green, blue);
                    hsl_to_rgb(hue, saturation, gray)
                } else {
                    [gray; 3]
                }
            }
            PhotoAdjustment::PhotoFilter {
                color,
                density,
                preserve_luminosity,
            } => {
                let input = [r, g, b];
                let density = f32::from(density) / 100.0;
                let [red, green, blue] = std::array::from_fn(|index| {
                    let value = input[index];
                    let color = f32::from(color[index]) / 255.0;
                    (value
                        + (value * color * 2.0 - value) * density * 0.5
                        + (color - value) * density * 0.25)
                        .clamp(0.0, 1.0)
                });
                let correction = if preserve_luminosity {
                    lightness() - luminance(red, green, blue)
                } else {
                    0.0
                };
                [red, green, blue].map(|channel| channel + correction)
            }
            PhotoAdjustment::ChannelMixer {
                channels,
                monochrome,
            } => channels.map(|channel| {
                let [red, green, blue, constant] = if monochrome { channels[0] } else { channel };
                r * (f32::from(red) / 100.0)
                    + g * (f32::from(green) / 100.0)
                    + b * (f32::from(blue) / 100.0)
                    + f32::from(constant) / 100.0
            }),
            PhotoAdjustment::Posterize(levels) => {
                let intervals = f32::from(levels.max(2) - 1);
                [r, g, b].map(|v| (v * intervals).round_ties_even() / intervals)
            }
            PhotoAdjustment::Threshold(level) => {
                [if lightness() >= f32::from(level) / 255.0 {
                    1.0
                } else {
                    0.0
                }; 3]
            }
            PhotoAdjustment::Desaturate => [lightness(); 3],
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
    fn levels_chain_channel_first_and_vibrance_uses_photo_luminance() {
        let red = PhotoLevels {
            output_black: 40,
            ..Default::default()
        };
        let master = PhotoLevels {
            input_white: 220,
            ..Default::default()
        };
        let mut pixel = [0, 191, 255, 255];
        PhotoAdjustment::Levels([master, red, PhotoLevels::default(), PhotoLevels::default()])
            .prepare()
            .apply_premultiplied(&mut pixel);
        assert_eq!(pixel, [46, 221, 255, 255]);

        let mut pixel = [0, 191, 255, 255];
        PhotoAdjustment::Vibrance {
            vibrance: 0,
            saturation: -100,
        }
        .prepare()
        .apply_premultiplied(&mut pixel);
        assert_eq!(pixel, [141, 141, 141, 255]);
    }

    #[test]
    fn hue_and_color_balance_match_the_csharp_color_oracle() {
        for (adjustment, expected) in [
            (
                PhotoAdjustment::HueSaturation {
                    hue: 90,
                    saturation: 0,
                    lightness: 0,
                    colorize: false,
                },
                [192, 0, 255, 255],
            ),
            (
                PhotoAdjustment::HueSaturation {
                    hue: -120,
                    saturation: 25,
                    lightness: 30,
                    colorize: true,
                },
                [127, 127, 205, 255],
            ),
            (
                PhotoAdjustment::ColorBalance {
                    ranges: [[0; 3], [50, 0, 0], [0; 3]],
                    preserve_luminosity: true,
                },
                [36, 176, 240, 255],
            ),
            (
                PhotoAdjustment::ColorBalance {
                    ranges: [[0; 3], [50, 0, 0], [0; 3]],
                    preserve_luminosity: false,
                },
                [51, 191, 255, 255],
            ),
        ] {
            let mut pixel = [0, 191, 255, 255];
            adjustment.prepare().apply_premultiplied(&mut pixel);
            assert_eq!(pixel, expected, "{adjustment:?}");
        }
    }

    #[test]
    fn auto_levels_use_visible_channels_and_handle_a_flat_histogram() {
        let input = RgbaImage {
            width: 3,
            height: 1,
            pixels: vec![32, 64, 80, 255, 200, 64, 240, 255, 0, 255, 0, 0],
        };
        let histograms = photo_histogram(&input);
        let mut red = PhotoLevels::default();
        let mut green = PhotoLevels::default();
        red.set_auto_input_range(&histograms[1]);
        green.set_auto_input_range(&histograms[2]);
        assert_eq!((red.input_black, red.input_white), (32, 200));
        assert_eq!((green.input_black, green.input_white), (0, 255));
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
#[test]
fn channel_adjustments_match_csharp_opaque_and_translucent_pixels() {
    let cases = [
        (
            PhotoAdjustment::BLACK_AND_WHITE,
            [127, 127, 127, 255, 110, 110, 110, 127],
        ),
        (
            PhotoAdjustment::PhotoFilter {
                color: [0xec, 0x8a, 0],
                density: 50,
                preserve_luminosity: true,
            },
            [33, 192, 163, 255, 86, 120, 122, 127],
        ),
        (
            PhotoAdjustment::ChannelMixer {
                channels: [[0, 0, 50, 0], [0, 100, 0, 0], [0, 0, 100, 0]],
                monochrome: false,
            },
            [128, 191, 255, 255, 102, 121, 203, 127],
        ),
    ];
    for (adjustment, expected) in cases {
        let mut image = RgbaImage {
            width: 2,
            height: 1,
            pixels: vec![0, 191, 255, 255, 57, 121, 203, 127],
        };
        adjustment.apply(&mut image);
        for (actual, expected) in image.pixels.into_iter().zip(expected) {
            assert!(
                actual.abs_diff(expected) <= 1,
                "{adjustment:?}: {actual} vs {expected}"
            );
        }
    }
}
