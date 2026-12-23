//! Cuts a finished picture into pieces that a window can fetch and draw one by one.

use rayon::prelude::*;

use crate::{Picture, srgb};

/// A picture as square tiles, at full size and in smaller copies, in the colours of a screen.
///
/// Copy 0 is the picture itself. Each further copy is half as wide and half as high as the one before
/// it, up to the first that fits in a single tile. To show a picture from further away, a window takes
/// the smaller copies, so it never needs many more points than the screen has.
pub struct Tiles {
    copies: Vec<ScreenPicture>,
}

/// A picture with red, green, blue and full opacity for each point, 8 bits each, on the sRGB curve.
struct ScreenPicture {
    width: usize,
    height: usize,
    points: Vec<[u8; 4]>,
}

impl Tiles {
    /// The width and the height of a tile. Those at the right and at the bottom edge can be smaller.
    pub const SIZE: usize = 512;

    pub fn new(picture: Picture) -> Self {
        let mut copies = vec![ScreenPicture::new(&picture)];
        let mut copy = picture;
        while copy.width.max(copy.height) as usize > Self::SIZE {
            copy = half(&copy);
            copies.push(ScreenPicture::new(&copy));
        }
        Self { copies }
    }

    /// The width and the height of every copy, from the largest to the smallest.
    pub fn sizes(&self) -> Vec<(usize, usize)> {
        let sizes = self.copies.iter().map(|copy| (copy.width, copy.height));
        sizes.collect()
    }

    /// The points of one tile, row by row: red, green, blue and opacity, a byte each. `None` if there is
    /// no such tile. Columns and rows count from 0 at the top left.
    pub fn tile(&self, copy: usize, column: usize, row: usize) -> Option<Vec<u8>> {
        let picture = self.copies.get(copy)?;
        let left = column.checked_mul(Self::SIZE)?;
        let top = row.checked_mul(Self::SIZE)?;
        if left >= picture.width || top >= picture.height {
            return None;
        }
        let right = picture.width.min(left + Self::SIZE);
        let bottom = picture.height.min(top + Self::SIZE);
        let rows = (top..bottom).map(|y| &picture.points[y * picture.width..][left..right]);
        Some(rows.flat_map(|row| row.as_flattened()).copied().collect())
    }
}

impl ScreenPicture {
    fn new(picture: &Picture) -> Self {
        let on_screen = |light: &[f32; 3]| {
            // 257 steps of a 16-bit value are one of an 8-bit value.
            let [red, green, blue] =
                light.map(|light| ((u32::from(srgb::encode(light)) + 128) / 257) as u8);
            [red, green, blue, u8::MAX]
        };
        Self {
            width: picture.width as usize,
            height: picture.height as usize,
            points: picture.light.par_iter().map(on_screen).collect(),
        }
    }
}

/// The picture at half the width and height. Every point is the average of the light of up to four, so a
/// thin trail gets fainter, as it does from further away, but keeps its colour.
fn half(picture: &Picture) -> Picture {
    let (old_width, old_height) = (picture.width as usize, picture.height as usize);
    let width = old_width.div_ceil(2);
    let mut smaller = Picture::black(width as u32, old_height.div_ceil(2) as u32);
    smaller
        .light
        .par_chunks_exact_mut(width)
        .enumerate()
        .for_each(|(y, points)| {
            for (x, point) in points.iter_mut().enumerate() {
                let mut sum = [0.0; 3];
                let mut count = 0.0;
                for row in 2 * y..old_height.min(2 * y + 2) {
                    for light in &picture.light[row * old_width..][2 * x..old_width.min(2 * x + 2)]
                    {
                        for (sum, light) in sum.iter_mut().zip(light) {
                            *sum += light;
                        }
                        count += 1.0;
                    }
                }
                *point = sum.map(|sum| sum / count);
            }
        });
    smaller
}
