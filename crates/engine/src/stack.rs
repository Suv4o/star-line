use std::path::PathBuf;
use std::time::Instant;

use rayon::prelude::*;

use crate::photo::Reader;
use crate::{Error, Picture, Project, Report, photo};

/// Makes the plain stack of a project's photos: the brightest light at each point.
pub fn stack(project: &Project) -> Result<(Picture, Report), Error> {
    let started = Instant::now();
    let folder = photo::find(&project.photos)?;
    let reader = Reader::new(&folder)?;
    let mut stack: Option<Picture> = None;
    for file in &folder.photos {
        let photo = reader.read(file)?;
        let Some(stack) = &mut stack else {
            stack = Some(photo);
            continue;
        };
        let (size, expected) = ((photo.width, photo.height), (stack.width, stack.height));
        if size != expected {
            return Err(Error::Size {
                file: file.clone(),
                size,
                expected,
            });
        }
        keep_brightest(stack, &photo);
    }
    let stack = stack.expect("a photo folder has at least one photo");
    let report = Report {
        version: Report::VERSION,
        frames_used: names(&folder.photos),
        files_ignored: names(&folder.others),
        cameras: reader.cameras().to_vec(),
        white_balance: reader.white_balance(),
        stacking_seconds: started.elapsed().as_secs_f64(),
    };
    Ok((stack, report))
}

fn names(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .filter_map(|file| file.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// Keeps whichever is brighter at each point. The choice is made by brightness and takes all three
/// colours together, because choosing per colour tints faint trails.
///
/// In very noisy photos the sky still takes on a slight tint, because the plain stack keeps the
/// brightest noise at each point.
fn keep_brightest(stack: &mut Picture, photo: &Picture) {
    stack
        .light
        .par_iter_mut()
        .zip(&photo.light)
        .for_each(|(kept, light)| {
            if brightness(*light) > brightness(*kept) {
                *kept = *light;
            }
        });
}

/// How bright linear sRGB light looks (the Rec. 709 weights).
fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}
