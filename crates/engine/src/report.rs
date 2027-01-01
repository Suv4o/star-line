use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::{
    Break, CameraMovement, ClockChange, Error, NoSkyModel, Order, SettingsChange, SkyModel,
    Skyline, results,
};

/// What the engine found and did, for people and for the app to read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// The version of this document's layout.
    pub version: u32,
    /// The file names of the frames in the stack, in the order they were taken.
    pub frames_used: Vec<String>,
    /// How that order was found.
    pub order: Order,
    /// Where the camera paused or frames are missing, also between frames that aren't in the stack.
    pub breaks: Vec<Break>,
    /// Where the camera's clock was changed, also between frames that aren't in the stack.
    pub clock_changes: Vec<ClockChange>,
    /// The photos that aren't in the stack, each with the reason.
    pub frames_left_out: Vec<LeftOutFrame>,
    /// The frames that would have been left out for this reason, but the photographer brought them back.
    pub frames_brought_back: Vec<LeftOutFrame>,
    /// Every photo in the order it was taken, those that aren't used included.
    pub time_line: Vec<PhotoTaken>,
    /// Whether the photos are RAW files, and not TIFF or JPEG files.
    pub photos_are_raw: bool,
    /// The other files in the photo folder. If it has RAW files, that is everything else, and
    /// otherwise anything that isn't a TIFF or a JPEG. Hidden files aren't listed.
    pub files_ignored: Vec<String>,
    /// The cameras that took the RAW frames. For TIFF and JPEG photos the list is empty.
    pub cameras: Vec<Camera>,
    /// How strongly red, green and blue were multiplied in every RAW frame, with green at 1. TIFF and
    /// JPEG photos have their white balance built in, so for them there is none.
    pub white_balance: Option<[f32; 3]>,
    /// Where the photographer changed the exposure time, the aperture or the ISO.
    pub settings_changes: Vec<SettingsChange>,
    /// The first and the last of the frames that the night sky below the trails comes from. `None` for a plain stack
    /// and for photos that are too small to show a sky.
    pub night_sky_from: Option<[String; 2]>,
    /// Where the stars are at any moment. `None` if they don't tell.
    pub sky_model: Option<SkyModel>,
    /// Why there is no sky model.
    pub no_sky_model_because: Option<NoSkyModel>,
    /// How the camera moved. `None` if nobody can tell: without a sky model, if the photos show too little steady land, if
    /// land and stars disagree, or if a frame stays unknown. A plain stack only has it if it was asked for.
    pub camera_movement: Option<CameraMovement>,
    /// The line between the sky and the foreground. `None` without a sky model, because only moving stars tell what is
    /// sky, in a plain stack, and if hardly any star was seen.
    pub skyline: Option<Skyline>,
    /// The graphics card that did the work. `None` if the processor did it.
    pub graphics_card: Option<String>,
    /// Why the processor did the work although there is a graphics card.
    pub graphics_card_trouble: Option<String>,
    /// The time from looking for the photos to the finished picture. Saving it isn't included.
    pub stacking_seconds: f64,
    /// How much of that time went into each step.
    pub step_seconds: StepSeconds,
}

/// The time the steps of a stack took, each for all frames together. While frames are developed and
/// stacked one after the other, the next ones are being read, several at once. So the steps add up to
/// the whole time if [`StepSeconds::reading_photos`] and [`StepSeconds::measuring_photos`] are left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StepSeconds {
    /// Finding the photos, reading what each says about itself, and starting the graphics card.
    pub getting_ready: f64,
    /// Reading the photos and unpacking RAW files, twice each, and those of the night sky once more: the time of all
    /// threads added up, so it can be much longer than the whole stack took.
    pub reading_photos: f64,
    /// Measuring the stars, the noise and the glow of each frame, also the time of all threads added up.
    pub measuring_photos: f64,
    /// How long the next step had nothing to do, because the next photo was still being read.
    pub waiting_for_photos: f64,
    /// Turning what the photos hold into linear light.
    pub developing: f64,
    /// Averaging some frames from the darkest and clearest stretch, for the night sky below the trails.
    pub making_the_night_sky: f64,
    /// Averaging the dark frames for the foreground.
    pub averaging_the_foreground: f64,
    /// Keeping the brightest light at each point.
    pub keeping_the_brightest: f64,
    /// Turning the frames on both sides of each short gap towards each other, and keeping what both show in the gap.
    pub closing_the_gaps: f64,
    /// Fetching the layers from the graphics card, finding the skyline, joining the layers and turning the picture
    /// upright.
    pub finishing: f64,
    /// Finding out from the stars how the sky turned, how much light each frame collected, and which parts of the
    /// picture show only sky.
    pub following_the_stars: f64,
    /// Finding out from the land and the stars how the camera moved.
    pub following_the_camera: f64,
}

/// A photo that isn't used, or wouldn't be if the photographer hadn't brought it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeftOutFrame {
    pub file: String,
    #[serde(flatten)]
    pub reason: Reason,
}

/// A photo on the time line, and what it says about itself. Anything can be missing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PhotoTaken {
    pub file: String,
    /// When the exposure started, by the camera's clock, such as "2026-01-31 22:15:00".
    pub taken: Option<String>,
    pub exposure_seconds: Option<f64>,
    /// The f-number.
    pub aperture: Option<f64>,
    pub iso: Option<f64>,
    /// Why Star Line leaves it out by itself, whatever the photographer has decided.
    pub automatic: Option<Reason>,
}

/// Why a photo isn't used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    /// The photographer left it out.
    YourChoice,
    /// It is a duplicate of another photo.
    SameFrame {
        /// The other photo. It is used, unless it is left out itself.
        #[serde(rename = "as")]
        other: String,
    },
    /// Another camera took it than the one that took the most photos.
    OtherCamera,
    /// It may be from another camera than the others, because they don't all say enough about theirs.
    MaybeOtherCamera,
    /// It was taken while setting up: it has other settings than the sequence after it, or there was a pause in
    /// between in which another photo would have fitted.
    TestShot,
    /// It isn't part of the sequence: it was taken more than an hour before or after it, or when it was over and with
    /// other settings. It can still be the foreground frame.
    StrayFrame,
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

    /// Whether the step between these two frames shows in the picture. What happened before the first frame that is
    /// used and after the last one doesn't.
    pub fn is_in_sequence(&self, between: &[String; 2]) -> bool {
        let place = |name: &String| self.time_line.iter().position(|photo| photo.file == *name);
        let first = self.frames_used.first().and_then(place);
        let last = self.frames_used.last().and_then(place);
        first <= place(&between[0]) && place(&between[1]) <= last
    }

    /// Writes the report as JSON.
    pub fn write(&self, file: &Path) -> Result<(), Error> {
        results::save(file, |writer| {
            serde_json::to_writer_pretty(&mut *writer, self)?;
            writeln!(writer)
        })
    }
}
