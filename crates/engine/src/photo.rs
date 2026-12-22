//! Finds and reads the photos of a sequence. Photos are only ever opened for reading.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageError, ImageFormat, ImageReader, Limits};
use rayon::prelude::*;

use crate::{Error, Picture, srgb};

const FILE_TYPES: [&str; 4] = ["tif", "tiff", "jpg", "jpeg"];

/// The most memory one photo may take, so that a damaged file can't ask for all of it.
const MOST_MEMORY: u64 = 4 << 30;

/// The files directly inside a photo folder, sorted by name.
pub(crate) struct Folder {
    /// The TIFF and JPEG files. There is at least one.
    pub photos: Vec<PathBuf>,
    /// All other files, except hidden ones.
    pub others: Vec<PathBuf>,
}

pub(crate) fn find(folder: &Path) -> Result<Folder, Error> {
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
    files.sort();
    let (photos, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| is_photo(file));
    if photos.is_empty() {
        return Err(Error::NoPhotos {
            folder: folder.to_owned(),
        });
    }
    Ok(Folder { photos, others })
}

/// macOS leaves hidden files like `._DSC_0001.JPG` on memory cards. They aren't photos.
fn is_hidden(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

fn is_photo(file: &Path) -> bool {
    file.extension().is_some_and(|extension| {
        FILE_TYPES
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Reads a photo and turns it back into linear light.
pub(crate) fn read(file: &Path) -> Result<Picture, Error> {
    let photo = decode(file).map_err(|reason| Error::Photo {
        file: file.to_owned(),
        reason,
    })?;
    let (width, height) = (photo.width(), photo.height());
    let light = if photo.color().has_alpha() {
        let values = photo.into_rgba16().into_raw();
        values
            .par_chunks_exact(4)
            .map(|pixel| {
                let opacity = f32::from(pixel[3]) / f32::from(u16::MAX);
                [0, 1, 2].map(|channel| srgb::decode(pixel[channel]) * opacity)
            })
            .collect()
    } else {
        let values = photo.into_rgb16().into_raw();
        values
            .par_chunks_exact(3)
            .map(|pixel| [0, 1, 2].map(|channel| srgb::decode(pixel[channel])))
            .collect()
    };
    Ok(Picture {
        width,
        height,
        light,
    })
}

/// Reads the values in a file, or says in plain words why that can't be done.
fn decode(file: &Path) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::open(file).map_err(|reason| reason.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_MEMORY);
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
