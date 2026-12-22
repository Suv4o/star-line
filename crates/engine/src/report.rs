use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::{Error, results};

/// What the engine found and did, for people and for the app to read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// The version of this document's layout.
    pub version: u32,
    /// The file names of the frames in the stack, in the order they were used.
    pub frames_used: Vec<String>,
    /// The other files in the photo folder. If it has RAW files, that is everything else, and
    /// otherwise anything that isn't a TIFF or a JPEG. Hidden files aren't listed.
    pub files_ignored: Vec<String>,
    /// The cameras that took the RAW frames. For TIFF and JPEG photos the list is empty.
    pub cameras: Vec<Camera>,
    /// How strongly red, green and blue were multiplied in every RAW frame, with green at 1. TIFF and
    /// JPEG photos have their white balance built in, so for them there is none.
    pub white_balance: Option<[f32; 3]>,
    /// The time from looking for the photos to the finished picture. Saving it isn't included.
    pub stacking_seconds: f64,
}

/// A camera model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Camera {
    /// The brand and the model, such as "Nikon D800".
    pub name: String,
    /// Whether Star Line has been tried on real nights from this brand.
    pub tested: bool,
}

impl Report {
    pub(crate) const VERSION: u32 = 1;

    /// Writes the report as JSON.
    pub fn write(&self, file: &Path) -> Result<(), Error> {
        results::save(file, |writer| {
            serde_json::to_writer_pretty(&mut *writer, self)?;
            writeln!(writer)
        })
    }
}
