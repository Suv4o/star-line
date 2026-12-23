//! Unpacks RAW files with LibRaw, and nothing more: the values each photosite recorded, and what the
//! file says about them. Black level, white balance, colour and demosaicing are left to the engine.
//!
//! LibRaw's source is in the folder `LibRaw`, unchanged. We use it under its LGPL-2.1 option. `build.rs`
//! corrects one line of it in a copy.

#![allow(unsafe_code)] // calling C++ needs it

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::path::Path;
use std::{ptr, slice};

/// Why a file can't be unpacked.
#[derive(Debug)]
pub enum Error {
    /// The system can't open the file.
    Open(std::io::Error),
    /// It isn't a RAW file, or not one LibRaw knows.
    NotRaw,
    /// It is a RAW file, stored or compressed in a way LibRaw can't undo.
    Compression,
    /// Part of the file is missing or makes no sense.
    Damaged,
    /// The picture doesn't fit in memory, or claims a size that can't be true.
    TooLarge,
    /// Anything else, with LibRaw's number for it.
    Other(i32),
}

/// What a file says about its picture. Rows and columns count from the top left of the visible part.
#[derive(Clone, Debug)]
pub struct Details {
    /// The maker's short name, such as "Nikon".
    pub maker: String,
    pub model: String,
    /// The size of the visible part of the sensor, borders the camera hides included.
    pub width: usize,
    pub height: usize,
    /// The part the camera itself shows.
    pub crop: Crop,
    /// How to turn the picture upright.
    pub turn: Turn,
    pub layout: Layout,
    /// How strongly the camera multiplies red, green and blue for its own white balance.
    pub as_shot: Option<[f32; 3]>,
    /// From CIE XYZ to the camera's red, green and blue, in daylight. `None` if the camera is unknown.
    pub xyz_to_camera: Option<[[f32; 3]; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    None,
    Half,
    /// A quarter turn clockwise.
    Right,
    /// A quarter turn anticlockwise.
    Left,
}

/// How the colours are spread over the photosites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One colour per photosite (0 red, 1 green, 2 blue) in a pattern of two by two.
    Bayer([[u8; 2]; 2]),
    /// One colour per photosite in Fujifilm's pattern of six by six. Any three by three photosites have
    /// all three colours.
    XTrans([[u8; 6]; 6]),
    /// Red, green and blue at every point.
    AllColours,
    /// Something else, such as four different colours, none, or photosites that sit at an angle.
    Other,
}

/// The unpacked values.
pub struct Values<'a> {
    /// All values, row by row. The first is the top left of the visible part.
    pub values: &'a [u16],
    /// The distance from one row to the next, and from one point to the next, in values.
    pub row_length: usize,
    pub values_per_point: usize,
    /// The value of a point that is fully exposed. It is above every black level.
    pub white: u32,
    black: Black<'a>,
}

struct Black<'a> {
    by_colour: [u32; 4],
    /// LibRaw's own number for the pattern, which tells the two greens of a Bayer pattern apart.
    filters: Option<u32>,
    rows: usize,
    columns: usize,
    pattern: &'a [u32],
}

impl Values<'_> {
    /// The value of a point without any light, as this file gives it. It can differ from place to
    /// place: the two greens of a Bayer pattern, for example, may each have their own.
    pub fn black(&self, row: usize, column: usize, colour: usize) -> u32 {
        let black = &self.black;
        let colour = match black.filters {
            Some(filters) => colour_at(filters, row, column),
            None => colour,
        };
        let place = match black.rows * black.columns {
            0 => 0,
            _ => black.pattern[row % black.rows * black.columns + column % black.columns],
        };
        black.by_colour[colour] + place
    }

    /// After how many rows and columns the black level starts again from the first one.
    pub fn black_repeats(&self) -> (usize, usize) {
        let black = &self.black;
        let (rows, columns) = match black.rows * black.columns {
            0 => (1, 1),
            _ => (black.rows, black.columns),
        };
        match black.filters {
            Some(_) => (8 * rows, 2 * columns), // as far as `colour_at` looks
            None => (rows, columns),
        }
    }

    /// Whether the camera sets black to 0 everywhere, which leaves no room for anything below it.
    pub fn black_is_zero(&self) -> bool {
        let black = &self.black;
        black
            .by_colour
            .iter()
            .chain(black.pattern)
            .all(|&value| value == 0)
    }
}

/// An open RAW file.
pub struct Raw {
    handle: *mut c_void,
    filters: u32,
    dng: bool,
    details: Details,
}

// SAFETY: LibRaw keeps everything about a file in its own object, so an object may move between threads.
unsafe impl Send for Raw {}

