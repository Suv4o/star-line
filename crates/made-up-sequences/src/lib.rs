//! Draws made-up star-trail sequences: known stars turning around a known pole. The right answer is
//! known, so tests can check a finished picture against it on any computer, without anyone's photos.
//!
//! A frame is drawn in four stages, and each stage is one function:
//!
//! 1. [`MadeUpSequence::capture_time`]: when the frame was taken.
//! 2. [`MadeUpSequence::star_position`]: where a star is at that moment.
//! 3. `light`: the light that reaches the camera while the shutter is open.
//! 4. `Photo::write`: the file the camera saves, with its [`Details`].
//!
//! To add an effect (dusk, a pause, clouds, hot pixels...), add a field to [`MadeUpSequence`] that is
//! off by default, and read it in the one stage it belongs to. Sequences without it stay the same.
//! What only changes the details, such as a wrong clock, needs no field: use [`MadeUpSequence::write_with`].

mod details;
mod photo;
mod raw;

use std::f64::consts::TAU;
use std::io;
use std::path::{Path, PathBuf};

pub use details::Details;
pub use photo::FileType;
use photo::Photo;
pub use raw::{Camera, Mosaic};

/// The time the sky takes to turn around once.
const SIDEREAL_DAY_SECONDS: f64 = 86_164.090_5;

/// How far a star's light spreads around its centre (the sigma of a Gaussian), in pixels.
const STAR_SPREAD: f64 = 0.9;

/// One star, placed by its distance and direction from the pole.
#[derive(Clone, Debug)]
pub struct Star {
    /// Distance from the pole, in pixels.
    pub distance: f64,
    /// Direction from the pole when the first frame starts: degrees anticlockwise from the right.
    pub angle: f64,
    /// Linear light (red, green, blue) at the star's centre if it stood still for a whole frame.
    /// A moving star spreads the same light along its path.
    pub colour: [f64; 3],
}

/// The land below the sky. It hides the stars behind it.
#[derive(Clone, Copy, Debug)]
pub struct Foreground {
    /// The first row of the picture that belongs to it.
    pub top: u32,
    /// Its linear light, the same everywhere.
    pub light: [f64; 3],
}

/// The settings for one made-up sequence. Positions are in pixels from the centre of the top-left
/// pixel, and light is linear, from 0 (black) to 1 (white).
#[derive(Clone, Debug)]
pub struct MadeUpSequence {
    pub width: u32,
    pub height: u32,
    /// The point the sky turns around, anticlockwise as in the northern sky.
    pub pole: (f64, f64),
    pub stars: Vec<Star>,
    /// The light of the empty sky.
    pub sky: [f64; 3],
    pub foreground: Option<Foreground>,
    pub frames: u32,
    pub exposure_seconds: f64,
    /// The time between the end of one exposure and the start of the next.
    pub dead_seconds: f64,
    /// Where the camera paused: the frame after each pause, and how many seconds it adds.
    pub pauses: Vec<(u32, f64)>,
    /// What takes the photos.
    pub camera: Camera,
}

/// A clear two-hour night: 24 frames of 5 minutes, with trails 7 px apart and nothing within 10 px of
/// the pole.
impl Default for MadeUpSequence {
    fn default() -> Self {
        let colours = [[0.9, 0.75, 0.5], [0.8, 0.8, 0.8], [0.5, 0.65, 0.9]];
        let stars = (0..36)
            .map(|star| Star {
                distance: 12.0 + 7.0 * f64::from(star),
                angle: 137.5 * f64::from(star),
                colour: colours[star as usize % colours.len()],
            })
            .collect();
        Self {
            width: 320,
            height: 240,
            pole: (190.0, 100.0),
            stars,
            sky: [0.010, 0.012, 0.020],
            foreground: None,
            frames: 24,
            exposure_seconds: 298.0,
            dead_seconds: 2.0,
            pauses: Vec::new(),
            camera: Camera::default(),
        }
    }
}

impl MadeUpSequence {
    /// Draws every frame and writes it to `folder`. Returns the files in capture order.
    pub fn write(&self, folder: &Path, file_type: FileType) -> io::Result<Vec<PathBuf>> {
        self.write_with(folder, file_type, |_, _| {})
    }

