//! Develops RAW files: from what each photosite recorded to linear sRGB light. LibRaw only unpacks.
//!
//! The steps from [`RawFrame`] to light are here twice: for the processor, and in `graphics_card.wgsl` for
//! the graphics card.

use std::ops::Range;
use std::path::{Path, PathBuf};

use libraw::{Crop, Details, Layout, Raw, Turn, Values};
use rayon::prelude::*;

use crate::cut_off::CutOff;
use crate::{Camera, Error, Picture, demosaic};

/// From linear sRGB to CIE XYZ, as the sRGB standard gives it.
const SRGB_TO_XYZ: [[f32; 3]; 3] = [
    [0.4124, 0.3576, 0.1805],
    [0.2126, 0.7152, 0.0722],
    [0.0193, 0.1192, 0.9505],
];

/// The brands whose cameras Star Line has been tried with, on real nights.
const TESTED_BRANDS: [&str; 1] = ["Nikon"];

/// What the RAW files of one sequence have in common. Every frame is treated the same, so that nothing
/// changes from one to the next except the light.
pub(crate) struct Sequence {
    /// How strongly red, green and blue are multiplied, with green at 1.
    pub white_balance: [f32; 3],
    /// The camera that took the photos.
    pub cameras: Vec<Camera>,
    /// How to turn the pictures upright.
    pub turn: Turn,
    /// The number of values in the largest frame.
    pub most_values: usize,
}

impl Sequence {
    /// Looks at every file of a sequence, without unpacking any.
    pub fn new(files: &[PathBuf]) -> Result<Self, Error> {
        // Each file is closed again before the next one, because only a few may be open at once.
        let frames: Vec<_> = files
            .par_iter()
            .map(|file| {
                let (raw, colours) = open(file)?;
                Ok((colours.as_shot, raw.details().clone()))
            })
            .collect();
        let (mut as_shot, mut turns, mut first) = (Vec::new(), Vec::new(), None);
        let mut most_values = 0;
        for (file, frame) in files.iter().zip(frames) {
            let (strengths, details) = frame?;
            as_shot.push(strengths);
            turns.push(details.turn);
            let per_point = match details.layout {
                Layout::AllColours => 4, // or 3, but only unpacking tells
                _ => 1,
            };
            most_values = most_values.max(details.width * details.height * per_point);
            let camera = camera(&details);
            match &first {
                None => first = Some((details.model, camera)),
                // If a file lost its brand, LibRaw makes one up or takes it from the model's name.
                Some((model, first)) if *model == details.model || *first == camera => {}
                // Usually these were found before and left out. LibRaw also knows files in which we don't
                // find any details.
                Some((_, first)) => {
                    return Err(Error::SeveralCameras {
                        file: file.clone(),
                        camera: camera.name,
                        expected: first.name.clone(),
                    });
                }
            }
        }
        Ok(Self {
            white_balance: middle_white_balance(&as_shot),
            cameras: first.into_iter().map(|(_, camera)| camera).collect(),
            turn: most_common(&turns),
            most_values,
        })
    }

    /// Unpacks a file.
    pub fn read(&self, file: &Path) -> Result<RawFrame, Error> {
        let (mut raw, colours) = open(file)?;
        let details = raw.details().clone();
        let values = raw.unpack().map_err(|reason| Error::Photo {
            file: file.to_owned(),
            reason: match reason {
                libraw::Error::Damaged => DAMAGED.to_owned(),
                reason => in_plain_words(reason),
            },
        })?;
        Ok(RawFrame::new(
            &values,
            &details,
            self.white_balance,
            colours.to_srgb,
        ))
    }
}

/// An unpacked RAW file, with everything that is needed to develop it.
pub(crate) struct RawFrame {
    /// What the visible part of the sensor recorded, row by row.
    pub values: Vec<u16>,
    pub values_per_point: usize,
    pub width: usize,
    pub height: usize,
    pub layout: Layout,
    pub levels: Levels,
    /// If the camera cut off everything below black, what is needed to undo that.
    pub cut_off: Option<CutOff>,
    /// The part of the picture that is kept.
    pub crop: Crop,
    /// From the camera's colours, after white balance, to linear sRGB.
    pub to_srgb: [[f32; 3]; 3],
}

/// How recorded values become light: without the black level, with white balance, and 1 where the camera
/// can't record more.
pub(crate) struct Levels {
    /// After how many rows and columns they start again from the first one.
    pub rows: usize,
    pub columns: usize,
    /// For each place, row by row, the black level and what to multiply by after taking that away. If all
    /// colours are recorded everywhere, a place has three of them.
    pub black_and_strength: Vec<[f32; 2]>,
}

impl Levels {
    fn new(values: &Values, layout: Layout, white_balance: [f32; 3]) -> Self {
        // Every colour ends at the same brightness, so that a bright star's core stays white.
        let weakest = white_balance.into_iter().fold(f32::INFINITY, f32::min);
        let level = |row, column, colour: usize| {
            let black = values.black(row, column, colour) as f32;
            let strength = white_balance[colour] / weakest;
            [black, strength / (values.white as f32 - black)]
        };
        let (mut rows, mut columns) = values.black_repeats();
        if let Layout::XTrans(_) = layout {
            (rows, columns) = (6 * rows, 6 * columns);
        }
        let places = (0..rows).flat_map(|row| (0..columns).map(move |column| (row, column)));
        let black_and_strength = match layout {
            Layout::AllColours => places
                .flat_map(|(row, column)| [0, 1, 2].map(|colour| level(row, column, colour)))
                .collect(),
            _ => places
                .map(|(row, column)| level(row, column, colour_at(layout, row, column)))
                .collect(),
        };
        Self {
            rows,
            columns,
            black_and_strength,
        }
    }

