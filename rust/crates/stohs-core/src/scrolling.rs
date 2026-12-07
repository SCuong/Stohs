//! Verify overlap before adding a scrolled frame to an image.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::image_io::{MAX_IMAGE_BYTES, MAX_IMAGE_DIM, RgbaImage};
use crate::{CoreError, CoreResult};

pub struct ScrollStitch {
    result: RgbaImage,
    last_rows: Vec<u64>,
    rows_added: u32,
}

impl ScrollStitch {
    pub fn new(first: RgbaImage) -> CoreResult<Self> {
        let first = RgbaImage::from_rgba(first.width, first.height, first.pixels)?;
        let last_rows = row_signatures(&first);
        Ok(Self {
            result: first,
            last_rows,
            rows_added: 0,
        })
    }

    /// Return false when the two captured frames are identical.
    pub fn append(&mut self, next: &RgbaImage, ignore_sticky_footer: bool) -> CoreResult<bool> {
        if next.width != self.result.width
            || next.height as usize != self.last_rows.len()
            || next.pixels.len() != next.width as usize * next.height as usize * 4
        {
            return Err(CoreError::InvalidConfig(
                "The scrolling region changed size".into(),
            ));
        }
        let rows = row_signatures(next);
        if rows == self.last_rows {
            return Ok(false);
        }

        let height = rows.len();
        let unchanged_top = self
            .last_rows
            .iter()
            .zip(&rows)
            .take_while(|(a, b)| a == b)
            .count();
        let unchanged_bottom = self
            .last_rows
            .iter()
            .rev()
            .zip(rows.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let top = unchanged_top.min(height / 4);
        let bottom = if ignore_sticky_footer {
            unchanged_bottom.min(height / 4)
        } else {
            0
        };
        let end = height - bottom;
        let min_overlap = (height / 5).max(16);
        let mut matches = (1..=end.saturating_sub(top + min_overlap))
            .filter_map(|offset| {
                let old = &self.last_rows[top + offset..end];
                let new = &rows[top..end - offset];
                let matched = old.iter().zip(new).filter(|(a, b)| a == b).count();
                let changes = new
                    .windows(2)
                    .filter(|pair| pair[0] != pair[1])
                    .take(5)
                    .count();
                (matched * 100 >= new.len() * 97 && changes == 5).then_some((offset, matched))
            })
            .collect::<Vec<_>>();
        matches.sort_unstable_by_key(|&(_, matched)| std::cmp::Reverse(matched));
        let Some(&(offset, confidence)) = matches.first() else {
            return Err(CoreError::InvalidConfig(
                "No reliable overlap between scrolling frames".into(),
            ));
        };
        if matches
            .get(1)
            .is_some_and(|&(_, other)| confidence.saturating_sub(other) < 4)
        {
            return Err(CoreError::InvalidConfig(
                "The scrolling overlap is ambiguous".into(),
            ));
        }

        let stride = next.width as usize * 4;
        let new_height = self.result.height + offset as u32;
        if new_height > MAX_IMAGE_DIM || new_height as usize * stride > MAX_IMAGE_BYTES {
            return Err(CoreError::InvalidConfig(
                "The scrolling capture reached the image size limit".into(),
            ));
        }
        self.result
            .pixels
            .truncate(self.result.pixels.len() - bottom * stride);
        self.result
            .pixels
            .extend_from_slice(&next.pixels[(end - offset) * stride..]);
        self.result.height = new_height;
        self.last_rows = rows;
        self.rows_added += offset as u32;
        Ok(true)
    }

    pub fn finish(self) -> CoreResult<RgbaImage> {
        if self.rows_added == 0 {
            return Err(CoreError::InvalidConfig(
                "The selected region did not scroll".into(),
            ));
        }
        Ok(self.result)
    }
}

fn row_signatures(image: &RgbaImage) -> Vec<u64> {
    let stride = image.width as usize * 4;
    let margin = (image.width as usize / 20) * 4;
    image
        .pixels
        .chunks_exact(stride)
        .map(|row| {
            let mut hash = DefaultHasher::new();
            row[margin..stride - margin].hash(&mut hash);
            hash.finish()
        })
        .collect()
}
