//! Develops RAW files: from what each photosite recorded to linear sRGB light. LibRaw only unpacks.

use std::path::{Path, PathBuf};

use libraw::{Details, Layout, Raw, Turn, Values};
use rayon::prelude::*;

use crate::{Camera, Error, Picture, cut_off, demosaic};

/// From linear sRGB to CIE XYZ, as the sRGB standard gives it.
const SRGB_TO_XYZ: [[f32; 3]; 3] = [
    [0.4124, 0.3576, 0.1805],
    [0.2126, 0.7152, 0.0722],
    [0.0193, 0.1192, 0.9505],
];

/// The brands whose cameras Star Line has been tried with, on real nights.
const TESTED_BRANDS: [&str; 1] = ["Nikon"];

/// How to develop the RAW files of one sequence. Every frame is treated the same, so that nothing
/// changes from one to the next except the light.
pub(crate) struct Developer {
    /// How strongly red, green and blue are multiplied, with green at 1.
    pub white_balance: [f32; 3],
    /// Every camera of the sequence, in the order they turn up.
    pub cameras: Vec<Camera>,
    turn: Turn,
}

impl Developer {
    /// Looks at every file of a sequence, without unpacking any.
    pub fn new(files: &[PathBuf]) -> Result<Self, Error> {
        // Each file is closed again before the next one, because only a few may be open at once.
        let frames: Vec<_> = files
            .par_iter()
            .map(|file| {
                let (raw, frame) = open(file)?;
                Ok((frame.as_shot, raw.details().turn, camera(raw.details())))
            })
            .collect();
        let (mut as_shot, mut turns, mut cameras) = (Vec::new(), Vec::new(), Vec::new());
        for frame in frames {
            let (strengths, turn, camera) = frame?;
            as_shot.push(strengths);
            turns.push(turn);
            if !cameras.contains(&camera) {
                cameras.push(camera);
            }
        }
        Ok(Self {
            white_balance: middle_white_balance(&as_shot),
            cameras,
            turn: most_common(&turns),
        })
    }

    /// Reads a file and develops it.
    pub fn read(&self, file: &Path) -> Result<Picture, Error> {
        let (mut raw, frame) = open(file)?;
        let details = raw.details().clone();
        let values = raw.unpack().map_err(|reason| Error::Photo {
            file: file.to_owned(),
            reason: match reason {
                libraw::Error::Damaged => DAMAGED.to_owned(),
                reason => in_plain_words(reason),
            },
        })?;
        let light = develop(&values, &details, self.white_balance);
        Ok(finish(&light, &details, self.turn, frame.to_srgb))
    }
}

/// What a file says about its frame, made ready for developing it.
struct Frame {
    to_srgb: [[f32; 3]; 3],
    /// The white balance the camera chose, with green at 1.
    as_shot: [f32; 3],
}

fn open(file: &Path) -> Result<(Raw, Frame), Error> {
    let unreadable = |reason: String| Error::Photo {
        file: file.to_owned(),
        reason,
    };
    let raw = Raw::open(file).map_err(|reason| unreadable(in_plain_words(reason)))?;
    let details = raw.details();
    if details.layout == Layout::Other {
        return Err(unreadable(
            "this kind of RAW file can't be used yet. Small RAW files (sRAW, mRAW) are one example"
                .to_owned(),
        ));
    }
    let Some(matrix) = details.xyz_to_camera else {
        return Err(unreadable(format!(
            "the colours of this camera, {}, aren't known yet. Converting the file to DNG may help",
            camera(details).name
        )));
    };
    let srgb_to_camera = srgb_to_camera(matrix);
    let Some(to_srgb) = camera_to_srgb(srgb_to_camera) else {
        return Err(unreadable(DAMAGED.to_owned()));
    };
    // Some files don't say. Daylight is the best guess then.
    let as_shot = details
        .as_shot
        .unwrap_or_else(|| srgb_to_camera.map(|row| 1.0 / row.iter().sum::<f32>()));
    let frame = Frame {
        to_srgb,
        as_shot: as_shot.map(|strength| strength / as_shot[1]),
    };
    Ok((raw, frame))
}

const DAMAGED: &str = "the file is damaged or cut off, as if copying it had stopped halfway";

fn in_plain_words(reason: libraw::Error) -> String {
    match reason {
        libraw::Error::Open(reason) => reason.to_string(),
        libraw::Error::NotRaw | libraw::Error::Damaged => {
            "it isn't a RAW file, or it is damaged or cut off".to_owned()
        }
        libraw::Error::Compression => {
            "it is stored or compressed in a way that can't be read yet. \
             Nikon's High Efficiency is one example. Converting the file to DNG may help"
                .to_owned()
        }
        libraw::Error::TooLarge => "the picture is too large".to_owned(),
        libraw::Error::Other(number) => {
            format!("it can't be unpacked, for a reason LibRaw calls {number}")
        }
    }
}

fn camera(details: &Details) -> Camera {
    Camera {
        name: format!("{} {}", details.maker, details.model),
        tested: TESTED_BRANDS.contains(&details.maker.as_str()),
    }
}

/// The white balance in the middle of what the camera chose from frame to frame. A few odd frames,
/// such as test shots, don't move it.
fn middle_white_balance(as_shot: &[[f32; 3]]) -> [f32; 3] {
    [0, 1, 2].map(|colour| {
        let mut strengths: Vec<f32> = as_shot.iter().map(|strengths| strengths[colour]).collect();
        strengths.sort_by(f32::total_cmp);
        strengths[strengths.len() / 2]
    })
}

