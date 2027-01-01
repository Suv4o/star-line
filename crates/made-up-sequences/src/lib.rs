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
//! To add an effect (hot pixels, a bumped tripod...), add a field to [`MadeUpSequence`] that is
//! off by default, and read it in the one stage it belongs to. Sequences without it stay the same.
//! What only changes the details, such as a wrong clock, needs no field: use [`MadeUpSequence::write_with`].
//!
//! If only the times and the settings matter, write them down as a list: [`ListedNight`].

mod details;
mod listed;
mod painted_land;
mod photo;
mod random;
mod raw;
mod view;
mod weather;

use std::f64::consts::TAU;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

pub use details::Details;
pub use listed::ListedNight;
pub use painted_land::{LightOnLand, PaintedLand, Shadow};
pub use photo::FileType;
use photo::Photo;
pub use random::Random;
pub use raw::{Camera, Mosaic, Turned};
pub use view::{Lens, Projection, Rotation, View};
pub use weather::{Clouds, Dusk, Fog, Glow, MovingGlow};

/// The time the sky takes to turn around once.
const SIDEREAL_DAY_SECONDS: f64 = 86_164.090_5;

/// How far a star's light spreads around its centre (the sigma of a Gaussian), in pixels.
const STAR_SPREAD: f64 = 0.9;

/// One star, placed by its distance and direction from the pole.
#[derive(Clone, Debug, PartialEq)]
pub struct Star {
    /// Distance from the pole, in pixels. If the sequence has a [`View`], it is in degrees from the northern
    /// pole, up to 180.
    pub distance: f64,
    /// Direction from the pole when the first frame starts: degrees anticlockwise from the right.
    pub angle: f64,
    /// Linear light (red, green, blue) at the star's centre if it stood still for a whole frame.
    /// A moving star spreads the same light along its path.
    pub colour: [f64; 3],
}

impl Star {
    /// Stars all over the sky, for a sequence with a [`View`]. Most are faint and few are bright, as in the
    /// real one. The faintest give a trail a peak of about `faintest`. The same `seed` gives the same stars.
    pub fn all_over_the_sky(count: u32, faintest: f64, seed: u32) -> Vec<Star> {
        let mut random = Random::new(seed);
        let star = |_| {
            // Every part of the sky gets as many.
            let distance = (1.0 - 2.0 * random.uniform()).acos().to_degrees();
            let angle = 360.0 * random.uniform();
            // Twice as bright is about three times as rare.
            let light = faintest * random.uniform().powf(-1.0 / 1.5).min(100.0);
            let warmth = 0.3 * (random.uniform() - 0.5);
            Star {
                distance,
                angle,
                colour: [light * (1.0 + warmth), light, light * (1.0 - warmth)],
            }
        };
        (0..count).map(star).collect()
    }
}

/// The land below the sky. It hides the stars behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foreground {
    /// The first row of the picture that belongs to it.
    pub top: u32,
    /// Its linear light, the same everywhere.
    pub light: [f64; 3],
    /// How far its rocks reach up from there, in pixels.
    pub rocks: f64,
}

impl Foreground {
    /// The first row that belongs to it in one column.
    pub fn top_at(&self, x: u32) -> u32 {
        // Waves that don't fit each other look jagged.
        let wave = |length: f64| (std::f64::consts::TAU * f64::from(x) / length).sin().abs();
        let height = 0.6 * wave(410.0) + 0.3 * wave(67.0) + 0.1 * wave(19.0);
        self.top.saturating_sub((self.rocks * height) as u32)
    }
}

/// The sea in front of the sky. It has the sky's light, so only its waves tell the two apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sea {
    /// The first row of the picture that belongs to it.
    pub top: u32,
    /// The waves make it brighter or darker by up to this part of its light, in each frame at other places.
    pub waves: f64,
}

impl Sea {
    fn draw_over(&self, light: &mut [[f64; 3]], width: u32, sky: [f64; 3], frame: u32) {
        /// How wide and high one wave is, in pixels.
        const WAVE: u32 = 6;
        let mut random = Random::new(1000 + frame);
        let across = width.div_ceil(WAVE) as usize;
        let mut waves = Vec::new();
        for (place, pixel) in light.iter_mut().enumerate() {
            let (x, y) = (place as u32 % width, place as u32 / width);
            if let Some(below) = y.checked_sub(self.top) {
                let wave = (below / WAVE) as usize * across + (x / WAVE) as usize;
                while waves.len() <= wave {
                    waves.push(1.0 + random.between(-self.waves, self.waves));
                }
                *pixel = sky.map(|sky| sky * waves[wave]);
            }
        }
    }
}

