use std::io;
use std::path::PathBuf;

/// What went wrong, worded for the photographer. Names the file or folder, if it is about one.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("can't open the project {}: {reason}", file.display())]
    Project { file: PathBuf, reason: io::Error },
    #[error("{} isn't a project file, or has a mistake in it: {reason}", file.display())]
    InvalidProject {
        file: PathBuf,
        reason: serde_json::Error,
    },
    #[error("can't open the project {}: it was made by a newer version of Star Line", file.display())]
    NewerProject { file: PathBuf },
    #[error("can't open the project {}: there is no version {version} of project files", file.display())]
    UnknownProject { file: PathBuf, version: u32 },
    #[error("can't open the folder {}: {reason}", folder.display())]
    Folder { folder: PathBuf, reason: io::Error },
    #[error("{} is a file. Choose the folder that holds the photos", file.display())]
    NotAFolder { file: PathBuf },
    #[error("there are no RAW, TIFF or JPEG photos in {}", folder.display())]
    NoPhotos { folder: PathBuf },
    #[error(
        "the project leaves out or brings back {photo}, but that isn't among the photos in {}",
        folder.display()
    )]
    UnknownPhoto { photo: String, folder: PathBuf },
    #[error("the project both leaves out and brings back {photo}. Choose one of them")]
    LeftOutAndBroughtBack { photo: String },
    #[error(
        "the project brings back {photo}, but another camera took it than the others, and photos of two cameras \
         can't be in one picture"
    )]
    BroughtBackFromOtherCamera { photo: String },
    #[error("every photo in {} is left out. Bring back at least one", folder.display())]
    EverythingLeftOut { folder: PathBuf },
    #[error("can't read {}: {reason}", file.display())]
    Photo { file: PathBuf, reason: String },
    #[error(
        "{} is {} × {} px, but the photos before it are {} × {} px",
        file.display(), size.0, size.1, expected.0, expected.1
    )]
    Size {
        file: PathBuf,
        size: (usize, usize),
        expected: (usize, usize),
    },
    #[error(
        "{} was taken with a {camera}, but the photos before it with a {expected}. Put the photos of each \
         camera in a folder of their own",
        file.display()
    )]
    SeveralCameras {
        file: PathBuf,
        camera: String,
        expected: String,
    },
    #[error("can't use the graphics card: {reason}")]
    GraphicsCard { reason: String },
    #[error(
        "{} is in the photo folder, and Star Line never writes there. Choose another folder for the results",
        folder.display()
    )]
    InPhotoFolder { folder: PathBuf },
    #[error("can't put the results in {}: the folder around it doesn't exist or can't be opened ({reason})", folder.display())]
    ResultsFolder { folder: PathBuf, reason: io::Error },
    #[error("can't write {}: {reason}", file.display())]
    Write { file: PathBuf, reason: io::Error },
}