/// How most frames are turned. On its tripod a camera doesn't turn, but one that looks up at the sky can
/// lose track of which way is up.
fn most_common(turns: &[Turn]) -> Turn {
    let count = |turn: Turn| turns.iter().filter(|&&other| other == turn).count();
    // Of two that are as common as each other, the later one here counts.
    [Turn::Left, Turn::Right, Turn::Half, Turn::None]
        .into_iter()
        .max_by_key(|&turn| count(turn))
        .expect("there are four")
}

/// All three colours at every point, in the camera's own red, green and blue.
fn develop(values: &Values, details: &Details, white_balance: [f32; 3]) -> Vec<[f32; 3]> {
    let width = details.width;
    match details.layout {
        Layout::Bayer(pattern) => {
            let mut light = balanced(values, details, 1, white_balance, |row, column, _| {
                pattern[row % 2][column % 2].into()
            });
            if values.black_is_zero() {
                cut_off::undo(&mut light, width);
            }
            demosaic::bayer(&light, width, pattern)
        }
        Layout::XTrans(pattern) => {
            let light = balanced(values, details, 1, white_balance, |row, column, _| {
                pattern[row % 6][column % 6].into()
            });
            demosaic::x_trans(&light, width, pattern)
        }
        Layout::AllColours => {
            let light = balanced(values, details, 3, white_balance, |_, _, colour| colour);
            light.as_chunks().0.to_vec()
        }
        Layout::Other => unreachable!("such a file is refused when it is opened"),
    }
}

/// The recorded light: without the black level, with white balance, and 1 where the camera can't record
/// more. Every point has this many colours, and `colour` tells which one is at a row, a column and a
/// place within the point.
fn balanced(
    values: &Values,
    details: &Details,
    colours: usize,
    white_balance: [f32; 3],
    colour: impl Fn(usize, usize, usize) -> usize + Sync,
) -> Vec<f32> {
    // Every colour ends at the same brightness, so that a bright star's core stays white.
    let weakest = white_balance.into_iter().fold(f32::INFINITY, f32::min);
    let strengths = white_balance.map(|strength| strength / weakest);

    let mut light = vec![0.0; details.width * details.height * colours];
    light
        .par_chunks_exact_mut(details.width * colours)
        .zip(values.values.par_chunks(values.row_length))
        .enumerate()
        .for_each(|(row, (light, values_in_row))| {
            let points = light
                .chunks_exact_mut(colours)
                .zip(values_in_row.chunks(values.values_per_point));
            for (column, (light, recorded)) in points.enumerate() {
                for (place, (light, &value)) in light.iter_mut().zip(recorded).enumerate() {
                    let colour = colour(row, column, place);
                    let black = values.black(row, column, colour) as f32;
                    let share = (f32::from(value) - black) / (values.white as f32 - black);
                    *light = (share * strengths[colour]).min(1.0);
                }
            }
        });
    light
}

/// Cuts off the borders, turns the picture upright and changes the camera's colours to sRGB.
fn finish(light: &[[f32; 3]], details: &Details, turn: Turn, to_srgb: [[f32; 3]; 3]) -> Picture {
    let crop = details.crop;
    let (width, height) = match turn {
        Turn::None | Turn::Half => (crop.width, crop.height),
        Turn::Left | Turn::Right => (crop.height, crop.width),
    };
    let mut picture = Picture::black(width as u32, height as u32);
    picture
        .light
        .par_chunks_exact_mut(width)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, point) in row.iter_mut().enumerate() {
                let (column, row) = match turn {
                    Turn::None => (x, y),
                    Turn::Half => (crop.width - 1 - x, crop.height - 1 - y),
                    Turn::Right => (y, crop.height - 1 - x),
                    Turn::Left => (crop.width - 1 - y, x),
                };
                let from = (row + crop.top) * details.width + column + crop.left;
                *point = times(to_srgb, light[from]);
            }
        });
    picture
}

/// What the camera sees of red, green and blue sRGB light, before white balance.
fn srgb_to_camera(xyz_to_camera: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let columns = [0, 1, 2].map(|column| SRGB_TO_XYZ.map(|row| row[column]));
    xyz_to_camera.map(|row| columns.map(|column| dot(row, column)))
}

/// From the camera's colours, after white balance, to linear sRGB. White stays white. `None` if this
/// can't be a camera, because it doesn't see white or can't tell the three colours apart.
fn camera_to_srgb(srgb_to_camera: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let white = srgb_to_camera.map(|row| row.iter().sum::<f32>());
    if !white.iter().all(|&white| white > 0.0) {
        return None;
    }
    inverse([0, 1, 2].map(|row| srgb_to_camera[row].map(|value| value / white[row])))
}

/// `None` if there is none, or only one with uselessly large numbers. The lowest determinant in LibRaw's
/// table of cameras is 0.04.
fn inverse(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    // The columns of the inverse, before dividing by the determinant.
    let columns = [cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1])];
    let determinant = dot(m[0], columns[0]);
    let is_useful = determinant.is_finite() && determinant.abs() > 0.01;
    is_useful.then(|| [0, 1, 2].map(|row| columns.map(|column| column[row] / determinant)))
}

fn times(matrix: [[f32; 3]; 3], colour: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| dot(row, colour))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
