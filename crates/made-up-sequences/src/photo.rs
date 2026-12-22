//! The last stage: turns light into the file a camera would save.

use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

use exif::experimental::Writer;
use exif::{Field, In, Tag, Value};
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::Camera;

/// The kind of file a sequence is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    Tiff8,
    Tiff16,
    Jpeg,
    /// A DNG from the sequence's [`Camera`].
    Raw,
}

impl FileType {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            FileType::Tiff8 | FileType::Tiff16 => "tif",
            FileType::Jpeg => "jpg",
            FileType::Raw => "dng",
        }
    }
}

/// One frame, ready to be saved.
pub(crate) struct Photo<'a> {
    /// Frames count from 0.
    pub number: u32,
    pub camera: &'a Camera,
    pub width: u32,
    pub height: u32,
    /// Linear light, row by row from the top left.
    pub light: Vec<[f64; 3]>,
    /// Seconds after the first frame's exposure started.
    pub capture_time: f64,
}

impl Photo<'_> {
    pub fn write(&self, file: &Path, file_type: FileType) -> io::Result<()> {
        match file_type {
            FileType::Tiff8 => self.write_tiff(file, 8, &self.samples_8_bit()),
            FileType::Tiff16 => self.write_tiff(file, 16, &self.samples_16_bit()),
            FileType::Jpeg => self.write_jpeg(file, &self.samples_8_bit()),
            FileType::Raw => self.camera.write(self, file),
        }
    }

    fn samples_8_bit(&self) -> Vec<u8> {
        let values = self.light.iter().flatten().map(|&light| srgb(light));
        values.map(|value| (value * 255.0).round() as u8).collect()
    }

    fn samples_16_bit(&self) -> Vec<u8> {
        let values = self.light.iter().flatten().map(|&light| srgb(light));
        values
            .flat_map(|value| ((value * 65_535.0).round() as u16).to_le_bytes())
            .collect()
    }

    fn write_tiff(&self, file: &Path, bits: u16, samples: &[u8]) -> io::Result<()> {
        let mut fields = vec![
            field(Tag::ImageWidth, Value::Long(vec![self.width])),
            field(Tag::ImageLength, Value::Long(vec![self.height])),
            field(Tag::BitsPerSample, Value::Short(vec![bits; 3])),
            field(Tag::Compression, Value::Short(vec![1])),
            field(Tag::PhotometricInterpretation, Value::Short(vec![2])),
            field(Tag::SamplesPerPixel, Value::Short(vec![3])),
            field(Tag::RowsPerStrip, Value::Long(vec![self.height])),
        ];
        fields.extend(self.details());
        fs::write(file, tiff(&fields, Some(samples))?)
    }

    fn write_jpeg(&self, file: &Path, samples: &[u8]) -> io::Result<()> {
        let mut jpeg = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
        encoder
            .set_exif_metadata(tiff(&self.details(), None)?)
            .map_err(io::Error::other)?;
        encoder
            .write_image(samples, self.width, self.height, ExtendedColorType::Rgb8)
            .map_err(io::Error::other)?;
        fs::write(file, jpeg)
    }

    /// The details a camera writes next to the picture. The first frame is taken on
    /// 10 January 2024 at 20:00:00.
    pub fn details(&self) -> Vec<Field> {
        let milliseconds = (self.capture_time * 1000.0).round() as u64;
        let seconds = 20 * 3600 + milliseconds / 1000;
        let time = format!(
            "2024:01:{:02} {:02}:{:02}:{:02}",
            10 + seconds / 86_400,
            seconds / 3600 % 24,
            seconds / 60 % 60,
            seconds % 60,
        );
        vec![
            field(Tag::DateTimeOriginal, text(time)),
            field(
                Tag::SubSecTimeOriginal,
                text(format!("{:03}", milliseconds % 1000)),
            ),
        ]
    }
}

/// A TIFF file with these fields. Without samples it is what a JPEG carries as its details.
pub(crate) fn tiff(fields: &[Field], samples: Option<&[u8]>) -> io::Result<Vec<u8>> {
    let strips = samples.map(|samples| [samples]);
    let mut writer = Writer::new();
    fields.iter().for_each(|field| writer.push_field(field));
    if let Some(strips) = &strips {
        writer.set_strips(strips, In::PRIMARY);
    }
    let mut file = Cursor::new(Vec::new());
    writer.write(&mut file, true).map_err(io::Error::other)?;
    Ok(file.into_inner())
}

pub(crate) fn field(tag: Tag, value: Value) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    }
}

pub(crate) fn text(text: String) -> Value {
    Value::Ascii(vec![text.into_bytes()])
}

/// Encodes linear light the way a camera does for a JPEG (the sRGB curve).
fn srgb(light: f64) -> f64 {
    let light = light.clamp(0.0, 1.0);
    if light <= 0.003_130_8 {
        12.92 * light
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}