    /// The same, but `change` can change what the camera writes about each frame. Frames count from 0.
    pub fn write_with(
        &self,
        folder: &Path,
        file_type: FileType,
        change: impl Fn(u32, &mut Details),
    ) -> io::Result<Vec<PathBuf>> {
        (0..self.frames)
            .map(|frame| {
                let mut details = self.details(frame);
                change(frame, &mut details);
                let name = format!("{}.{}", details.name, file_type.extension());
                let file = folder.join(name);
                let photo = Photo {
                    number: frame,
                    camera: &self.camera,
                    width: self.width,
                    height: self.height,
                    light: self.light(frame),
                    details: &details,
                };
                photo.write(&file, file_type)?;
                Ok(file)
            })
            .collect()
    }

    /// What a camera without any counters writes about a frame.
    pub fn details(&self, frame: u32) -> Details {
        Details {
            name: format!("frame-{:04}", frame + 1),
            maker: Some(self.camera.maker),
            model: Some(self.camera.model),
            clock: Some(self.capture_time(frame)),
            sub_seconds: true,
            time_zone: None,
            exposure_seconds: Some(self.exposure_seconds),
            shutter_count: None,
            file_number: None,
            serial_number: None,
            converted: false,
            big_end_first: false,
        }
    }

    /// When a frame's exposure starts, in seconds after the first frame's. Frames count from 0.
    pub fn capture_time(&self, frame: u32) -> f64 {
        let before = self.pauses.iter().filter(|(after, _)| *after <= frame);
        let paused: f64 = before.map(|(_, seconds)| seconds).sum();
        f64::from(frame) * (self.exposure_seconds + self.dead_seconds) + paused
    }

    /// Where a star is, a number of seconds after the first frame starts.
    pub fn star_position(&self, star: &Star, seconds: f64) -> (f64, f64) {
        let angle = star.angle.to_radians() + TAU * seconds / SIDEREAL_DAY_SECONDS;
        (
            self.pole.0 + star.distance * angle.cos(),
            self.pole.1 - star.distance * angle.sin(),
        )
    }

    /// The linear light one frame collects, row by row from the top left.
    fn light(&self, frame: u32) -> Vec<[f64; 3]> {
        let mut light = vec![self.sky; self.width as usize * self.height as usize];
        for star in &self.stars {
            self.add_star(star, frame, &mut light);
        }
        if let Some(foreground) = self.foreground {
            let first = foreground.top as usize * self.width as usize;
            light[first..].fill(foreground.light);
        }
        light
    }

    fn add_star(&self, star: &Star, frame: u32, light: &mut [[f64; 3]]) {
        let path = TAU * star.distance * self.exposure_seconds / SIDEREAL_DAY_SECONDS;
        let steps = (path / 0.25).ceil().max(1.0) as u32;
        for step in 0..steps {
            let open_for = self.exposure_seconds * (f64::from(step) + 0.5) / f64::from(steps);
            let centre = self.star_position(star, self.capture_time(frame) + open_for);
            self.add_spot(centre, star.colour, 1.0 / f64::from(steps), light);
        }
    }

    fn add_spot(&self, centre: (f64, f64), colour: [f64; 3], share: f64, light: &mut [[f64; 3]]) {
        let reach = STAR_SPREAD * 5.0;
        let pixels = |middle: f64, size: u32| {
            let first = (middle - reach).ceil().max(0.0) as u32;
            let last = (middle + reach).floor().min(f64::from(size) - 1.0);
            first..(last + 1.0).max(0.0) as u32
        };
        for y in pixels(centre.1, self.height) {
            for x in pixels(centre.0, self.width) {
                let distance = (f64::from(x) - centre.0).hypot(f64::from(y) - centre.1);
                let strength = share * (-0.5 * (distance / STAR_SPREAD).powi(2)).exp();
                let pixel = &mut light[(y * self.width + x) as usize];
                for channel in 0..3 {
                    pixel[channel] += strength * colour[channel];
                }
            }
        }
    }
}