impl Raw {
    /// Opens a file, only for reading, and reads its details.
    pub fn open(file: &Path) -> Result<Self, Error> {
        // LibRaw doesn't say why a file can't be opened. The system does.
        File::open(file).map_err(Error::Open)?;

        // SAFETY: it needs nothing from us, and returns null if there isn't enough memory.
        let handle = unsafe { star_line_raw_new() };
        if handle.is_null() {
            return Err(Error::TooLarge);
        }
        // From here on, dropping `raw` frees the handle.
        let mut raw = Raw {
            handle,
            filters: 0,
            dng: false,
            details: Details::from_c(&CDetails::default()),
        };
        let mut details = CDetails::default();
        let path = path_for_c(file);
        // SAFETY: the handle isn't null, the path ends with a zero, and `details` has the layout of the
        // shim's `StarLineDetails`.
        match unsafe { star_line_raw_open(raw.handle, path.as_ptr(), &mut details) } {
            SUCCESS => {}
            FILE_UNSUPPORTED => return Err(Error::NotRaw),
            code => return Err(error(code)),
        }
        raw.filters = details.filters;
        raw.dng = details.dng != 0;
        raw.details = Details::from_c(&details);
        Ok(raw)
    }

    pub fn details(&self) -> &Details {
        &self.details
    }

    /// Unpacks the values of every photosite.
    pub fn unpack(&mut self) -> Result<Values<'_>, Error> {
        let mut found = CValues {
            values: ptr::null(),
            rows: 0,
            columns: 0,
            row_length: 0,
            values_per_point: 0,
            black: 0,
            black_by_colour: [0; 4],
            black_rows: 0,
            black_columns: 0,
            black_pattern: ptr::null(),
            white: 0,
        };
        // SAFETY: the handle isn't null, and `found` has the layout of the shim's `StarLineValues`.
        match unsafe { star_line_raw_unpack(self.handle, &mut found) } {
            SUCCESS => {}
            FILE_UNSUPPORTED => return Err(Error::Compression),
            code => return Err(error(code)),
        }
        let (row_length, per_point) = (found.row_length as usize, found.values_per_point as usize);
        let fits = match self.details.layout {
            Layout::Bayer(_) | Layout::XTrans(_) => per_point == 1,
            Layout::AllColours => per_point >= 3,
            Layout::Other => true,
        };
        if !fits {
            return Err(Error::Compression);
        }
        let (width, height) = (self.details.width, self.details.height);
        if height == 0 || height > found.rows as usize || width > found.columns as usize {
            return Err(Error::Damaged);
        }
        let length = row_length * (height - 1) + width * per_point;
        // SAFETY: the shim checked that whole rows are this long, and the line above that they are all
        // there. They live as long as `self`, which can't change while they are borrowed.
        let values = unsafe { slice::from_raw_parts(found.values, length) };
        let is_mosaic = per_point == 1;
        if is_mosaic && self.is_damaged(values, row_length, found.white) {
            return Err(Error::Damaged);
        }
        let (rows, columns) = (found.black_rows as usize, found.black_columns as usize);
        // SAFETY: the shim checked that the pattern fits in LibRaw's table, which lives as long as `self`.
        let pattern = unsafe { slice::from_raw_parts(found.black_pattern, rows * columns) };
        let black = Black {
            by_colour: found
                .black_by_colour
                .map(|black| black.saturating_add(found.black)),
            filters: matches!(self.details.layout, Layout::Bayer(_)).then_some(self.filters),
            rows,
            columns,
            pattern,
        };
        let blackest = black
            .by_colour
            .iter()
            .max()
            .expect("there are four")
            .saturating_add(black.pattern.iter().max().copied().unwrap_or(0));
        if found.white <= blackest {
            return Err(Error::Damaged);
        }
        Ok(Values {
            values,
            row_length,
            values_per_point: per_point,
            white: found.white,
            black,
        })
    }
}

impl Raw {
    /// Looks for damage that LibRaw passes over in silence, in what the photosites recorded.
    fn is_damaged(&self, values: &[u16], row_length: usize, white: u32) -> bool {
        const BLOCK: usize = 64;
        let width = self.details.width;
        let rows = || values.chunks(row_length).map(|row| &row[..width]);

        // A camera can't record values with more digits than its white level has. Only a DNG states that
        // level itself. For other files it comes from LibRaw's table, which could be wrong.
        let most = u32::MAX.checked_shr(white.leading_zeros()).unwrap_or(0);
        if self.dng && rows().flatten().any(|&value| u32::from(value) > most) {
            return true;
        }
        // Where LibRaw couldn't read anything the values are 0. Black isn't: even in a camera that sets
        // it to 0, noise lifts many photosites above it.
        let mut has_light = vec![false; width / BLOCK];
        for (number, row) in rows().enumerate() {
            for (has_light, block) in has_light.iter_mut().zip(row.as_chunks::<BLOCK>().0) {
                *has_light |= block.iter().any(|&value| value != 0);
            }
            if number % BLOCK == BLOCK - 1 {
                if has_light.contains(&false) {
                    return true;
                }
                has_light.fill(false);
            }
        }
        false
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: the handle came from `star_line_raw_new`, and nothing uses it after this.
        unsafe { star_line_raw_free(self.handle) }
    }
}

