use std::io;
use std::path::Path;

use image::{ImageBuffer, ImageFormat, Rgb};
use rayon::prelude::*;

use crate::{Error, results, srgb};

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
