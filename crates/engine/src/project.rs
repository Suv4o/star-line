use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::Error;

/// Everything the engine needs to know to make one stack. On disk it is a versioned JSON file:
///
/// ```json
/// {
///   "version": 1,
///   "photos": "path/to/the/photos",
///   "leave_out": ["photo 7.nef"],
///   "bring_back": ["photo 1.nef"],
///   "plain": false,
///   "straighten": false
/// }
/// ```
///
/// Everything except `version` and `photos` can be left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The folder that holds the sequence. Nothing is ever written to it.
    pub photos: PathBuf,
    /// The names of photos that aren't used, because the photographer says so.
    pub leave_out: Vec<String>,
    /// The names of photos that are used, even if Star Line would leave them out.
    pub bring_back: Vec<String>,
    /// Makes a plain stack, to compare a better one with: the brightest light at each point, with nothing evened out
    /// or taken away.
    pub plain: bool,
    /// Turns the frames of a plain stack back too if the camera moved. Then the two can be compared point by point. Any
    /// other stack does that by itself.
    pub straighten: bool,
}

/// The part that every version of the layout shares.
#[derive(Deserialize)]
struct AnyVersion {
    version: u32,
}

/// The layout of version 1. Unknown settings are refused, because ignoring one would quietly give a
/// different picture from the one that was asked for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version1 {
    #[serde(rename = "version")]
    _version: u32,
    photos: PathBuf,
    #[serde(default)]
    leave_out: Vec<String>,
    #[serde(default)]
    bring_back: Vec<String>,
    #[serde(default)]
    plain: bool,
    #[serde(default)]
    straighten: bool,
}

impl Project {
    pub fn new(photos: impl Into<PathBuf>) -> Self {
        Self {
            photos: photos.into(),
            leave_out: Vec::new(),
            bring_back: Vec::new(),
            plain: false,
            straighten: false,
        }
    }

    /// Opens a project file. A relative path in it counts from the folder the file is in.
    pub fn open(file: &Path) -> Result<Self, Error> {
        let invalid = |reason| Error::InvalidProject {
            file: file.to_owned(),
            reason,
        };
        let text = fs::read(file).map_err(|reason| Error::Project {
            file: file.to_owned(),
            reason,
        })?;
        // Some editors on Windows put a byte order mark in front of the text.
        let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text);

        let AnyVersion { version } = serde_json::from_slice(text).map_err(invalid)?;
        let project: Version1 = match version {
            1 => serde_json::from_slice(text).map_err(invalid)?,
            0 => {
                return Err(Error::UnknownProject {
                    file: file.to_owned(),
                    version,
                });
            }
            _ => {
                return Err(Error::NewerProject {
                    file: file.to_owned(),
                });
            }
        };
        let folder = file.parent().unwrap_or(Path::new(""));
        Ok(Self {
            photos: folder.join(project.photos),
            leave_out: project.leave_out,
            bring_back: project.bring_back,
            plain: project.plain,
            straighten: project.straighten,
        })
    }
}