/// Something with straight sides that stands on the land, such as a wall or a mast. It has the light of the land.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub columns: Range<u32>,
    pub rows: Range<u32>,
    /// The columns and rows through which the sky can be seen.
    pub hole: Option<(Range<u32>, Range<u32>)>,
}

impl Wall {
    /// Whether it hides the sky at a point.
    pub fn is_at(&self, x: u32, y: u32) -> bool {
        let is_in =
            |(columns, rows): (&Range<u32>, &Range<u32>)| columns.contains(&x) && rows.contains(&y);
        let hole = self.hole.as_ref().map(|(columns, rows)| (columns, rows));
        is_in((&self.columns, &self.rows)) && !hole.is_some_and(is_in)
    }
}

/// A spot of light that stays where it is, such as a street lamp far away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub place: (f64, f64),
    /// Its linear light at the centre.
    pub light: [f64; 3],
}

/// How sensitive the camera is, as its settings say and as it really is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensitivity {
    pub iso: Option<u32>,
    pub aperture: Option<f64>,
    /// How much of the light it records, all in all. The exposure time counts too: half as long is half as much.
    /// Real cameras don't do exactly what their settings say.
    pub strength: f64,
}

/// A turn of the camera on its tripod, because somebody bumps into it or a leg sinks. Everything that it shows moves:
/// the stars and the land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraTurn {
    /// The last frame before the turn and the first one after it. If there are others in between, it turns evenly.
    pub between: [u32; 2],
    /// How everything in the picture turns.
    pub rotation: Rotation,
}

impl CameraTurn {
    /// How far it has turned by a frame.
    fn by(&self, frame: u32) -> Rotation {
        let [before, after] = self.between.map(f64::from);
        let part = ((f64::from(frame) - before) / (after - before)).clamp(0.0, 1.0);
        Rotation {
            degrees: part * self.rotation.degrees,
            ..self.rotation
        }
    }
}

