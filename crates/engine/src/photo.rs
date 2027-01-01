//! Finds and reads the photos of a sequence. Photos are only ever opened for reading.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageError, ImageFormat, ImageReader, Limits};
use libraw::{Crop, Layout, Turn};
use rayon::prelude::*;

use crate::names::by_name;
use crate::raw::{self, RawFrame};
use crate::straighten::Shifts;
use crate::{Camera, Error, Picture, srgb, stars};

const FINISHED_FILE_TYPES: [&str; 4] = ["tif", "tiff", "jpg", "jpeg"];

/// The endings of RAW files, brand by brand. A kind that can't be read is refused with a reason, which
/// is better than not finding it.
const RAW_FILE_TYPES: [&str; 28] = [
    "dng", "raw", // several brands
    "nef", "nrw", // Nikon
    "cr2", "cr3", "crw", // Canon
    "arw", "sr2", "srf", // Sony
    "raf", // Fujifilm
    "rw2", "rwl", // Panasonic, Leica
    "orf", "ori", // OM System, Olympus
    "pef", // Pentax
    "srw", // Samsung
    "3fr", "fff", // Hasselblad
    "iiq", "mos", "mef", // Phase One, Leaf, Mamiya
    "dcr", "kdc", // Kodak
    "erf", "mrw", "x3f", "gpr", // Epson, Minolta, Sigma, GoPro
];

/// The most memory one photo may take, so that a damaged file can't ask for all of it.
const MOST_MEMORY_FOR_ONE: u64 = 4 << 30;

/// The files directly inside a photo folder, sorted by name.
pub(crate) struct Folder {
    /// The RAW files or, if there are none, the TIFF and JPEG files. There is at least one.
    pub photos: Vec<PathBuf>,
    /// Whether the photos are RAW files.
    pub raw: bool,
    /// All other files, except hidden ones.
    pub others: Vec<PathBuf>,
}

pub(crate) fn find(folder: &Path) -> Result<Folder, Error> {
    if folder.is_file() {
        return Err(Error::NotAFolder {
            file: folder.to_owned(),
        });
    }
    let unreadable = |reason| Error::Folder {
        folder: folder.to_owned(),
        reason,
    };
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(unreadable)? {
        let file = entry.map_err(unreadable)?.path();
        if !file.is_dir() && !is_hidden(&file) {
            files.push(file);
        }
    }
    files.sort_by_cached_key(|file| by_name(file));
    // With RAW and JPEG versions of the same frames, only the better ones count.
    let raw = files.iter().any(|file| has_type(file, &RAW_FILE_TYPES));
    let wanted: &[&str] = if raw {
        &RAW_FILE_TYPES
    } else {
        &FINISHED_FILE_TYPES
    };
    let (photos, others): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|file| has_type(file, wanted));
    if photos.is_empty() {
        return Err(Error::NoPhotos {
            folder: folder.to_owned(),
        });
    }
    Ok(Folder {
        photos,
        raw,
        others,
    })
}

