use stohs_core::image_io::RgbaImage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoFilter {
    Blur,
    Sharpen,
    SharpenMore,
    FindEdges,
    Solarize,
}

impl PhotoFilter {
    pub fn apply(self, source: &RgbaImage, weight: impl Fn(u32, u32) -> u8) -> RgbaImage {
        let mut output = source.clone();
        let (kernel, divisor) = match self {
            Self::Blur => ([1, 2, 1, 2, 4, 2, 1, 2, 1], 16),
            Self::Sharpen => ([0, -1, 0, -1, 6, -1, 0, -1, 0], 2),
            Self::SharpenMore => ([-1, -1, -1, -1, 12, -1, -1, -1, -1], 4),
            Self::FindEdges => ([-1, -1, -1, -1, 8, -1, -1, -1, -1], 1),
            Self::Solarize => ([0; 9], 1),
        };
        let source_pixels = source.pixels.as_chunks::<4>().0;
        for (index, pixel) in output.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = index as u32 % source.width;
            let y = index as u32 / source.width;
            let weight = i32::from(weight(x, y));
            if weight == 0 {
                continue;
            }
            let original = premultiply(*pixel);
            let mut filtered = original;
            if self == Self::Solarize {
                for channel in &mut filtered[..3] {
                    *channel = (*channel).min(original[3] - *channel);
                }
            } else {
                let mut sum = [0; 4];
                for (tap, factor) in kernel.into_iter().enumerate().filter(|&(_, k)| k != 0) {
                    let sx = (x + (tap % 3) as u32)
                        .saturating_sub(1)
                        .min(source.width - 1);
                    let sy = (y + (tap / 3) as u32)
                        .saturating_sub(1)
                        .min(source.height - 1);
                    let neighbor = premultiply(
                        source_pixels[sy as usize * source.width as usize + sx as usize],
                    );
                    for (sum, channel) in sum.iter_mut().zip(neighbor) {
                        *sum += channel * factor;
                    }
                }
                if self == Self::FindEdges {
                    for (channel, sum) in filtered[..3].iter_mut().zip(sum) {
                        *channel = ((255 - sum.clamp(0, 255)) * original[3] + 127) / 255;
                    }
                } else {
                    filtered[3] = (sum[3] / divisor).clamp(0, 255);
                    let alpha = filtered[3];
                    for (channel, sum) in filtered[..3].iter_mut().zip(sum) {
                        *channel = (sum / divisor).clamp(0, alpha);
                    }
                }
            }
            for (channel, original) in filtered.iter_mut().zip(original) {
                *channel = (original * (255 - weight) + *channel * weight + 127) / 255;
            }
            if filtered == original {
                continue;
            }
            let alpha = filtered[3];
            *pixel = [0, 0, 0, alpha as u8];
            if alpha != 0 {
                for (channel, value) in pixel[..3].iter_mut().zip(filtered) {
                    *channel = ((value * 255 + alpha / 2) / alpha) as u8;
                }
            }
        }
        output
    }
}

fn premultiply([r, g, b, a]: [u8; 4]) -> [i32; 4] {
    let a = i32::from(a);
    [r, g, b, 255].map(|channel| (i32::from(channel) * a + 127) / 255)
}
