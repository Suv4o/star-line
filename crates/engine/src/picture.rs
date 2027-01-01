use std::io;
use std::path::Path;

use image::{ImageBuffer, ImageFormat, Rgb};
use libraw::Turn;
use rayon::prelude::*;

use crate::{Error, Part, results, srgb};

/// A picture in linear light: 0 is black and 1 is the brightest a photo can hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green and blue, row by row from the top left.
    pub light: Vec<[f32; 3]>,
}

impl Picture {
    pub(crate) fn black(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            light: vec![[0.0; 3]; width as usize * height as usize],
        }
    }

    /// A part of the picture.
    pub(crate) fn part(&self, part: Part) -> Self {
        let rows = self.light.chunks_exact(self.width as usize);
        let rows = rows.skip(part.top).take(part.height);
        let rows = rows.flat_map(|row| &row[part.left..part.left + part.width]);
        Self {
            width: part.width as u32,
            height: part.height as u32,
            light: rows.copied().collect(),
        }
    }

    /// The picture after a turn.
    pub(crate) fn turned(self, turn: Turn) -> Self {
        let (width, height) = turned_size((self.width as usize, self.height as usize), turn);
        let (old_width, old_height) = (self.width as usize, self.height as usize);
        let mut turned = match turn {
            Turn::None => return self,
            _ => Self::black(width as u32, height as u32),
        };
        turned
            .light
            .par_chunks_exact_mut(width)
            .enumerate()
            .for_each(|(y, points)| {
                for (x, point) in points.iter_mut().enumerate() {
                    let (column, row) = match turn {
                        Turn::None => (x, y),
                        Turn::Half => (old_width - 1 - x, old_height - 1 - y),
                        Turn::Right => (y, old_height - 1 - x),
                        Turn::Left => (old_width - 1 - y, x),
                    };
                    *point = self.light[row * old_width + column];
                }
            });
        turned
    }

    /// Writes the picture as a TIFF with 16 bits per colour, on the sRGB curve.
    pub fn write_tiff(&self, file: &Path) -> Result<(), Error> {
        let mut values = vec![0; self.light.len() * 3];
        values
            .par_chunks_exact_mut(3)
            .zip(&self.light)
            .for_each(|(values, light)| {
                values.copy_from_slice(&light.map(srgb::encode));
            });
        let picture = ImageBuffer::<Rgb<u16>, _>::from_raw(self.width, self.height, values)
            .expect("three values for every pixel");
        results::save(file, |writer| {
            picture
                .write_to(writer, ImageFormat::Tiff)
                .map_err(io::Error::other)
        })
    }
}

/// The width and the height of a picture after a turn.
pub(crate) fn turned_size((width, height): (usize, usize), turn: Turn) -> (usize, usize) {
    match turn {
        Turn::None | Turn::Half => (width, height),
        Turn::Left | Turn::Right => (height, width),
    }
}