impl Details {
    fn from_c(found: &CDetails) -> Self {
        let as_shot = [0, 1, 2].map(|colour| found.as_shot[colour]);
        let matrix = [0, 1, 2].map(|colour| found.xyz_to_camera[colour]);
        Self {
            maker: text(&found.maker),
            model: text(&found.model),
            width: found.width as usize,
            height: found.height as usize,
            crop: Crop {
                left: found.crop_left as usize,
                top: found.crop_top as usize,
                width: found.crop_width as usize,
                height: found.crop_height as usize,
            },
            turn: match found.flip {
                3 => Turn::Half,
                5 => Turn::Left,
                6 => Turn::Right,
                _ => Turn::None,
            },
            layout: found.layout(),
            as_shot: as_shot
                .iter()
                .all(|&strength| strength.is_finite() && strength > 0.0)
                .then_some(as_shot),
            xyz_to_camera: matrix
                .iter()
                .all(|row| row.iter().any(|&value| value != 0.0))
                .then_some(matrix),
        }
    }
}

impl CDetails {
    fn layout(&self) -> Layout {
        const X_TRANS: u32 = 9;
        if self.unusual != 0 || self.colours != 3 {
            return Layout::Other;
        }
        match self.filters {
            0 => Layout::AllColours,
            X_TRANS => {
                let pattern = self.xtrans.map(|row| row.map(|colour| colour as u8));
                let is_near = |colour: u8, from: usize| {
                    let (row, column) = (from / 6, from % 6);
                    (0..9).any(|step| {
                        pattern[(row + step / 3) % 6][(column + step % 3) % 6] == colour
                    })
                };
                let all_are_near = (0..36).all(|from| (0..3).all(|colour| is_near(colour, from)));
                if all_are_near && pattern.iter().flatten().all(|&colour| colour < 3) {
                    Layout::XTrans(pattern)
                } else {
                    Layout::Other
                }
            }
            // Smaller numbers stand for layouts of their own.
            1..1000 => Layout::Other,
            filters => {
                let colour = |row, column| match colour_at(filters, row, column) {
                    3 => 1, // the second green
                    colour => colour as u8,
                };
                let pattern = [0, 1].map(|row| [0, 1].map(|column| colour(row, column)));
                let repeats = (2..8).all(|row| {
                    (0..2).all(|column| colour(row, column) == pattern[row % 2][column])
                });
                let mut colours = pattern.concat();
                colours.sort();
                let greens_touch_corners =
                    pattern[0][0] == pattern[1][1] || pattern[0][1] == pattern[1][0];
                if repeats && colours == [0, 1, 1, 2] && greens_touch_corners {
                    Layout::Bayer(pattern)
                } else {
                    Layout::Other
                }
            }
        }
    }
}

/// The colour of a photosite in LibRaw's packed pattern: two bits each, for eight rows of two columns.
/// 3 is the green next to blue.
fn colour_at(filters: u32, row: usize, column: usize) -> usize {
    (filters >> ((row % 8 * 2 + column % 2) * 2) & 3) as usize
}

fn text(from: &[c_char; 64]) -> String {
    // SAFETY: the shim always ends the text with a zero.
    let text = unsafe { CStr::from_ptr(from.as_ptr()) };
    text.to_string_lossy().trim().to_owned()
}

fn error(code: c_int) -> Error {
    match code {
        -100_009 | -100_008 => Error::Damaged,
        -100_007 | -100_012 | -100_013 => Error::TooLarge,
        code => Error::Other(code),
    }
}

#[cfg(windows)]
fn path_for_c(file: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    file.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(not(windows))]
fn path_for_c(file: &Path) -> std::ffi::CString {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(file.as_os_str().as_bytes())
        .expect("the system opened this path, so there is no zero in it")
}

// The C side, in `shim.cpp`.

const SUCCESS: c_int = 0;
const FILE_UNSUPPORTED: c_int = -2;

#[repr(C)]
struct CDetails {
    maker: [c_char; 64],
    model: [c_char; 64],
    width: u32,
    height: u32,
    crop_left: u32,
    crop_top: u32,
    crop_width: u32,
    crop_height: u32,
    flip: i32,
    colours: u32,
    filters: u32,
    xtrans: [[c_char; 6]; 6],
    as_shot: [f32; 4],
    xyz_to_camera: [[f32; 3]; 4],
    /// Small RAW, photosites that sit at an angle or aren't square, or colours in layers (Foveon).
    unusual: u32,
    dng: u32,
}

impl Default for CDetails {
    fn default() -> Self {
        // SAFETY: it holds plain numbers only, for which all zeros is a fine value.
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
struct CValues {
    values: *const u16,
    rows: u32,
    columns: u32,
    row_length: u32,
    values_per_point: u32,
    black: u32,
    black_by_colour: [u32; 4],
    black_rows: u32,
    black_columns: u32,
    black_pattern: *const u32,
    white: u32,
}

#[cfg(windows)]
type PathChar = u16;
#[cfg(not(windows))]
type PathChar = c_char;

unsafe extern "C" {
    fn star_line_raw_new() -> *mut c_void;
    fn star_line_raw_free(raw: *mut c_void);
    fn star_line_raw_open(raw: *mut c_void, file: *const PathChar, details: *mut CDetails)
    -> c_int;
    fn star_line_raw_unpack(raw: *mut c_void, values: *mut CValues) -> c_int;
}