/// The settings for one made-up sequence. Positions are in pixels from the centre of the top-left
/// pixel, and light is linear, from 0 (black) to 1 (white).
#[derive(Clone, Debug, PartialEq)]
pub struct MadeUpSequence {
    pub width: u32,
    pub height: u32,
    /// The point the sky turns around, anticlockwise as in the northern sky. A [`View`] has its own.
    pub pole: (f64, f64),
    /// A camera with a real lens under a whole sky. Without one, the sky turns like a flat disc.
    pub view: Option<View>,
    pub stars: Vec<Star>,
    /// The light of the empty sky.
    pub sky: [f64; 3],
    pub dusk: Option<Dusk>,
    /// The first frame after the moon rises, and the linear light that it adds to the whole sky.
    pub moon: Option<(u32, [f64; 3])>,
    pub glows: Vec<Glow>,
    pub moving_glows: Vec<MovingGlow>,
    pub clouds: Vec<Clouds>,
    pub fog: Option<Fog>,
    /// How much darker than the rest the sky is right above the land, as a part of its light. It fades slowly from
    /// 60 pixels above. Without a foreground there is none.
    pub haze: f64,
    pub sea: Option<Sea>,
    pub foreground: Option<Foreground>,
    /// What stands on the foreground, if there is one.
    pub walls: Vec<Wall>,
    /// Painted land. It hides the sea and the foreground behind it.
    pub painted_land: Option<PaintedLand>,
    /// The frames in which a torch or a car lights up the foreground, with all its leaves and stones.
    pub lit_frames: Vec<u32>,
    /// How much light the darkest and the brightest leaf send back then.
    pub lit_by: (f64, f64),
    pub lamps: Vec<Lamp>,
    /// The only frames in which the lamps are lit. If there are none, they are always lit.
    pub lamps_lit: Range<u32>,
    pub frames: u32,
    pub exposure_seconds: f64,
    /// Where the exposure time changed: the first frame after each change, and how many seconds they get from then on.
    pub later_exposures: Vec<(u32, f64)>,
    pub sensitivity: Sensitivity,
    /// Where the photographer changed the settings: the first frame after each change, and what they are from
    /// then on.
    pub later_sensitivity: Vec<(u32, Sensitivity)>,
    /// The time between the end of one exposure and the start of the next.
    pub dead_seconds: f64,
    /// Where the camera paused: the frame after each pause, and how many seconds it adds.
    pub pauses: Vec<(u32, f64)>,
    /// How far the camera trembles: in every second frame, all stars are so many pixels further to the right.
    pub trembling: f64,
    /// Where somebody moved the camera: the first frame after that, and how many pixels further to the right and
    /// down all stars are from then on.
    pub moved: Option<(u32, (f64, f64))>,
    /// Where somebody turned the camera: the first frame after that, and how the stars turned. Only for a
    /// sequence with a [`View`].
    pub rotated: Option<(u32, Rotation)>,
    /// Where the whole camera turns, one turn after the other. Only for a sequence with a [`View`], and of the land only
    /// for painted land and lamps.
    pub camera_turns: Vec<CameraTurn>,
    /// How far the camera sinks or slides from one frame to the next, in pixels to the right and down.
    pub drift: (f64, f64),
    /// How far wind moves all the stars together in each frame, at random (the sigma of a Gaussian), in pixels.
    pub wind: f64,
    /// How far each star is from its place in each frame, at random (the sigma of a Gaussian), in pixels. In
    /// real photos, noise and the air do that.
    pub scatter: f64,
    /// Spots that are somewhere else in each frame, like glitter on water: in which frames, and how many.
    pub glitter: Option<(Range<u32>, u32)>,
    /// How many single points of the sensor always look bright, and how bright the brightest are. Light and settings don't
    /// change them.
    pub hot_pixels: Option<(u32, f64)>,
    /// Single points of the sensor that look bright in one frame only, other ones in each frame: in which frames, how many,
    /// and how bright the brightest are. A warm sensor has more of them.
    pub blinking_pixels: Option<(Range<u32>, u32, f64)>,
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
            view: None,
            stars,
            sky: [0.010, 0.012, 0.020],
            dusk: None,
            moon: None,
            glows: Vec::new(),
            moving_glows: Vec::new(),
            clouds: Vec::new(),
            fog: None,
            haze: 0.0,
            sea: None,
            foreground: None,
            walls: Vec::new(),
            painted_land: None,
            lit_frames: Vec::new(),
            lit_by: (0.0, 0.4),
            lamps: Vec::new(),
            lamps_lit: 0..0,
            frames: 24,
            exposure_seconds: 298.0,
            later_exposures: Vec::new(),
            sensitivity: Sensitivity {
                iso: None,
                aperture: None,
                strength: 1.0,
            },
            later_sensitivity: Vec::new(),
            dead_seconds: 2.0,
            pauses: Vec::new(),
            trembling: 0.0,
            moved: None,
            rotated: None,
            camera_turns: Vec::new(),
            drift: (0.0, 0.0),
            wind: 0.0,
            scatter: 0.0,
            glitter: None,
            hot_pixels: None,
            blinking_pixels: None,
            camera: Camera::default(),
        }
    }
}

impl MadeUpSequence {
    /// A larger picture of a sky full of stars, through a wide lens.
    pub fn of_a_whole_sky() -> Self {
        let view = View {
            north_pole: [0.2, -0.35, 0.9],
            lens: Lens {
                projection: Projection::Rectilinear,
                focal_length: 570.0,
                centre: (603.0, 398.0),
                distortion: [0.0; 2],
            },
        };
        Self {
            width: 1200,
            height: 800,
            view: Some(view),
            stars: Star::all_over_the_sky(20_000, 0.02, 1),
            exposure_seconds: 58.0,
            ..Self::default()
        }
    }

    /// The same sky above some land, with so few stars that each trail can be seen in a small window.
    pub fn of_few_stars() -> Self {
        let whole = Self::of_a_whole_sky();
        Self {
            stars: whole.stars.iter().step_by(16).cloned().collect(),
            foreground: Some(Foreground {
                top: 640,
                light: [0.004, 0.005, 0.007],
                rocks: 60.0,
            }),
            ..whole
        }
    }