/// macOS leaves hidden files like `._DSC_0001.JPG` on memory cards. They aren't photos.
fn is_hidden(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

pub(crate) fn has_type(file: &Path, types: &[&str]) -> bool {
    file.extension().is_some_and(|extension| {
        types
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Reads the photos of one sequence.
pub(crate) enum Reader {
    Raw(raw::Sequence),
    /// TIFF and JPEG.
    Finished {
        /// The number of points in the largest photo. All have to be of the same size, but whether they
        /// are only turns out while they are read.
        most_points: usize,
    },
}

/// A frame as its file holds it. Developing turns it into light.
pub(crate) enum Frame {
    Raw(Box<RawFrame>),
    Finished(FinishedFrame),
}

/// The values of a TIFF or JPEG, on the sRGB curve.
pub(crate) struct FinishedFrame {
    pub width: usize,
    pub height: usize,
    /// Red, green and blue for each point, and then how opaque it is if there are four.
    pub values: Vec<u16>,
    pub values_per_point: usize,
}

impl Reader {
    /// `raw` says whether the files are RAW files. There is at least one.
    pub fn new(files: &[PathBuf], raw: bool) -> Result<Self, Error> {
        if raw {
            raw::Sequence::new(files).map(Reader::Raw)
        } else {
            let points = |file| {
                // If this doesn't work, reading the photo says why.
                let (width, height) = image::image_dimensions(file).unwrap_or_default();
                (width as usize).saturating_mul(height as usize)
            };
            let most_points = files.par_iter().map(points).max();
            Ok(Reader::Finished {
                most_points: most_points.expect("there is at least one"),
            })
        }
    }

    /// The cameras that took the RAW files. Other photos don't tell reliably.
    pub fn cameras(&self) -> &[Camera] {
        match self {
            Reader::Raw(sequence) => &sequence.cameras,
            Reader::Finished { .. } => &[],
        }
    }

    /// The white balance used for RAW files. Other photos keep the one they were saved with.
    pub fn white_balance(&self) -> Option<[f32; 3]> {
        match self {
            Reader::Raw(sequence) => Some(sequence.white_balance),
            Reader::Finished { .. } => None,
        }
    }

    /// How to turn the pictures upright.
    pub fn turn(&self) -> Turn {
        match self {
            Reader::Raw(sequence) => sequence.turn,
            Reader::Finished { .. } => Turn::None,
        }
    }

    /// About how many bytes it takes to read one photo and to measure its stars.
    pub fn memory_for_one(&self) -> usize {
        let (values, bytes, is_raw) = match self {
            // Two bytes for each value, in LibRaw's memory and in ours. Once LibRaw's is free, it is enough for a frame that is
            // turned back.
            Reader::Raw(sequence) => (sequence.most_values, 4, true),
            // Up to eight bytes for each point, and twice while they are decoded.
            Reader::Finished { most_points } => (*most_points, 16, false),
        };
        let for_stars = stars::memory_for(values, is_raw);
        values.saturating_mul(bytes).saturating_add(for_stars)
    }

    pub fn read(&self, file: &Path) -> Result<Frame, Error> {
        match self {
            Reader::Raw(sequence) => {
                let frame = sequence.read(file)?;
                Ok(Frame::Raw(Box::new(frame)))
            }
            Reader::Finished { .. } => FinishedFrame::read(file).map(Frame::Finished),
        }
    }
}

impl Frame {
    /// The width and the height of its picture, before it is turned upright.
    pub fn size(&self) -> (usize, usize) {
        match self {
            Frame::Raw(frame) => (frame.crop.width, frame.crop.height),
            Frame::Finished(frame) => (frame.width, frame.height),
        }
    }

    pub fn values(&self) -> &[u16] {
        match self {
            Frame::Raw(frame) => &frame.values,
            Frame::Finished(frame) => &frame.values,
        }
    }

    /// Runs `measure` on this frame as if it was turned back already, if there are `shifts` for that. Each photosite takes
    /// the value of the closest one with the same colour, so a value can be a few pixels away from where it belongs. That
    /// is good enough for measuring, but not for a picture, so the frame is the same as before afterwards.
    pub fn turned_back<T>(
        &mut self,
        shifts: Option<&Shifts>,
        measure: impl FnOnce(&Self) -> T,
    ) -> T {
        let Some(shifts) = shifts else {
            return measure(self);
        };
        let turned_back = match self {
            Frame::Raw(frame) => {
                // The black levels may only start again after more rows and columns, but they hardly differ between
                // photosites with the same colour.
                let apart = match frame.layout {
                    Layout::XTrans(_) => 6,
                    _ => 2,
                };
                let size = (frame.width, frame.height);
                shifts.rearrange(&frame.values, size, frame.crop, apart)
            }
            Frame::Finished(frame) => {
                let size = (frame.width, frame.height);
                let crop = Crop {
                    left: 0,
                    top: 0,
                    width: frame.width,
                    height: frame.height,
                };
                shifts.rearrange(&frame.values, size, crop, 1)
            }
        };
        let taken = std::mem::replace(self.values_mut(), turned_back);
        let measured = measure(self);
        *self.values_mut() = taken;
        measured
    }

    fn values_mut(&mut self) -> &mut Vec<u16> {
        match self {
            Frame::Raw(frame) => &mut frame.values,
            Frame::Finished(frame) => &mut frame.values,
        }
    }

    pub fn values_per_point(&self) -> usize {
        match self {
            Frame::Raw(frame) => frame.values_per_point,
            Frame::Finished(frame) => frame.values_per_point,
        }
    }

    /// Develops the frame on the processor. `graphics_card.wgsl` does the same on the graphics card.
    pub fn develop(&self) -> Picture {
        match self {
            Frame::Raw(frame) => frame.develop(),
            Frame::Finished(frame) => frame.develop(),
        }
    }
}

impl FinishedFrame {
    /// The light at one point, developed on its own.
    pub fn light(&self, x: usize, y: usize) -> [f32; 3] {
        let point = &self.values[(y * self.width + x) * self.values_per_point..];
        developed(&point[..self.values_per_point])
    }

    /// The green light at one point, without what makes it transparent.
    pub fn green_light(&self, x: usize, y: usize) -> f32 {
        srgb::decode(self.values[(y * self.width + x) * self.values_per_point + 1])
    }

    fn read(file: &Path) -> Result<Self, Error> {
        let photo = decode(file).map_err(|reason| Error::Photo {
            file: file.to_owned(),
            reason,
        })?;
        let (width, height) = (photo.width() as usize, photo.height() as usize);
        let (values, values_per_point) = if photo.color().has_alpha() {
            (photo.into_rgba16().into_raw(), 4)
        } else {
            (photo.into_rgb16().into_raw(), 3)
        };
        Ok(Self {
            width,
            height,
            values,
            values_per_point,
        })
    }

    /// Turns the values back into linear light.
    fn develop(&self) -> Picture {
        let light = self
            .values
            .par_chunks_exact(self.values_per_point)
            .map(developed)
            .collect();
        Picture {
            width: self.width as u32,
            height: self.height as u32,
            light,
        }
    }
}

/// The linear light of one point's values.
fn developed(point: &[u16]) -> [f32; 3] {
    let opacity = match point.get(3) {
        Some(&opacity) => f32::from(opacity) / f32::from(u16::MAX),
        None => 1.0,
    };
    [0, 1, 2].map(|colour| srgb::decode(point[colour]) * opacity)
}

/// Reads the values in a file, or says in plain words why that can't be done.
fn decode(file: &Path) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::open(file).map_err(|reason| reason.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY_FOR_ONE);
    reader.limits(limits);
    let is_jpeg = reader.format() == Some(ImageFormat::Jpeg);

    let photo = reader.decode().map_err(in_plain_words)?;
    if is_jpeg && !is_whole_jpeg(&fs::read(file).map_err(|reason| reason.to_string())?) {
        return Err(CUT_OFF.to_owned());
    }
    if photo.color().bytes_per_pixel() / photo.color().channel_count() > 2 {
        return Err("only photos with 8 or 16 bits per colour can be read".to_owned());
    }
    Ok(photo)
}

const CUT_OFF: &str = "the file is cut off, as if copying it had stopped halfway";

fn in_plain_words(reason: ImageError) -> String {
    match reason {
        ImageError::IoError(reason) if reason.kind() == ErrorKind::UnexpectedEof => {
            CUT_OFF.to_owned()
        }
        ImageError::IoError(reason) => reason.to_string(),
        ImageError::Unsupported(reason) => {
            format!("this kind of TIFF or JPEG can't be read yet ({reason})")
        }
        ImageError::Limits(_) => "the picture is too large".to_owned(),
        reason => format!("it is damaged, or isn't really a TIFF or JPEG ({reason})"),
    }
}

/// Whether a JPEG's picture has its end marker. The decoder paints whatever is missing grey and says
/// nothing, and that grey would win over the night sky.
fn is_whole_jpeg(bytes: &[u8]) -> bool {
    const START_OF_PICTURE: u8 = 0xDA;
    const END: [u8; 2] = [0xFF, 0xD9];
    // Step over the parts before the picture: a small preview in there has an end marker too.
    let mut at = 2;
    while let Some(&[0xFF, marker, high, low]) = bytes.get(at..at + 4) {
        if marker == START_OF_PICTURE {
            return bytes[at..].windows(2).any(|pair| pair == END);
        }
        at += if marker == 0xFF {
            1 // padding
        } else {
            2 + usize::from(u16::from_be_bytes([high, low]))
        };
    }
    false
}
