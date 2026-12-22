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
    /// The other files in the photo folder: anything that isn't a TIFF or a JPEG. Hidden files
    /// aren't listed.
    pub files_ignored: Vec<String>,
    /// The time from looking for the photos to the finished picture. Saving it isn't included.
    pub stacking_seconds: f64,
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