    /// The black level and what to multiply by, for the green light of each column in one row. That is 0 where no
    /// green is recorded.
    pub fn of_green(
        &self,
        layout: Layout,
        row: usize,
        columns: Range<usize>,
    ) -> (Vec<f32>, Vec<f32>) {
        let (row, first) = (row % self.rows, row % self.rows * self.columns);
        let green = |column: usize| {
            let column = column % self.columns;
            if let Layout::AllColours = layout {
                return self.black_and_strength[(first + column) * 3 + 1].into();
            }
            let [black, strength] = self.black_and_strength[first + column];
            let is_green = colour_at(layout, row, column) == 1;
            (black, if is_green { strength } else { 0.0 })
        };
        columns.map(green).unzip()
    }

    /// The light of the values in one row, of which each point has `per_point`. If there are more values
    /// than colours, the others are left out.
    pub fn light_in_row(&self, row: usize, values: &[u16], per_point: usize, light: &mut [f32]) {
        let colours = self.black_and_strength.len() / (self.rows * self.columns);
        let in_row = self.columns * colours;
        let levels = &self.black_and_strength[row % self.rows * in_row..][..in_row];
        let levels = levels.chunks_exact(colours).cycle();
        let points = light.chunks_exact_mut(colours);
        for ((light, values), levels) in points.zip(values.chunks_exact(per_point)).zip(levels) {
            for ((light, &value), [black, strength]) in light.iter_mut().zip(values).zip(levels) {
                *light = ((f32::from(value) - black) * strength).min(1.0);
            }
        }
    }
}

/// The colour a photosite sees: 0 is red, 1 green, 2 blue.
pub(crate) fn colour_at(layout: Layout, row: usize, column: usize) -> usize {
    match layout {
        Layout::Bayer(pattern) => pattern[row % 2][column % 2].into(),
        Layout::XTrans(pattern) => pattern[row % 6][column % 6].into(),
        Layout::AllColours => unreachable!("every point has all three"),
        Layout::Other => unreachable!("such a file is refused when it is opened"),
    }
}

impl RawFrame {
    fn new(
        from: &Values,
        details: &Details,
        white_balance: [f32; 3],
        to_srgb: [[f32; 3]; 3],
    ) -> Self {
        let (width, layout) = (details.width, details.layout);
        let values_per_point = from.values_per_point;
        let rows = from.values.chunks(from.row_length);
        let mut values = Vec::with_capacity(width * details.height * values_per_point);
        rows.for_each(|row| values.extend_from_slice(&row[..width * values_per_point]));
        let levels = Levels::new(from, layout, white_balance);
        let is_cut_off = matches!(layout, Layout::Bayer(_)) && from.black_is_zero();
        let cut_off = is_cut_off.then(|| {
            CutOff::measure(&values, width, |row, column| {
                levels.black_and_strength[row * levels.columns + column][1]
            })
        });
        Self {
            values,
            values_per_point,
            width,
            height: details.height,
            layout,
            levels,
            cut_off,
            crop: details.crop,
            to_srgb,
        }
    }

    /// Develops the frame on the processor.
    pub fn develop(&self) -> Picture {
        let light = match self.layout {
            Layout::Bayer(pattern) => {
                let mut light = self.light(1);
                if let Some(cut_off) = &self.cut_off {
                    cut_off.undo(&mut light, self.width);
                }
                demosaic::bayer(&light, self.width, pattern)
            }
            Layout::XTrans(pattern) => demosaic::x_trans(&self.light(1), self.width, pattern),
            Layout::AllColours => self.light(3).as_chunks().0.to_vec(),
            Layout::Other => unreachable!("such a file is refused when it is opened"),
        };
        self.finish(&light)
    }

    /// The recorded light, with this many colours at every point.
    fn light(&self, colours: usize) -> Vec<f32> {
        let mut light = vec![0.0; self.width * self.height * colours];
        light
            .par_chunks_exact_mut(self.width * colours)
            .zip(self.values.par_chunks(self.width * self.values_per_point))
            .enumerate()
            .for_each(|(row, (light, values))| {
                self.levels
                    .light_in_row(row, values, self.values_per_point, light);
            });
        light
    }

    /// Cuts off the borders and changes the camera's colours to sRGB.
    fn finish(&self, light: &[[f32; 3]]) -> Picture {
        let crop = self.crop;
        let mut picture = Picture::black(crop.width as u32, crop.height as u32);
        picture
            .light
            .par_chunks_exact_mut(crop.width)
            .enumerate()
            .for_each(|(row, points)| {
                let from = (row + crop.top) * self.width + crop.left;
                for (point, &light) in points.iter_mut().zip(&light[from..]) {
                    *point = times(self.to_srgb, light);
                }
            });
        picture
    }
}

/// What a file says about its colours.
struct Colours {
    to_srgb: [[f32; 3]; 3],
    /// The white balance the camera chose, with green at 1.
    as_shot: [f32; 3],
}

fn open(file: &Path) -> Result<(Raw, Colours), Error> {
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
    let colours = Colours {
        to_srgb,
        as_shot: as_shot.map(|strength| strength / as_shot[1]),
    };
    Ok((raw, colours))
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

pub(crate) fn times(matrix: [[f32; 3]; 3], colour: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| dot(row, colour))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
