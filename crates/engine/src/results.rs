//! Where results may go, and how they get there without touching a photo.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use same_file::is_same_file;

use crate::{Error, Project, photo};

impl Project {
    /// Refuses a folder for the results if it is the photo folder or inside it. If the photos are
    /// links, the folders of the originals count too. The folder itself may not exist yet, but the
    /// one around it has to.
    pub fn check_results_folder(&self, folder: &Path) -> Result<(), Error> {
        let mut photo_folders = BTreeSet::from([self.photos.clone()]);
        for file in photo::find(&self.photos)?.photos {
            // A photo that can't be found is reported when it is read.
            if let Ok(original) = file.canonicalize() {
                photo_folders.extend(original.parent().map(Path::to_owned));
            }
        }
        let existing = nearest_folder(folder).map_err(|reason| Error::ResultsFolder {
            folder: folder.to_owned(),
            reason,
        })?;
        // One folder can have several names, so ask the system whether two are the same.
        let is_photo_folder = |folder: &Path| {
            photo_folders
                .iter()
                .any(|photos| is_same_file(photos, folder).unwrap_or(false))
        };
        if existing.ancestors().any(is_photo_folder) {
            return Err(Error::InPhotoFolder {
                folder: folder.to_owned(),
            });
        }
        Ok(())
    }
}

/// A folder's real place, or that of the folder around it if it doesn't exist yet.
fn nearest_folder(folder: &Path) -> io::Result<PathBuf> {
    if folder.exists() {
        return folder.canonicalize();
    }
    let parent = folder.parent().ok_or(ErrorKind::NotFound)?;
    if parent.as_os_str().is_empty() {
        Path::new(".").canonicalize()
    } else {
        parent.canonicalize()
    }
}

/// Writes a new file next to `file`, then puts it in place. An earlier result is replaced and never
/// written into, because it could be a link to a photo.
pub(crate) fn save(
    file: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), Error> {
    let part = file.with_added_extension("part");
    let save = || {
        match fs::remove_file(&part) {
            Err(reason) if reason.kind() != ErrorKind::NotFound => return Err(reason),
            _ => {}
        }
        let mut writer = BufWriter::new(File::create_new(&part)?);
        write(&mut writer)?;
        writer.flush()?;
        drop(writer);
        fs::rename(&part, file)
    };
    save().map_err(|reason| Error::Write {
        file: file.to_owned(),
        reason,
    })
}
