use stohs_core::image_io::RgbaImage;

use crate::photo_project::mask_pixel_coverage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarqueeShape {
    Rectangle,
    Ellipse,
    Row,
    Column,
}

impl SelectionMode {
    pub(crate) fn combine(self, shape: &mut RgbaImage, current: &RgbaImage) -> bool {
        let mut nonempty = false;
        for (pixel, &before) in shape
            .pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(current.pixels.as_chunks::<4>().0)
        {
            let a = mask_pixel_coverage(before);
            let b = mask_pixel_coverage(*pixel);
            let value = match self {
                Self::Replace => b,
                Self::Add => a.max(b),
                Self::Subtract => (u16::from(a) * u16::from(255 - b) / 255) as u8,
                Self::Intersect => (u16::from(a) * u16::from(b) / 255) as u8,
            };
            *pixel = [255, 255, 255, value];
            nonempty |= value != 0;
        }
        nonempty
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionEdit {
    Inverse,
    Border,
    Smooth,
    Expand,
    Contract,
    Feather,
}

impl SelectionEdit {
    pub(crate) fn apply(self, image: &mut RgbaImage, radius: f32) -> bool {
        let width = image.width as usize;
        let height = image.height as usize;
        let mut coverage: Vec<_> = image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&pixel| mask_pixel_coverage(pixel))
            .collect();
        let radius = if radius.is_finite() {
            radius.clamp(0.5, 1000.0)
        } else {
            0.5
        };
        match self {
            Self::Inverse => coverage.iter_mut().for_each(|value| *value = 255 - *value),
            Self::Expand => morph(&mut coverage, width, height, radius, true),
            Self::Contract => morph(&mut coverage, width, height, radius, false),
            Self::Feather => feather(&mut coverage, width, height, radius),
            Self::Smooth => {
                feather(&mut coverage, width, height, radius * 2.0);
                coverage
                    .iter_mut()
                    .for_each(|v| *v = u8::from(*v >= 128) * 255);
            }
            Self::Border => {
                let mut inside = coverage.clone();
                morph(&mut inside, width, height, radius / 2.0, false);
                morph(&mut coverage, width, height, radius / 2.0, true);
                for (outer, inner) in coverage.iter_mut().zip(inside) {
                    *outer = (u16::from(*outer) * u16::from(255 - inner) / 255) as u8;
                }
                feather(&mut coverage, width, height, 1.0);
            }
        }
        for (pixel, value) in image
            .pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&coverage)
        {
            pixel.copy_from_slice(&[255, 255, 255, *value]);
        }
        coverage.iter().any(|&value| value != 0)
    }
}

pub type SelectionEdge = [(u32, u32); 2];

pub fn outline(image: &RgbaImage) -> Option<Vec<SelectionEdge>> {
    const MAX_EDGES: usize = 16_000;
    let (width, height) = (image.width, image.height);
    let selected: Vec<_> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&pixel| mask_pixel_coverage(pixel) >= 128)
        .collect();
    let at = |x: u32, y: u32| selected[y as usize * width as usize + x as usize];
    let mut edges = Vec::new();
    for horizontal in [true, false] {
        let (along, across) = if horizontal {
            (width, height)
        } else {
            (height, width)
        };
        let point = |x, y| if horizontal { (x, y) } else { (y, x) };
        let sample = |x, y| {
            let (x, y) = point(x, y);
            at(x, y)
        };
        for line in 0..=across {
            let mut start = None;
            for position in 0..=along {
                let differs = position < along
                    && ((line > 0 && sample(position, line - 1))
                        != (line < across && sample(position, line)));
                if differs {
                    start.get_or_insert(position);
                } else if let Some(first) = start.take() {
                    if edges.len() == MAX_EDGES {
                        return None;
                    }
                    edges.push([point(first, line), point(position, line)]);
                }
            }
        }
    }
    (!edges.is_empty()).then_some(edges)
}

fn feather(values: &mut [u8], width: usize, height: usize, radius: f32) {
    let variance = (radius / 2.0).powi(2);
    let lower = ((4.0 * variance + 1.0).sqrt() as usize - 1) | 1;
    let wl = lower as f32;
    let lower_count = ((12.0 * variance - 3.0 * wl * wl - 12.0 * wl - 9.0) / (-4.0 * wl - 4.0))
        .round_ties_even() as usize;
    let mut temp = vec![0; values.len()];
    for pass in 0..3 {
        let r = lower / 2 + usize::from(pass >= lower_count);
        for (src, dst) in values.chunks_exact(width).zip(temp.chunks_exact_mut(width)) {
            blur_line(src, dst, 1, width, r);
        }
        for x in 0..width {
            blur_line(&temp[x..], &mut values[x..], width, height, r);
        }
    }
}

fn blur_line(src: &[u8], dst: &mut [u8], stride: usize, len: usize, radius: usize) {
    let count = radius * 2 + 1;
    let mut sum = radius * usize::from(src[0]);
    for i in 0..=radius {
        sum += usize::from(src[i.min(len - 1) * stride]);
    }
    for i in 0..len {
        dst[i * stride] = ((sum + count / 2) / count) as u8;
        sum -= usize::from(src[i.saturating_sub(radius) * stride]);
        sum += usize::from(src[(i + radius + 1).min(len - 1) * stride]);
    }
}

fn morph(mask: &mut [u8], width: usize, height: usize, radius: f32, grow: bool) {
    if radius < 0.5 {
        return;
    }
    let limit = radius.powi(2) as u32;
    let far = limit + 1;
    let mut horizontal = vec![far; mask.len()];
    for (row, distances) in mask
        .chunks_exact(width)
        .zip(horizontal.chunks_exact_mut(width))
    {
        let mut distance = far;
        for (value, result) in row.iter().zip(distances.iter_mut()) {
            distance = if (*value >= 128) == grow {
                0
            } else {
                (distance + 1).min(far)
            };
            *result = distance.saturating_mul(distance).min(far);
        }
        distance = far;
        for (value, result) in row.iter().zip(distances.iter_mut()).rev() {
            distance = if (*value >= 128) == grow {
                0
            } else {
                (distance + 1).min(far)
            };
            *result = (*result).min(distance.saturating_mul(distance));
        }
    }
    // Each column's nearest squared distance is the lower envelope of its parabolas.
    let mut envelope = Vec::<(usize, f64)>::with_capacity(height);
    for x in 0..width {
        envelope.clear();
        for y in 0..height {
            let cost = horizontal[y * width + x];
            if cost == far {
                continue;
            }
            let mut start = f64::NEG_INFINITY;
            while let Some(&(previous, boundary)) = envelope.last() {
                let separation = (y - previous) as f64;
                start = (y + previous) as f64 / 2.0
                    + (f64::from(cost) - f64::from(horizontal[previous * width + x]))
                        / (2.0 * separation);
                if start > boundary {
                    break;
                }
                envelope.pop();
                start = f64::NEG_INFINITY;
            }
            envelope.push((y, start));
        }
        let mut nearest = 0;
        for y in 0..height {
            while envelope
                .get(nearest + 1)
                .is_some_and(|&(_, start)| start < y as f64)
            {
                nearest += 1;
            }
            let close = envelope.get(nearest).is_some_and(|&(center, _)| {
                let dy = y.abs_diff(center) as u64;
                dy * dy + u64::from(horizontal[center * width + x]) <= u64::from(limit)
            });
            mask[y * width + x] = u8::from(close == grow) * 255;
        }
    }
}