    /// A tiny picture, for when only the times and settings matter. Its star moves by about a point from each frame to
    /// the next, so that no two are the same.
    pub fn of_one_star() -> Self {
        Self {
            width: 48,
            height: 32,
            pole: (-500.0, 24.0),
            stars: vec![Star {
                distance: 520.0,
                angle: 0.0,
                colour: [0.8; 3],
            }],
            ..Self::default()
        }
    }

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
        // Without this, a test with noise would pass without any.
        assert!(
            file_type == FileType::Raw
                || (self.camera.noise, self.camera.noise_of_light) == (0.0, 0.0),
            "only RAW files get the camera's noise"
        );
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
            exposure_seconds: Some(self.exposure(frame)),
            iso: self.sensitivity_in(frame).iso,
            aperture: self.sensitivity_in(frame).aperture,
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
        let (mut since, mut seconds, mut exposed) = (0, self.exposure_seconds, 0.0);
        for &(first, then) in self
            .later_exposures
            .iter()
            .take_while(|(first, _)| *first <= frame)
        {
            exposed += f64::from(first - since) * seconds;
            (since, seconds) = (first, then);
        }
        exposed += f64::from(frame - since) * seconds;
        f64::from(frame) * self.dead_seconds + exposed + paused
    }

    /// For how many seconds a frame is exposed.
    pub fn exposure(&self, frame: u32) -> f64 {
        let mut changes = self.later_exposures.iter().rev();
        let last = changes.find(|(first, _)| frame >= *first);
        last.map_or(self.exposure_seconds, |(_, seconds)| *seconds)
    }

    /// The settings that a frame is taken with.
    pub fn sensitivity_in(&self, frame: u32) -> Sensitivity {
        let changes = self.later_sensitivity.iter().rev();
        let last = changes.into_iter().find(|(first, _)| frame >= *first);
        last.map_or(self.sensitivity, |(_, later)| *later)
    }

    /// The middle of a frame's exposure, in seconds after the first frame starts.
    pub fn middle(&self, frame: u32) -> f64 {
        self.capture_time(frame) + self.exposure(frame) / 2.0
    }

    /// Where a star is, a number of seconds after the first frame starts, if nobody touches the camera. A star
    /// that the lens can't show is infinitely far away.
    pub fn star_position(&self, star: &Star, seconds: f64) -> (f64, f64) {
        self.position_after(star, seconds, None)
    }

    /// The same, after the camera was turned.
    fn position_after(&self, star: &Star, seconds: f64, rotated: Option<Rotation>) -> (f64, f64) {
        let angle = star.angle.to_radians() + TAU * seconds / SIDEREAL_DAY_SECONDS;
        if let Some(view) = &self.view {
            let half_diagonal = f64::from(self.width).hypot(f64::from(self.height)) / 2.0;
            return view.place(star.distance.to_radians(), angle, half_diagonal, rotated);
        }
        (
            self.pole.0 + star.distance * angle.cos(),
            self.pole.1 - star.distance * angle.sin(),
        )
    }

    /// Where something that is shown at `place` while the camera stands still is shown in a frame, because the camera has
    /// turned. Infinitely far away if the lens can't show it.
    pub fn seen_at(&self, place: (f64, f64), frame: u32) -> (f64, f64) {
        let turns = self.camera_turns.iter().map(|turn| turn.by(frame));
        self.after_turns(place, turns)
    }

    /// Where something that is shown at `place` in a frame would be if the camera had stood still: the opposite of
    /// [`seen_at`](Self::seen_at).
    pub fn unturned(&self, place: (f64, f64), frame: u32) -> (f64, f64) {
        let turns = self.camera_turns.iter().rev().map(|turn| {
            let rotation = turn.by(frame);
            Rotation {
                degrees: -rotation.degrees,
                ..rotation
            }
        });
        self.after_turns(place, turns)
    }

    fn after_turns(&self, place: (f64, f64), turns: impl Iterator<Item = Rotation>) -> (f64, f64) {
        if self.camera_turns.is_empty() || !place.0.is_finite() {
            return place;
        }
        let view = self.view.as_ref().expect("only a camera with a lens turns");
        let half_diagonal = f64::from(self.width).hypot(f64::from(self.height)) / 2.0;
        view::place_after(&view.lens, place, half_diagonal, turns)
    }

    /// Where a point of the sky is, a number of seconds after the first frame starts.
    fn turned(&self, (x, y): (f64, f64), seconds: f64) -> (f64, f64) {
        let (right, up) = (x - self.pole.0, self.pole.1 - y);
        let star = Star {
            distance: right.hypot(up),
            angle: up.atan2(right).to_degrees(),
            colour: [0.0; 3],
        };
        self.star_position(&star, seconds)
    }

    /// The same night, from its start to its end, with a frame that starts long before the one before it ends. The brightest
    /// light of all these shows the trails without any gap. No camera can do that. Whatever happens in certain frames of the
    /// night happens at other times here.
    pub fn at_every_moment(&self) -> Self {
        const AT_ONCE: f64 = 8.0;
        let apart = self.exposure_seconds / AT_ONCE;
        Self {
            frames: (self.capture_time(self.frames - 1) / apart).round() as u32 + 1,
            dead_seconds: apart - self.exposure_seconds,
            pauses: Vec::new(),
            ..self.clone()
        }
    }

    /// The linear light one frame collects, row by row from the top left.
    pub fn light(&self, frame: u32) -> Vec<[f64; 3]> {
        let mut light = vec![self.sky; self.width as usize * self.height as usize];
        for (number, star) in self.stars.iter().enumerate() {
            self.add_star(star, number as u32, frame, &mut light);
        }
        if let Some(dusk) = &self.dusk {
            dusk.add_to(&mut light, self.width, frame);
        }
        if let Some((_, moon)) = self.moon.filter(|(first, _)| frame >= *first) {
            for (value, moon) in light
                .iter_mut()
                .flat_map(|pixel| pixel.iter_mut().zip(moon))
            {
                *value += moon;
            }
        }
        for glow in &self.glows {
            let place = if glow.turns {
                self.turned(glow.place, self.middle(frame))
            } else {
                glow.place
            };
            glow.add_to(&mut light, self.width, place);
        }
        for glow in &self.moving_glows {
            glow.add_to(&mut light, self.width, frame);
        }
        for clouds in &self.clouds {
            if clouds.frames.contains(&frame) {
                clouds.draw_over(&mut light, self.width, frame);
            }
        }
        if let Some(land) = self.foreground.filter(|_| self.haze > 0.0) {
            for (place, pixel) in light.iter_mut().enumerate() {
                let above = f64::from(land.top) - (place / self.width as usize) as f64;
                let part = 1.0 - self.haze * (1.0 - above / 60.0).clamp(0.0, 1.0);
                *pixel = pixel.map(|light| part * light);
            }
        }
        if let Some(sea) = &self.sea {
            sea.draw_over(&mut light, self.width, self.sky, frame);
        }
        if let Some(foreground) = self.foreground {
            for (place, pixel) in light.iter_mut().enumerate() {
                let (x, y) = (place as u32 % self.width, place as u32 / self.width);
                let is_wall = || self.walls.iter().any(|wall| wall.is_at(x, y));
                if y >= foreground.top_at(x) || is_wall() {
                    *pixel = foreground.light;
                }
            }
            let first = foreground.top as usize * self.width as usize;
            if self.lit_frames.contains(&frame) {
                self.light_up(&mut light[first..]);
            }
        }
        if let Some(painted_land) = &self.painted_land {
            if self.camera_turns.is_empty() {
                painted_land.draw_over(&mut light, frame);
            } else {
                painted_land.draw_from(&mut light, frame, |place| self.unturned(place, frame));
            }
        }
        if let Some(fog) = &self.fog {
            fog.draw_over(&mut light, self.width, frame);
        }
        if self.lamps_lit.is_empty() || self.lamps_lit.contains(&frame) {
            for lamp in &self.lamps {
                let place = self.seen_at(lamp.place, frame);
                self.add_spot(place, lamp.light, 1.0, &mut light);
            }
        }
        if let Some((_, spots)) = self.glitter.as_ref().filter(|(at, _)| at.contains(&frame)) {
            let mut random = Random::new(frame);
            for _ in 0..*spots {
                let place =
                    [self.width, self.height].map(|size| f64::from(size) * random.uniform());
                let light_of_it = [random.between(0.05, 0.5); 3];
                self.add_spot((place[0], place[1]), light_of_it, 1.0, &mut light);
            }
        }
        let strength = self.sensitivity_in(frame).strength;
        light
            .iter_mut()
            .for_each(|pixel| *pixel = pixel.map(|value| strength * value));
        let always = self.hot_pixels.map(|pixels| (pixels, 77));
        let now = (self.blinking_pixels.as_ref())
            .filter(|(frames, ..)| frames.contains(&frame))
            .map(|&(_, count, brightest)| ((count, brightest), 1_000 + frame));
        for ((count, brightest), seed) in always.into_iter().chain(now) {
            let mut random = Random::new(seed);
            for _ in 0..count {
                let place = (light.len() as f64 * random.uniform()) as usize;
                // Most are faint.
                let hot = brightest * random.uniform().powi(2);
                light[place].iter_mut().for_each(|value| *value += hot);
            }
        }
        light
    }

    /// Lights up the foreground: every leaf, five pixels wide, sends back its own share of the light.
    fn light_up(&self, foreground: &mut [[f64; 3]]) {
        const LEAF: usize = 5;
        let (darkest, brightest) = self.lit_by;
        let width = self.width as usize;
        let mut random = Random::new(1);
        let leaves: Vec<_> = (0..foreground.len())
            .map(|_| darkest + (brightest - darkest) * random.uniform().powi(3))
            .collect();
        for (place, pixel) in foreground.iter_mut().enumerate() {
            let leaf = place / width / LEAF * width + place % width / LEAF;
            pixel.iter_mut().for_each(|value| *value += leaves[leaf]);
        }
    }

    fn add_star(&self, star: &Star, number: u32, frame: u32, light: &mut [[f64; 3]]) {
        let rotated = self.rotated.filter(|(first, _)| frame >= *first);
        let rotated = rotated.map(|(_, rotation)| rotation);
        let place_at = |seconds| self.seen_at(self.position_after(star, seconds, rotated), frame);
        let exposure = self.exposure(frame);
        let turn = TAU * exposure / SIDEREAL_DAY_SECONDS;
        let path = match self.view {
            None => star.distance * turn,
            Some(_) => {
                let place = |seconds| {
                    let time = self.capture_time(frame) + seconds;
                    place_at(time)
                };
                let (start, end) = (place(0.0), place(exposure));
                let path = (end.0 - start.0).hypot(end.1 - start.1);
                if !path.is_finite() {
                    return; // the lens doesn't show it
                }
                path
            }
        };
        let (right, down) = self.pushed(number, frame);
        let steps = (path / 0.25).ceil().max(1.0) as u32;
        for step in 0..steps {
            let open_for = exposure * (f64::from(step) + 0.5) / f64::from(steps);
            let (x, y) = place_at(self.capture_time(frame) + open_for);
            let centre = (x + right, y + down);
            self.add_spot(centre, star.colour, 1.0 / f64::from(steps), light);
        }
    }

    /// How far to the right and down a star is in a frame from where it should be.
    fn pushed(&self, star: u32, frame: u32) -> (f64, f64) {
        let moved = self.moved.filter(|(first, _)| frame >= *first);
        let (right, down) = moved.map_or((0.0, 0.0), |(_, by)| by);
        let trembling = self.trembling * f64::from(frame % 2);
        let sunk = |by: f64| by * f64::from(frame);
        let mut wind = Random::new(!frame);
        let mut own = Random::new(star.wrapping_mul(1021).wrapping_add(frame));
        let mut at_random = || self.wind * wind.gaussian() + self.scatter * own.gaussian();
        (
            right + trembling + sunk(self.drift.0) + at_random(),
            down + sunk(self.drift.1) + at_random(),
        )
    }

    fn add_spot(&self, centre: (f64, f64), colour: [f64; 3], share: f64, light: &mut [[f64; 3]]) {
        let reach = STAR_SPREAD * 5.0;
        let pixels = |middle: f64, size: u32| {
            let first = (middle - reach).ceil().max(0.0) as u32;
            let last = (middle + reach).floor().min(f64::from(size) - 1.0);
            first..(last + 1.0).max(0.0) as u32
        };
        let strength = |pixel: u32, middle: f64| {
            (-0.5 * ((f64::from(pixel) - middle) / STAR_SPREAD).powi(2)).exp()
        };
        let columns = pixels(centre.0, self.width);
        let across: Vec<_> = columns.clone().map(|x| strength(x, centre.0)).collect();
        for y in pixels(centre.1, self.height) {
            let down = share * strength(y, centre.1);
            for (x, across) in columns.clone().zip(&across) {
                let pixel = &mut light[(y * self.width + x) as usize];
                for channel in 0..3 {
                    pixel[channel] += down * across * colour[channel];
                }
            }
        }
    }
}
