//! The sky model: how the sky turned during a sequence and what the lens did with it, found from nothing but the
//! stars in the frames and the times between them.
//!
//! 1. Spots that stay in place are lamps and hot pixels, and are left out.
//! 2. Stars are followed through a few frames in a row. For a given lens, how fast they move depends on the
//!    sky's axis in the simplest way there is, so all kinds of lenses and focal lengths are tried in no time.
//! 3. That first guess says where each star has to be some minutes later. Stars that are found there make it
//!    more exact, so that it holds for longer, until it holds for the whole night.
//! 4. Where a step from one frame to the next isn't as long as usual, the camera paused, or somebody changed its
//!    clock. So the stars have to confirm it. If they don't, the sky is turned until they fit. The same goes for
//!    an ordinary step that the stars contradict. But if they don't fit as well as usual then, somebody moved the
//!    camera, and they tell nothing about the time.
//! 5. So each frame ends up in a span of frames whose times go together, because ordinary steps or the stars
//!    connect them. Every step from one span to another is only assumed, and the model says so.
//!
//! Clouds, dusk and lit frames only cost stars: what isn't where the sky would take it doesn't count.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use rayon::prelude::*;
use serde::Serialize;

use crate::Part;
use crate::least_squares::{minimise, solve};
use crate::lens::{Direction, Lens, Projection, cross, turned, unit};
use crate::paths::BrightStar;
use crate::stars::Star;
use crate::steps::{Known, Moments};

/// How fast the sky turns: once in a sidereal day.
pub(crate) const RADIANS_PER_SECOND: f64 = TAU / 86_164.090_5;

/// Where the stars are at any moment of a sequence. Directions are given as the camera sees them: how far to
/// the right, how far down and how far ahead. Places are in pixels from the centre of the top left one.
///
/// It doesn't say which way is up, or whether the camera was level: with the poles, that would tell how far
/// north the photos were taken.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SkyModel {
    /// The direction of the sky's northern pole. Seen towards it, the sky turns anticlockwise.
    pub north_pole: [f64; 3],
    /// Where the pole in front of the camera is in the picture, or beside it: the northern or the southern one.
    /// `None` if the lens couldn't show it, because it is too far to the side.
    pub pole: Option<[f64; 2]>,
    /// For each frame that is used, how far the sky had turned by the middle of its exposure, in degrees since
    /// the middle of the first one.
    pub turned_degrees: Vec<f64>,
    /// Where these turns may be wrong, because neither the clock nor the stars show how long a step was. There may
    /// have been clouds, or somebody moved the camera.
    pub unconfirmed_steps: Vec<UnconfirmedStep>,
    pub lens: Lens,
    /// How far a star typically is from where the model puts it from the frame before, in pixels.
    pub typical_error: f64,
    /// Bright stars from all over the picture that are where the model says.
    #[serde(skip)]
    pub(crate) bright_stars: Vec<BrightStar>,
}

/// A step from one frame to the next whose length is only assumed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnconfirmedStep {
    /// The file names of the frames before and after it.
    pub between: [String; 2],
    pub assumed: Assumed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Assumed {
    /// The camera's clock is right, although the step isn't as long as usual.
    CameraClock,
    /// It was as long as usual, because the clock was changed or the photo doesn't say when it was taken.
    UsualTime,
    /// The stars show how long it was with the steps next to it, and this is what those leave.
    WhatIsLeft,
}

/// Why there is no sky model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoSkyModel {
    /// It takes at least three frames to see how the stars move.
    TooFewFrames,
    /// Hardly any photos say when they were taken, or somebody changed the clock between them, so nobody knows how
    /// far the sky turned from one to the next.
    NoCaptureTimes,
    /// There are too few stars that turn together.
    TooFewStars,
}

const FEWEST_FRAMES: usize = 3;

/// How many different stars it takes. With 6 of them, others can be several pixels from where the model puts them
/// by the end of a night. With 12, it is less than 0.1.
const FEWEST_STARS: usize = 10;

/// How long the turns are over which a model is made more exact, in seconds and at least in frames, and how many
/// numbers may change: the axis and the focal length, then the lens's centre, then its distortion.
type Round = (f64, f64, usize);
const ALL_TURNS: &[Round] = &[
    (200.0, 2.2, 3),
    (600.0, 4.2, 5),
    (1800.0, 8.2, 7),
    (5400.0, 20.2, 7),
    (f64::INFINITY, f64::INFINITY, 7),
    (f64::INFINITY, f64::INFINITY, 7),
];
const SHORT_TURNS: &[Round] = ALL_TURNS.split_at(2).0;
const LONG_TURNS: &[Round] = ALL_TURNS.split_at(4).1;

/// How exact the model is already when the clock is compared with the stars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It was made from turns of a few minutes, so it only confirms what the clock says.
    Rough,
    /// It becomes exact together with the steps that the stars tell.
    Settling,
    /// It is exact, so it shows whether a few seconds are the clock's fault.
    Exact,
}

/// How many stars of a frame are followed at first, and how many when the model is made more exact.
const FOLLOWED: usize = 300;
const COMPARED: usize = 700;

/// How many stars a frame has to show before it means something that another one doesn't have them.
const MANY: usize = 2 * FEWEST_STARS;

/// How close to where it is expected a star has to be to fit, in pixels.
pub(crate) const FITS: f64 = 3.0;

/// How far from where it is expected a star may be to count for how exact the model is, in pixels.
const CLOSE: f64 = 4.0;

/// What the sky moves less far than this, in pixels, could be anything.
const HARDLY: f64 = 2.0;

/// Finds the model for the stars of all frames, in the order they were taken. `names` are those of their files,
/// and `size` is the picture's.
pub(crate) fn find(
    names: &[String],
    stars: &[&[Star]],
    moments: &Moments,
    size: [f64; 2],
) -> Result<SkyModel, NoSkyModel> {
    if stars.len() < FEWEST_FRAMES {
        return Err(NoSkyModel::TooFewFrames);
    }
    let mut evidence = Evidence::new(stars, moments, size).ok_or(NoSkyModel::NoCaptureTimes)?;
    let guesses = evidence.first_guesses().ok_or(NoSkyModel::TooFewStars)?;
    // A wrong step would spoil the model. One for some minutes is enough to see which of them are right.
    let rough = guesses
        .iter()
        .filter_map(|guess| evidence.refine(*guess, SHORT_TURNS));
    let (rough, _) = rough
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .ok_or(NoSkyModel::TooFewStars)?;
    evidence.connect(&rough, Stage::Rough);
    let refined = guesses
        .iter()
        .filter_map(|guess| evidence.refine(*guess, ALL_TURNS))
        .filter(|(sky, _)| sky.lens.could_exist());
    let mut kinds: Vec<_> = refined
        .map(|(sky, error)| match sky.lens.projection {
            // One that isn't clearly better than an ordinary lens is an ordinary lens.
            Projection::Rectilinear => (sky, 0.97 * error),
            _ => (sky, error),
        })
        .collect();
    kinds.sort_by(|(_, a), (_, b)| a.total_cmp(b));
    let mut kinds = kinds.into_iter();
    let sky = kinds
        .find_map(|(sky, _)| {
            let sky = evidence.settle_all(sky)?;
            evidence.is_shown_by_stars(&sky).then_some(sky)
        })
        .ok_or(NoSkyModel::TooFewStars)?;
    evidence.connect_frames_without_a_time(&sky);
    let unconfirmed = evidence.line_up();
    evidence.make_whole_seconds_exact(&sky);
    let first = evidence.turned[0];
    let typical_error = evidence
        .typical_error(&sky)
        .ok_or(NoSkyModel::TooFewStars)?;
    let north_pole = sky.axis.map(|part| -part);
    let ahead = if sky.axis[2] > 0.0 {
        sky.axis
    } else {
        north_pole
    };
    let mut model = SkyModel {
        north_pole,
        pole: sky.lens.place(ahead),
        turned_degrees: evidence
            .turned
            .iter()
            .map(|turned| (turned - first).to_degrees())
            .collect(),
        unconfirmed_steps: unconfirmed
            .into_iter()
            .map(|(after, assumed)| {
                let between = [after - 1, after].map(|frame| names[frame].clone());
                UnconfirmedStep { between, assumed }
            })
            .collect(),
        lens: sky.lens,
        typical_error,
        bright_stars: Vec::new(),
    };
    model.bright_stars = evidence.bright_stars(&model, &sky);
    Ok(model)
}

impl SkyModel {
    /// Where a star that is at `place` in the frame `from` has to be in the middle of any other frame. `None` if
    /// the lens can't show it there.
    pub(crate) fn way_of(
        &self,
        place: [f64; 2],
        from: usize,
    ) -> impl Fn(usize) -> Option<[f64; 2]> {
        let Sky { lens, axis } = self.sky();
        let star = lens.direction(place);
        move |to| {
            let turn = self.turned_degrees[to] - self.turned_degrees[from];
            lens.place(turned(star?, axis, turn.to_radians()))
        }
    }

    /// How far the brighter stars of each frame are from where the model puts them so many frames later, in pixels. `None`
    /// for a star that isn't within `FITS` of there. The results are in the order of the stars, so that those of two models
    /// can be compared.
    pub(crate) fn misses_after(&self, later: usize, stars: &[&[Star]]) -> Vec<Option<f64>> {
        let sky = self.sky();
        let frames: Vec<_> = stars
            .iter()
            .map(|stars| Stars::new(stars.iter().copied()))
            .collect();
        let pairs = (0..frames.len().saturating_sub(later)).into_par_iter();
        let misses = pairs.flat_map_iter(|from| {
            let to = from + later;
            let turn = (self.turned_degrees[to] - self.turned_degrees[from]).to_radians();
            let there = &frames[to];
            let places = frames[from].places.iter().take(FOLLOWED);
            places.map(move |&place| {
                let (_, miss) = there.nearest(sky.moved(place, turn)?, FITS)?;
                Some(miss)
            })
        });
        misses.collect()
    }

    /// How fast a star at `place` moves, in pixels per second.
    pub(crate) fn speed_at(&self, place: [f64; 2]) -> Option<f64> {
        const SECONDS: f64 = 10.0;
        let later = self.sky().moved(place, SECONDS * RADIANS_PER_SECOND)?;
        Some(distance(place, later) / SECONDS)
    }

    /// The two ends of the line that a star at `place` draws while the shutter is open for so many seconds.
    pub(crate) fn line_at(&self, place: [f64; 2], seconds: f64) -> Option<[[f64; 2]; 2]> {
        let angle = seconds / 2.0 * RADIANS_PER_SECOND;
        let sky = self.sky();
        Some([sky.moved(place, -angle)?, sky.moved(place, angle)?])
    }

    /// How long it was from the middle of one frame's exposure to that of another, as the sky turned.
    pub(crate) fn seconds_between(&self, from: usize, to: usize) -> f64 {
        (self.turned_degrees[to] - self.turned_degrees[from]).to_radians() / RADIANS_PER_SECOND
    }

    /// Where a star is after so many seconds, or was before them if they are less than 0, if it is now in this direction.
    /// `None` if the lens can't show it there.
    pub(crate) fn place_after(&self, star: Direction, seconds: f64) -> Option<[f64; 2]> {
        let Sky { lens, axis } = self.sky();
        lens.place(turned(star, axis, seconds * RADIANS_PER_SECOND))
    }

    /// Says that the picture shows only this part of the frames. Places are always those in the picture.
    pub(crate) fn crop(&mut self, part: Part) {
        let corner = [part.left, part.top].map(|side| side as f64);
        let move_by_corner = |place: &mut [f64; 2]| {
            (0..2).for_each(|side| place[side] -= corner[side]);
        };
        move_by_corner(&mut self.lens.centre);
        self.pole.iter_mut().for_each(move_by_corner);
        (self.bright_stars.iter_mut()).for_each(|star| move_by_corner(&mut star.place));
    }

    fn sky(&self) -> Sky {
        Sky {
            lens: self.lens,
            axis: self.north_pole.map(|part| -part),
        }
    }
}

/// A lens under a turning sky.
#[derive(Clone, Copy, Debug)]
struct Sky {
    lens: Lens,
    /// The sky turns clockwise around it, seen from the camera, so it is the direction of the southern pole.
    axis: Direction,
}

impl Sky {
    /// Where a star is that was at `place` before the sky turned by an angle.
    fn moved(&self, place: [f64; 2], angle: f64) -> Option<[f64; 2]> {
        let star = self.lens.direction(place)?;
        self.lens.place(turned(star, self.axis, angle))
    }
}

/// The stars of one frame that may move, the brightest first.
pub(crate) struct Stars {
    pub places: Vec<[f64; 2]>,
    light: Vec<f32>,
    /// The same places from left to right, each with its number above.
    from_left: Vec<([f64; 2], usize)>,
}

impl Stars {
    fn new(stars: impl Iterator<Item = Star>) -> Self {
        let (places, light): (Vec<_>, Vec<_>) = stars.map(|star| (star.place, star.light)).unzip();
        let mut from_left: Vec<_> = places.iter().copied().zip(0..).collect();
        from_left.sort_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]));
        Self {
            places,
            light,
            from_left,
        }
    }

    /// The stars that are less than `reach` away from a place, with their distances.
    fn near(&self, place: [f64; 2], reach: f64) -> impl Iterator<Item = (usize, f64)> {
        let first = (self.from_left).partition_point(|(other, _)| other[0] < place[0] - reach);
        self.from_left[first..]
            .iter()
            .take_while(move |(other, _)| other[0] < place[0] + reach)
            .map(move |&(other, number)| (number, distance(place, other)))
            .filter(move |&(_, distance)| distance < reach)
    }

    /// The one that is the nearest to a place and less than `reach` away, and its distance.
    pub fn nearest(&self, place: [f64; 2], reach: f64) -> Option<(usize, f64)> {
        self.near(place, reach)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
    }

    /// Takes the brightest of these stars, and finds those that are in another frame within `reach` of where the
    /// model puts them. The sky turned by `angle` in between.
    fn seen_again(
        &self,
        sky: &Sky,
        there: &Self,
        angle: f64,
        most: usize,
        reach: f64,
    ) -> impl Iterator<Item = Pair> {
        self.places.iter().take(most).filter_map(move |&from| {
            let expected = sky.moved(from, angle)?;
            let (star, _) = there.nearest(expected, reach)?;
            Some(Pair {
                from,
                expected,
                to: there.places[star],
            })
        })
    }
}

/// What the model is made from: the stars in the frames, and the times between them.
struct Evidence {
    frames: Vec<Stars>,
    /// How far the sky had turned by the middle of each frame, in radians.
    turned: Vec<f64>,
    known: Vec<Known>,
    /// How far it had turned if the camera's clock is right, and the usual step where the clock doesn't tell.
    by_clock: Vec<f64>,
    /// The frames whose turns go together, in the order they were taken. Each frame is in one of these spans.
    /// Between two of them, nobody knows how far the sky turned.
    spans: Vec<Vec<usize>>,
    /// What each frame shows of the sky, for finding out how far it turned.
    seen: Vec<Seen>,
    /// How far it turns from one frame to the next, usually.
    usual_turn: f64,
    /// How far stars usually are from where the model puts them, in pixels.
    usual_error: f64,
    size: [f64; 2],
}

/// The brightest stars of a frame.
struct Seen {
    stars: Stars,
    /// Whether all of them move with the sky, as other frames show. If none do, they may be lamps, or stars of a
    /// frame whose time is wrong.
    are_sure: bool,
}

/// How a star moved through a few frames in a row.
struct Motion {
    /// Where it was in the middle of its way.
    place: [f64; 2],
    /// How far it moves per radian that the sky turns.
    speed: [f64; 2],
}

impl Evidence {
    /// `None` if too few frames say when they were taken.
    fn new(stars: &[&[Star]], moments: &Moments, size: [f64; 2]) -> Option<Self> {
        let turned: Vec<_> = (moments.seconds.iter().map(|s| s * RADIANS_PER_SECOND)).collect();
        let mut spans = frames_of_each_clock(&moments.known);
        let without_a_time = (0..stars.len()).filter(|&frame| moments.known[frame] == Known::No);
        spans.extend(without_a_time.map(|frame| vec![frame]));
        if spans.iter().all(|frames| frames.len() < FEWEST_FRAMES) {
            return None;
        }
        let steps = spans.iter().flat_map(|frames| frames.windows(2));
        let usual_turn = median(steps.map(|pair| turned[pair[1]] - turned[pair[0]]))?;
        Some(Self {
            frames: without_those_that_stand_still(stars, usual_turn),
            usual_turn,
            usual_error: f64::INFINITY,
            by_clock: turned.clone(),
            turned,
            known: moments.known.clone(),
            spans,
            seen: Vec::new(),
            size,
        })
    }

    fn middle(&self) -> [f64; 2] {
        self.size.map(|size| (size - 1.0) / 2.0)
    }

    /// Follows stars through some frames, one after the other, as many of them as go on evenly.
    fn motions(&self, frames: &[usize]) -> Vec<Motion> {
        // How far from where it is expected a star may be, in pixels.
        const TOLERANCE: f64 = 4.0;
        let reach = 0.08 * self.size[0].max(self.size[1]);
        let turned: Vec<_> = frames.iter().map(|&frame| self.turned[frame]).collect();
        let frames: Vec<_> = frames.iter().map(|&frame| &self.frames[frame]).collect();
        let alike = |a: f32, b: f32| b > 0.4 * a && b < 2.5 * a;
        let mut motions = Vec::new();
        for (number, &start) in frames[0].places.iter().take(FOLLOWED).enumerate() {
            let light = frames[0].light[number];
            for (second, _) in frames[1].near(start, reach) {
                if second >= FOLLOWED || !alike(light, frames[1].light[second]) {
                    continue;
                }
                let mut way = vec![start, frames[1].places[second]];
                for (step, stars) in frames.iter().enumerate().skip(2) {
                    // When the camera trembles, a line can be closer than a curve, which makes more of it.
                    let expected = [3, 2].map(|places| go_on(&way, &turned, places));
                    let next = expected
                        .iter()
                        .find_map(|&place| stars.nearest(place, TOLERANCE));
                    let Some((next, _)) = next else {
                        break;
                    };
                    if !alike(light, stars.light[next]) {
                        break;
                    }
                    debug_assert_eq!(way.len(), step);
                    way.push(stars.places[next]);
                }
                if way.len() == frames.len() {
                    motions.push(Motion::along(&way, &turned));
                }
            }
        }
        motions
    }

    /// Follows stars through so many frames, from everywhere in the sequence where there is no pause. `longest` is
    /// how many the longest span has. Also returns how far the sky usually turned from the first to the last.
    fn motions_through(&self, frames: usize, longest: usize) -> (Vec<Motion>, f64) {
        /// How far it should turn, so that stars move by a few pixels. That takes four minutes. With short
        /// exposures, frames in between are left out.
        const TURN: f64 = 1.0 / 180.0 * PI;
        let every = (TURN / (self.usual_turn * (frames - 1) as f64)).ceil() as usize;
        let every = every.clamp(1, (longest - 1) / (frames - 1));
        let turn = self.usual_turn * (every * (frames - 1)) as f64;
        let windows = (self.spans.iter()).flat_map(|span| span.windows(every * (frames - 1) + 1));
        let windows: Vec<_> = windows
            .map(|window| window.iter().copied().step_by(every).collect::<Vec<_>>())
            .filter(|window| {
                let mut steps = window.windows(2);
                let turned = self.turned[window[frames - 1]] - self.turned[window[0]];
                // Without fractions of a second, two short exposures can have the same time.
                steps.all(|step| self.turned[step[1]] > self.turned[step[0]]) && turned < 1.4 * turn
            })
            .collect();
        let motions = windows
            .par_iter()
            .flat_map_iter(|window| self.motions(window))
            // What hardly moves is no star, or too close to the pole to say much.
            .filter(|motion| motion.speed[0].hypot(motion.speed[1]) * turn > 2.0)
            .collect();
        (motions, turn)
    }

    /// Finds the axis and the focal length for each kind of lens that could fit, from how fast stars move.
    fn first_guesses(&self) -> Option<Vec<Sky>> {
        const MOST_MOTIONS: usize = 1500;
        const FOCAL_LENGTHS: i32 = 50;
        let longest = self.spans.iter().map(Vec::len).max()?;
        // Three show less well what is a star, but there may be a pause after them.
        let (mut motions, turn) = (FEWEST_FRAMES..=longest.min(5))
            .rev()
            .map(|frames| self.motions_through(frames, longest))
            .find(|(motions, _)| motions.len() >= FEWEST_STARS)?;
        // Take them evenly from the whole night.
        let every = motions.len().div_ceil(MOST_MOTIONS);
        motions = motions.into_iter().step_by(every).collect();

        let tried = Projection::ALL.map(|projection| {
            // From a fisheye that shows the whole sky to a very long lens.
            let guesses = (0..FOCAL_LENGTHS).into_par_iter().filter_map(|step| {
                let share = 0.25 * 60_f64.powf(f64::from(step) / f64::from(FOCAL_LENGTHS - 1));
                let focal_length = share * self.size[0].max(self.size[1]);
                let lens = Lens::new(projection, focal_length, self.middle(), [0.0; 2], self.size);
                axis_for(lens.could_exist().then_some(lens)?, &motions, turn)
            });
            let guesses: Vec<_> = guesses.collect();
            let best = guesses.into_iter().min_by(|(_, a), (_, b)| a.total_cmp(b));
            best.map(|(sky, _)| self.polish(sky, &motions, turn))
        });
        let tried: Vec<_> = tried
            .into_iter()
            .flatten()
            .filter(|(sky, _)| sky.lens.could_exist())
            .collect();
        let least = tried
            .iter()
            .map(|(_, error)| *error)
            .fold(f64::INFINITY, f64::min);
        // In a few minutes, an ordinary lens with its distortion can look like a fisheye without any.
        let guesses = tried.into_iter();
        let guesses = guesses.filter(|(_, error)| *error < 1.5 * least + 0.1);
        Some(guesses.map(|(sky, _)| sky).collect())
    }

    /// Makes a first guess more exact with the same motions. Also returns its typical error over a motion.
    fn polish(&self, sky: Sky, motions: &[Motion], turn: f64) -> (Sky, f64) {
        let shape = Shape::new(sky, self.size);
        let misses = |sky: &Sky| -> Vec<[f64; 2]> {
            let miss = |motion: &Motion| {
                let ends = [-turn / 2.0, turn / 2.0].map(|angle| sky.moved(motion.place, angle));
                match ends {
                    [Some(start), Some(end)] => {
                        [0, 1].map(|i| end[i] - start[i] - motion.speed[i] * turn)
                    }
                    _ => [50.0; 2],
                }
            };
            motions.par_iter().map(miss).collect()
        };
        let mut numbers = [0.0; 3];
        minimise(&mut numbers, &[1e-4; 3], 1.0, &[0.0; 3], |numbers| {
            misses(&shape.sky(numbers))
        });
        let sky = shape.sky(&numbers);
        let error = median(misses(&sky).into_iter().map(|[x, y]| x.hypot(y)));
        (sky, error.unwrap_or(f64::INFINITY))
    }

    /// Makes the model more exact over longer and longer turns, as `rounds` says. Also returns its typical error
    /// over the longest of them. `None` if too few stars are where it puts them.
    fn refine(&self, guess: Sky, rounds: &[Round]) -> Option<(Sky, f64)> {
        let (sky, error, _) = self.refine_with_steps(guess, rounds, &[])?;
        Some((sky, error))
    }

    /// Does the same, and at the same time makes the steps before some frames more exact, whose lengths only the
    /// stars tell. Also returns how far the sky had turned by each frame then.
    fn refine_with_steps(
        &self,
        guess: Sky,
        rounds: &[Round],
        by_stars: &[usize],
    ) -> Option<(Sky, f64, Vec<f64>)> {
        const MOST_PAIRS: usize = 12_000;
        /// How much more exact the positions must become before a number is believed that is as far from the
        /// usual one as lenses normally are, as a share of the picture's longer side: 0.06 pixels of 7360. A
        /// long lens hardly shows where its centre is, and would otherwise end up far outside the picture. A
        /// stereographic one doesn't show it at all: moving its centre and its poles gives the same paths.
        const WORTH: f64 = 8e-6;
        let span_of = self.span_of_each();
        // A longer step takes all later frames of its span along.
        let longer = |lengths: &[f64]| -> Vec<f64> {
            let by = |frame: usize| {
                let steps = by_stars.iter().zip(lengths);
                let steps =
                    steps.filter(|(step, _)| **step <= frame && span_of[**step] == span_of[frame]);
                steps.map(|(_, length)| length).sum::<f64>()
            };
            (0..self.frames.len()).map(by).collect()
        };
        let mut turned = self.turned.clone();
        let mut sky = guess;
        let (mut reach, mut error) = (6.0, f64::INFINITY);
        for &(seconds, frames, free) in rounds {
            let shape = Shape::new(sky, self.size);
            let numbers = shape.numbers();
            let away = self.frames_to_move(&sky);
            let longest = (seconds * RADIANS_PER_SECOND)
                .max(frames * self.usual_turn)
                .max((away as f64 + 0.2) * self.usual_turn);
            let mut pairs = self.pairs(&sky, &turned, by_stars, longest, reach);
            if pairs.len() < 3 * FEWEST_STARS {
                return None;
            }
            let every = pairs.len().div_ceil(MOST_PAIRS);
            pairs = pairs.into_iter().step_by(every).collect();

            let misses = |sky: &Sky, lengths: &[f64]| -> Vec<[f64; 2]> {
                let longer = longer(lengths);
                let miss = |(pair, [first, second]): &(Pair, [usize; 2])| {
                    let angle = turned[*second] - turned[*first] + longer[*second] - longer[*first];
                    match sky.moved(pair.from, angle) {
                        Some(place) => [0, 1].map(|i| place[i] - pair.to[i]),
                        None => [30.0; 2],
                    }
                };
                pairs.par_iter().map(miss).collect()
            };
            let with = |changed: &[f64]| {
                let mut all = numbers;
                all[..free].copy_from_slice(changed);
                all
            };
            // The model's numbers, and then how much longer those steps are.
            let mut changed = numbers[..free].to_vec();
            changed.resize(free + by_stars.len(), 0.0);
            let mut steps = [1e-4, 1e-4, 1e-4, 0.05, 0.05, 0.01, 0.01][..free].to_vec();
            steps.resize(changed.len(), 1e-4);
            let longer_side = self.size[0].max(self.size[1]);
            let unusual = WORTH * longer_side * (pairs.len() as f64).sqrt();
            let mut pulls = [0.0, 0.0, 0.0, unusual, unusual, unusual, unusual][..free].to_vec();
            pulls.resize(changed.len(), 0.0);
            minimise(&mut changed, &steps, 0.5, &pulls, |changed| {
                let (model, lengths) = changed.split_at(free);
                misses(&shape.sky(&with(model)), lengths)
            });
            let (model, lengths) = changed.split_at(free);
            sky = shape.sky(&with(model));
            let off = misses(&sky, lengths).into_iter();
            error = median(off.map(|[x, y]| x.hypot(y)))?;
            for (turned, longer) in turned.iter_mut().zip(longer(lengths)) {
                *turned += longer;
            }
            reach = (5.0 * error).clamp(2.0, 6.0);
        }
        Some((sky, error, turned))
    }

    /// Finds stars that are in two frames, where the model says they are. The sky turned by at most `longest`
    /// in between. By each frame, it had `turned` so far. Some of the pairs cross the steps before the frames
    /// `by_stars`.
    fn pairs(
        &self,
        sky: &Sky,
        turned: &[f64],
        by_stars: &[usize],
        longest: f64,
        reach: f64,
    ) -> Vec<(Pair, [usize; 2])> {
        const FRAMES: usize = 24;
        // Frames from the whole night, each with the next one in which the stars are somewhere else.
        let last = self.frames.len() - 1;
        let away = self.frames_to_move(sky);
        let mut chosen: Vec<_> = (0..FRAMES)
            .map(|place| place * last / (FRAMES - 1))
            .flat_map(|frame| [frame, (frame + away).min(last)])
            .collect();
        chosen.sort_unstable();
        chosen.dedup();
        let both = |(place, &first): (usize, &usize)| {
            let later = chosen[place + 1..].iter();
            later
                .map(move |&second| (first, second))
                .collect::<Vec<_>>()
        };
        let mut both: Vec<_> = chosen.iter().enumerate().flat_map(both).collect();
        let span_of = self.span_of_each();
        both.extend(by_stars.iter().filter_map(|&second| {
            let first = (0..second)
                .rev()
                .find(|&first| span_of[first] == span_of[second])?;
            Some((first, second))
        }));
        both.into_par_iter()
            .filter(|&(first, second)| span_of[first] == span_of[second])
            .map(|(first, second)| (first, second, turned[second] - turned[first]))
            .filter(|(_, _, angle)| angle.abs() <= longest)
            .flat_map_iter(|(first, second, angle)| {
                let there = &self.frames[second];
                let pairs = self.frames[first].seen_again(sky, there, angle, COMPARED, reach);
                pairs.map(move |pair| (pair, [first, second]))
            })
            .filter(|(pair, _)| distance(pair.from, pair.expected) > HARDLY)
            .collect()
    }

    /// The number of the span that each frame is in. Those that aren't in one yet have a number of their own.
    fn span_of_each(&self) -> Vec<usize> {
        let mut span_of: Vec<_> = (self.spans.len()..).take(self.frames.len()).collect();
        for (number, span) in self.spans.iter().enumerate() {
            span.iter().for_each(|&frame| span_of[frame] = number);
        }
        span_of
    }

    /// The frames that ordinary steps of one clock connect, without those that don't say when they were taken.
    fn runs(&self) -> Vec<Vec<usize>> {
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for (frame, known) in self.known.iter().enumerate() {
            match runs.last_mut() {
                _ if known.clock().is_none() => {}
                Some(run) if !known.is_after_unusual_step() => run.push(frame),
                _ => runs.push(vec![frame]),
            }
        }
        runs
    }

    /// Goes on until the model and the steps that only the stars tell suit each other. They have to be found
    /// together: a step that is wrong by a few seconds makes the lens a little wrong, and with such a lens the
    /// step looks almost right.
    fn settle_all(&mut self, mut sky: Sky) -> Option<Sky> {
        const ROUNDS: usize = 6;
        for round in 1..=ROUNDS {
            let before = self.turned.clone();
            let spans_before = self.spans.len();
            self.connect(&sky, Stage::Settling);
            let is_settled = self.is_close(&before) && self.spans.len() == spans_before;
            if is_settled && round == 1 {
                return Some(sky); // the stars tell no other time anywhere
            }
            if is_settled {
                break;
            }
            sky = self.refine_with_steps_by_stars(sky)?;
        }
        self.connect(&sky, Stage::Exact);
        self.refine_with_steps_by_stars(sky)
    }

    /// Makes the model and the steps that only the stars tell more exact. `None` if that leads to a lens that
    /// nobody makes: when the camera trembles more than the stars move, they don't show it.
    fn refine_with_steps_by_stars(&mut self, guess: Sky) -> Option<Sky> {
        /// More would take long. The longest ones have the most to do with the lens.
        const MOST: usize = 20;
        let length = |turned: &[f64], [first, second]: [usize; 2]| turned[second] - turned[first];
        let mut by_stars: Vec<_> = (self.spans.iter())
            .flat_map(|span| span.windows(2).map(|pair| [pair[0], pair[1]]))
            .filter(|&step| {
                (length(&self.turned, step) - length(&self.by_clock, step)).abs() > 1e-9
            })
            .collect();
        by_stars.sort_by(|&a, &b| length(&self.turned, b).total_cmp(&length(&self.turned, a)));
        by_stars.truncate(MOST);
        let by_stars: Vec<_> = by_stars.into_iter().map(|[_, second]| second).collect();
        let sky;
        (sky, _, self.turned) = self.refine_with_steps(guess, LONG_TURNS, &by_stars)?;
        sky.lens.could_exist().then_some(sky)
    }

    /// Whether the turns are the same as before, to a fraction of a second.
    fn is_close(&self, before: &[f64]) -> bool {
        const EXACT: f64 = 0.2 * RADIANS_PER_SECOND;
        let mut both = self.turned.iter().zip(before);
        both.all(|(now, before)| (now - before).abs() < EXACT)
    }

    /// Finds out from the stars how far the sky turned in each step that isn't as long as usual, or that they
    /// contradict, and puts the frames that go together into spans. A rough model only confirms what the clock says.
    fn connect(&mut self, sky: &Sky, stage: Stage) {
        /// Behind so many spans that nobody can join, no more are tried.
        const LOOK_BACK: usize = 4;
        let runs = self.runs();
        self.seen = self.look_for_what_moves(sky);
        let runs: Vec<_> = runs
            .iter()
            .flat_map(|run| self.split_where_stars_contradict(sky, run))
            .collect();
        self.turned.clone_from(&self.by_clock);
        self.usual_error = self.typical_error(sky).unwrap_or(f64::INFINITY);
        self.spans.clear();
        for run in runs {
            let shows_stars = |&frame: &usize| self.shows_stars(frame);
            let nearest = (0..self.spans.len()).rev();
            let nearest = nearest.filter(|&span| self.spans[span].iter().any(shows_stars));
            let nearest = nearest.take(LOOK_BACK);
            let joined = nearest
                .filter_map(|span| {
                    let missing = self.missing(sky, stage, [&self.spans[span], &run])?;
                    Some((span, missing))
                })
                .next();
            let mut span = Vec::new();
            if let Some((joined, missing)) = joined {
                run.iter().for_each(|&frame| self.turned[frame] += missing);
                span = self.spans.remove(joined);
            }
            span.extend(run);
            self.spans.push(span);
        }
        let without_a_time = (0..self.frames.len()).filter(|&frame| self.known[frame] == Known::No);
        self.spans.extend(without_a_time.map(|frame| vec![frame]));
    }

    fn shows_stars(&self, frame: usize) -> bool {
        self.seen[frame].stars.places.len() >= FEWEST_STARS
    }

    /// How many frames it takes until most stars have moved further than a lamp could seem to. Close to a pole,
    /// that is many more than elsewhere.
    fn frames_to_move(&self, sky: &Sky) -> usize {
        const FAR: f64 = 8.0; // pixels
        const PLACES: usize = 7; // along each side
        let places = (0..PLACES * PLACES).map(|number| {
            let place = [number % PLACES, number / PLACES];
            [0, 1].map(|i| (place[i] as f64 + 0.5) / PLACES as f64 * self.size[i])
        });
        let ways =
            places.filter_map(|place| Some(distance(place, sky.moved(place, self.usual_turn)?)));
        let way = median(ways).unwrap_or(FAR);
        ((FAR / way).ceil() as usize).clamp(1, self.frames.len())
    }

    /// Keeps the spots that are where the sky takes them in another frame, by the camera's clock. Lamps that are
    /// lit for a few frames, and what clouds look like, aren't.
    ///
    /// If a frame shows many spots but others have hardly any of them, it keeps them all: its time may be wrong, or
    /// somebody moved the camera.
    fn look_for_what_moves(&self, sky: &Sky) -> Vec<Seen> {
        const REACH: f64 = 2.0;
        /// Of 400 spots that others don't have, about one in 25 seems to move by chance in a picture of 900 x 600,
        /// and far fewer in a larger one.
        const MORE_THAN_CHANCE: usize = 15;
        let far = self.frames_to_move(sky);
        let mut others = vec![Vec::new(); self.frames.len()];
        for run in frames_of_each_clock(&self.known) {
            for (place, &frame) in run.iter().enumerate() {
                let away = [far, 2 * far];
                let before = away.map(|away| place.checked_sub(away));
                let after = away.map(|away| Some(place + away));
                let places = before.into_iter().chain(after).flatten();
                let others_near = places.filter_map(|place| run.get(place).copied());
                others[frame] = others_near
                    .filter(|&other| self.frames[other].places.len() >= MANY)
                    .collect();
            }
        }
        let seen = |frame: usize| {
            let stars = &self.frames[frame];
            let moves = |star: &Star| {
                others[frame].iter().any(|&other| {
                    let turn = self.by_clock[other] - self.by_clock[frame];
                    sky.moved(star.place, turn).is_some_and(|expected| {
                        distance(star.place, expected) > FITS
                            && self.frames[other].nearest(expected, REACH).is_some()
                    })
                })
            };
            let brightest = stars.places.iter().zip(&stars.light).take(COMPARED);
            let brightest: Vec<_> = brightest
                .map(|(&place, &light)| Star {
                    place,
                    light,
                    whole_light: None,
                    can_be_a_bump: false,
                })
                .collect();
            let moving: Vec<_> = brightest.iter().copied().filter(moves).collect();
            let shows_few = brightest.len() < MANY;
            let are_sure = !others[frame].is_empty()
                && (shows_few || moving.len() * MORE_THAN_CHANCE > brightest.len());
            let stars = if are_sure { moving } else { brightest };
            Seen {
                stars: Stars::new(stars.into_iter()),
                are_sure,
            }
        };
        (0..self.frames.len()).into_par_iter().map(seen).collect()
    }

    /// Splits a run where the stars aren't where ordinary steps would take them, although frames on both sides show
    /// many. Somebody may have moved the camera, or set its clock back by as long as a pause. If there are cloudy
    /// frames in between, it can have been before or after any of them, so each is on its own.
    fn split_where_stars_contradict(&self, sky: &Sky, run: &[usize]) -> Vec<Vec<usize>> {
        let shows_many = |&place: &usize| self.seen[run[place]].stars.places.len() >= MANY;
        let is_sure = |&place: &usize| self.seen[run[place]].are_sure;
        let clear: Vec<_> = (0..run.len()).filter(shows_many).collect();
        let sure: Vec<_> = clear.iter().copied().filter(is_sure).collect();
        let is_contradicted = |[first, second]: [usize; 2]| {
            let frames = [run[first], run[second]];
            let turn = self.by_clock[frames[1]] - self.by_clock[frames[0]];
            self.is_contradicted(sky, frames, turn)
                .then_some((frames, turn))
        };
        // Many spots may be lamps, or what clouds look like. They are stars if they fit those of another frame after
        // all, only not at the clock's time.
        let is_doubtful = |pair: &[usize; 2]| {
            is_contradicted(*pair)
                .is_some_and(|(frames, turn)| self.fit_somewhere_else(sky, frames, turn))
        };
        let next_to = |places: &[usize]| -> Vec<[usize; 2]> {
            places.windows(2).map(|pair| [pair[0], pair[1]]).collect()
        };
        let sure_ones = next_to(&sure).into_iter();
        let sure_ones = sure_ones.filter(|&pair| is_contradicted(pair).is_some());
        let others = next_to(&clear).into_iter().filter(is_doubtful);
        // A cloudy frame can be between those that show stars.
        let before = sure.first().and_then(|&first| {
            let places = clear.iter().rev().filter(|&&place| place < first);
            places.map(|&place| [place, first]).find(is_doubtful)
        });
        let after = sure.last().and_then(|&last| {
            let places = clear.iter().filter(|&&place| place > last);
            places.map(|&place| [last, place]).find(is_doubtful)
        });
        let mut goes_on = vec![true; run.len()];
        for [first, second] in sure_ones.chain(others).chain(before).chain(after) {
            goes_on[first + 1..=second].fill(false);
        }
        let mut pieces: Vec<Vec<usize>> = Vec::new();
        for (&frame, goes_on) in run.iter().zip(goes_on) {
            match pieces.last_mut() {
                Some(piece) if goes_on => piece.push(frame),
                _ => pieces.push(vec![frame]),
            }
        }
        pieces
    }

    /// Whether the stars of two frames fit together if the sky turned further than by `turn`, or less far, or if
    /// somebody moved the camera.
    fn fit_somewhere_else(&self, sky: &Sky, frames: [usize; 2], turn: f64) -> bool {
        self.fit_if_moved(sky, frames, turn) || {
            let now = self.turned[frames[1]] - self.turned[frames[0]];
            let sides = frames.map(|frame| vec![frame]);
            self.search(sky, &sides, [-now, TAU - now]).is_some()
        }
    }

    /// Whether a good part of the stars of two frames are off in the same way.
    fn fit_if_moved(&self, sky: &Sky, frames: [usize; 2], turn: f64) -> bool {
        let [stars, there] = frames.map(|frame| {
            let places = &self.seen[frame].stars.places;
            &places[..places.len().min(FOLLOWED)]
        });
        // How often each way occurs, in steps of a few pixels.
        let mut ways: HashMap<[i32; 2], usize> = HashMap::new();
        for &from in stars {
            let Some(expected) = sky.moved(from, turn) else {
                continue;
            };
            // Lamps stand still.
            for to in there.iter().filter(|&&to| distance(from, to) > FITS) {
                let way = [0, 1].map(|i| ((to[i] - expected[i]) / FITS).floor() as i32);
                *ways.entry(way).or_default() += 1;
            }
        }
        let around = |&[right, down]: &[i32; 2]| -> usize {
            let next = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[x, y]| [right + x, down + y]);
            next.iter().filter_map(|way| ways.get(way)).sum()
        };
        let most = ways.keys().map(around).max().unwrap_or(0);
        let all = stars.len().min(there.len());
        most >= FEWEST_STARS && (Fit { fitting: most, all }).is_good()
    }

    /// Whether many stars of two frames should be in both after the sky turned like this, but hardly any are.
    fn is_contradicted(&self, sky: &Sky, frames: [usize; 2], turn: f64) -> bool {
        let fits = self.fits(sky, frames, turn, |_, _| true);
        fits.iter().all(|fit| fit.all >= MANY && !fit.is_good())
    }

    /// Whether a good part of the stars that two frames could share is in both.
    fn is_shared(&self, sky: &Sky, frames: [usize; 2], turn: f64) -> bool {
        let counts = |from, to| self.is_no_lamp(frames, from, to);
        self.fits(sky, frames, turn, counts)
            .iter()
            .any(Fit::is_good)
    }

    /// How many stars of the first frame are in the second one, and the other way round. `counts` says which of
    /// them count, by where they are and where the sky takes them.
    fn fits(
        &self,
        sky: &Sky,
        [first, second]: [usize; 2],
        turn: f64,
        counts: impl Fn([f64; 2], [f64; 2]) -> bool,
    ) -> [Fit; 2] {
        [(first, second, turn), (second, first, -turn)]
            .map(|(from, to, turn)| self.fit(sky, &self.directions(sky, from), to, turn, &counts))
    }

    /// By how much further the sky had turned by the second of two frames than it says now, if the clock is right.
    fn missing_by_clock(&self, first: usize, second: usize) -> f64 {
        let step = |turned: &[f64]| turned[second] - turned[first];
        step(&self.by_clock) - step(&self.turned)
    }

    /// The frames of two groups that are compared: those next to the step between the groups, and if they don't
    /// fit, those nearby that show the most stars. There may be clouds.
    fn tries(&self, [before, after]: [&[usize]; 2]) -> Vec<[Vec<usize>; 2]> {
        /// How many frames on each side are compared.
        const SIDE: usize = 2;
        /// How far they are looked for. Frames further away show other stars.
        const NEAR: usize = 16;
        let stars_in = |frame: usize| self.seen[frame].stars.places.len();
        let choose = |from_step: &mut dyn Iterator<Item = usize>| -> [Vec<usize>; 2] {
            let shows_stars = |&frame: &usize| self.shows_stars(frame);
            let mut near: Vec<_> = from_step.filter(shows_stars).take(NEAR).collect();
            let next_to_it = near.iter().copied().take(SIDE).collect();
            near.sort_by_key(|&frame| std::cmp::Reverse(stars_in(frame)));
            near.truncate(SIDE);
            [next_to_it, near]
        };
        let before = choose(&mut before.iter().rev().copied());
        let after = choose(&mut after.iter().copied());
        let mut tries: Vec<_> = before.into_iter().zip(after).map(|(a, b)| [a, b]).collect();
        tries.retain(|sides| sides.iter().all(|side| !side.is_empty()));
        tries.dedup();
        tries
    }

    /// By how much further the sky had turned by all frames of the second group than it says now, so that their
    /// stars fit those of the first one, which was taken before. `None` if they don't show it.
    fn missing(&self, sky: &Sky, stage: Stage, groups: [&[usize]; 2]) -> Option<f64> {
        /// How far the clock may be off without having been changed.
        const ROUNDING: f64 = 1.5 * RADIANS_PER_SECOND;
        /// How much longer than the clock shows a pause may have been: three hours.
        const LONGER: f64 = 10_800.0 * RADIANS_PER_SECOND;
        let (last, first) = (groups[0][groups[0].len() - 1], groups[1][0]);
        let clock = |frame: usize| self.known[frame].clock();
        let is_same_clock = clock(last).is_some() && clock(last) == clock(first);
        let by_clock = self.missing_by_clock(last, first);
        let shown = self.by_clock[first] - self.by_clock[last];
        let tries = self.tries(groups);
        // First, the clock's time or the usual one.
        let by_clock_or_usual = tries
            .iter()
            .find_map(|sides| Some((sides, self.settle(sky, sides, by_clock)?)));
        if stage == Stage::Rough {
            return (is_same_clock && by_clock_or_usual.is_some()).then_some(by_clock);
        }
        let now = self.turned[first] - self.turned[last];
        let (sides, found) = by_clock_or_usual.or_else(|| {
            // After a full turn, all stars are back.
            let turn = if is_same_clock { shown + LONGER } else { TAU };
            let most = turn.min(TAU - 2.0 * FITS / sky.lens.focal_length);
            tries
                .iter()
                .find_map(|sides| Some((sides, self.search(sky, sides, [-now, most - now])?)))
        })?;
        // Only the clock tells how many days there were in between.
        let days = if is_same_clock {
            ((by_clock - found) / TAU).round().max(0.0)
        } else {
            0.0
        };
        let found = found + days * TAU;
        if now + found < 0.0 {
            return None; // The sky doesn't turn back.
        }
        if is_same_clock && (found - by_clock).abs() < ROUNDING {
            return Some(by_clock);
        }
        if stage == Stage::Settling {
            return Some(found);
        }
        self.believed(sky, sides, by_clock, found, is_same_clock)
    }

    /// Whom to believe about how much is missing, the clock or the stars. `None` if neither can be. Without a time
    /// from the same clock, `by_clock` is only the usual time.
    ///
    /// Somebody who moves the camera moves the stars too. Another time nearly always seems to suit them a little
    /// better then, but they don't fit as well as they usually do.
    fn believed(
        &self,
        sky: &Sky,
        sides: &[Vec<usize>; 2],
        by_clock: f64,
        by_stars: f64,
        is_same_clock: bool,
    ) -> Option<f64> {
        /// How much closer the stars have to be than at the clock's time, to explain nearly all of it.
        const EXPLAINED: f64 = 0.25;
        /// How far away they may be if somebody only touched the camera, in pixels.
        const TOUCHED: f64 = 1.0;
        /// How much further away than usual they may be, and by how many pixels in addition: after a pause, stars
        /// are in another part of the picture.
        const AS_USUAL: (f64, f64) = (2.0, 0.1);
        let off = self.off(sky, sides, by_clock, by_stars)?;
        let is_as_usual = off.by_stars < AS_USUAL.0 * self.usual_error + AS_USUAL.1;
        if !is_same_clock {
            return is_as_usual.then_some(by_stars);
        }
        // Close to a pole, a camera that rolls looks like a sky that turns.
        let nearly_all = EXPLAINED * off.by_clock;
        let may_have_rolled = off.if_rolled < nearly_all.min(TOUCHED);
        if is_as_usual && off.by_stars < nearly_all && !may_have_rolled {
            return Some(by_stars);
        }
        (off.by_clock < TOUCHED).then_some(by_clock)
    }

    /// Finds out from the stars how far the sky had turned by each frame without a time, from those before it or
    /// after it.
    fn connect_frames_without_a_time(&mut self, sky: &Sky) {
        for frame in 0..self.frames.len() {
            if self.known[frame] != Known::No {
                continue;
            }
            let span_of = self.span_of_each();
            let others = |number: usize| {
                let span = self.spans[number].iter().copied();
                span.partition::<Vec<_>, _>(|&other| other < frame)
            };
            let before = frame.checked_sub(1).map(|before| span_of[before]);
            let after = (frame + 1..self.frames.len())
                .find(|&after| self.known[after] != Known::No)
                .map(|after| span_of[after]);
            let from_before = before.and_then(|number| {
                let groups = [&others(number).0[..], &[frame]];
                let missing = self.missing(sky, Stage::Exact, groups)?;
                Some((number, missing))
            });
            let joined = from_before.or_else(|| {
                let number = after?;
                let groups = [&[frame][..], &others(number).1];
                let missing = self.missing(sky, Stage::Exact, groups)?;
                Some((number, -missing))
            });
            if let Some((number, missing)) = joined {
                self.turned[frame] += missing;
                self.spans[number].push(frame);
                self.spans[number].sort_unstable();
                self.spans.retain(|span| *span != [frame]);
            }
        }
    }

    /// Puts the spans one after the other, as far apart as the clock says or as usual. Those between frames of
    /// another span have to fit in there. Returns each frame before which the step is only assumed.
    fn line_up(&mut self) -> Vec<(usize, Assumed)> {
        let frames = self.frames.len();
        let span_of = self.span_of_each();
        let go_together = |frame: usize| span_of[frame] == span_of[frame - 1];
        // These only tell how far apart the frames of one span are.
        let within = std::mem::replace(&mut self.turned, vec![f64::NAN; frames]);
        for frame in 0..frames {
            if !self.turned[frame].is_nan() {
                continue;
            }
            let mut turned = 0.0;
            if frame > 0 {
                let clock = self.known[frame].clock();
                let same_clock = (0..frame)
                    .rev()
                    .find(|&other| clock.is_some() && self.known[other].clock() == clock);
                let from = same_clock.unwrap_or(frame - 1);
                let step = self.by_clock[frame] - self.by_clock[from];
                turned = (self.turned[from] + step).max(self.turned[frame - 1]);
                let mut needed = 0.0;
                for later in frame + 1..frames {
                    if go_together(later) {
                        needed += within[later] - within[later - 1];
                    }
                    if !self.turned[later].is_nan() {
                        turned = turned.min(self.turned[later] - needed);
                        break;
                    }
                }
            }
            for &other in &self.spans[span_of[frame]] {
                self.turned[other] = turned + within[other] - within[frame];
            }
        }
        let is_close = |a: f64, b: f64| (a - b).abs() < 0.1 * RADIANS_PER_SECOND;
        let assumed = |frame: usize| {
            let step = |turned: &[f64]| turned[frame] - turned[frame - 1];
            let clocks = [frame - 1, frame].map(|frame| self.known[frame].clock());
            if !is_close(step(&self.turned), step(&self.by_clock)) {
                Assumed::WhatIsLeft
            } else if clocks[0].is_some() && clocks[0] == clocks[1] {
                Assumed::CameraClock
            } else {
                Assumed::UsualTime
            }
        };
        (1..frames)
            .filter(|&frame| !go_together(frame))
            .map(|frame| (frame, assumed(frame)))
            .collect()
    }

    /// Cameras that don't write fractions of a second leave them out, so their times are up to a second early.
    /// The stars tell them from other frames nearby.
    fn make_whole_seconds_exact(&mut self, sky: &Sky) {
        const ROUNDS: usize = 3;
        const AWAY: [usize; 5] = [1, 2, 4, 8, 16];
        let by_clock = self.turned.clone();
        let span_of = self.span_of_each();
        for _ in 0..ROUNDS {
            let exact = |frame: usize| {
                if !self.known[frame].is_in_whole_seconds() {
                    return self.turned[frame];
                }
                let before = AWAY.iter().filter_map(|&away| frame.checked_sub(away));
                let after = AWAY.iter().map(|&away| frame + away);
                let others = before.chain(after.filter(|&other| other < self.frames.len()));
                let others = others.filter(|&other| span_of[other] == span_of[frame]);
                let said: Vec<_> = others
                    .filter_map(|other| {
                        let turn = self.turned[frame] - self.turned[other];
                        Some(self.turned[frame] + self.correction(sky, [other, frame], turn)?)
                    })
                    .collect();
                if said.is_empty() {
                    return self.turned[frame];
                }
                let average = said.iter().sum::<f64>() / said.len() as f64;
                let second = RADIANS_PER_SECOND;
                average.clamp(by_clock[frame] - second, by_clock[frame] + second)
            };
            self.turned = (0..self.frames.len()).into_par_iter().map(exact).collect();
        }
    }

    /// Finds by how much further the sky had turned by all of some frames than it says now, so that the stars of
    /// the frames on one side end up where those on the other side have some. `range` is where to look. `None` if
    /// nothing fits.
    fn search(&self, sky: &Sky, sides: &[Vec<usize>; 2], range: [f64; 2]) -> Option<f64> {
        let [before, after] = sides;
        let stars: Vec<_> = before
            .iter()
            .map(|&frame| (frame, self.directions(sky, frame)))
            .collect();
        let fit_of = |missing: f64| {
            let fits = stars.iter().flat_map(|(first, stars)| {
                after.iter().map(move |&second| {
                    let turn = self.turned[second] - self.turned[*first] + missing;
                    let counts = |from, to| self.is_no_lamp([*first, second], from, to);
                    self.fit(sky, stars, second, turn, counts).fitting
                })
            });
            fits.max()
        };
        // A star far from the poles moves by about the focal length when the sky turns by 1.
        let step = FITS / sky.lens.focal_length;
        let steps = ((range[1] - range[0]).clamp(0.0, TAU) / step).ceil() as usize;
        let tried: Vec<_> = (0..=steps)
            .into_par_iter()
            .map(|number| {
                let missing = (range[0] + number as f64 * step).min(range[1]);
                (fit_of(missing), missing)
            })
            .collect();
        let (_, missing) = tried.into_iter().max_by_key(|(fitting, _)| *fitting)?;
        self.settle(sky, sides, missing)
    }

    /// The directions of the brightest stars that a frame shows, each with its place.
    fn directions(&self, sky: &Sky, frame: usize) -> Vec<([f64; 2], Direction)> {
        let stars = self.seen[frame].stars.places.iter().take(FOLLOWED);
        stars
            .filter_map(|&star| Some((star, sky.lens.direction(star)?)))
            .collect()
    }

    /// Whether a star that goes from one place to another between two frames can't be a lamp.
    fn is_no_lamp(&self, [first, second]: [usize; 2], from: [f64; 2], to: [f64; 2]) -> bool {
        self.seen[first].are_sure && self.seen[second].are_sure || distance(from, to) > FITS
    }

    /// Counts how many of some stars are in a frame after the sky turned.
    fn fit(
        &self,
        sky: &Sky,
        stars: &[([f64; 2], Direction)],
        frame: usize,
        turn: f64,
        counts: impl Fn([f64; 2], [f64; 2]) -> bool,
    ) -> Fit {
        let there = &self.seen[frame].stars;
        let mut fit = Fit { fitting: 0, all: 0 };
        for &(from, star) in stars {
            let Some(place) = sky.lens.place(turned(star, sky.axis, turn)) else {
                continue;
            };
            let is_inside = (0..2).all(|i| (0.0..self.size[i]).contains(&place[i]));
            if is_inside && counts(from, place) {
                fit.all += 1;
                fit.fitting += usize::from(there.nearest(place, FITS).is_some());
            }
        }
        fit
    }

    /// Makes such a missing turn exact. `None` if the stars don't fit it.
    fn settle(&self, sky: &Sky, sides: &[Vec<usize>; 2], mut missing: f64) -> Option<f64> {
        /// Of stars that are there by chance, half are further away than 2.1 pixels.
        const TYPICAL: f64 = 1.2;
        let both = pairs_across(sides);
        let turn = |[first, second]: [usize; 2], missing: f64| {
            self.turned[second] - self.turned[first] + missing
        };
        for _ in 0..3 {
            let corrections = both
                .iter()
                .filter_map(|&frames| self.correction(sky, frames, turn(frames, missing)));
            missing += median(corrections)?;
        }
        // The camera may have been moved. Then no turn fits.
        let fits = both.iter().any(|&[first, second]| {
            let (frames, turn) = ([first, second], turn([first, second], missing));
            let shared = self.shared(sky, frames, turn, FITS);
            let typical = median(shared.map(|pair| distance(pair.expected, pair.to)));
            typical.is_some_and(|typical| typical < TYPICAL) && self.is_shared(sky, frames, turn)
        });
        fits.then_some(missing)
    }

    /// How far the stars that some frames share typically are from where they should be, by what happened between
    /// them. `None` if they share none.
    fn off(&self, sky: &Sky, sides: &[Vec<usize>; 2], by_clock: f64, by_stars: f64) -> Option<Off> {
        const REACH: f64 = 6.0;
        let (mut off_by_stars, mut places) = (Vec::new(), Vec::new());
        let from_middle = |place: [f64; 2]| [0, 1].map(|i| place[i] - sky.lens.centre[i]);
        for frames in pairs_across(sides) {
            let turn = self.turned[frames[1]] - self.turned[frames[0]];
            for pair in self.shared(sky, frames, turn + by_stars, REACH) {
                off_by_stars.push(distance(pair.expected, pair.to));
                // Far outside the picture, a lens may show nothing any more.
                if let Some(place) = sky.moved(pair.from, turn + by_clock) {
                    places.push([pair.to, place].map(from_middle));
                }
            }
        }
        let rolls = places.iter().map(|[to, place]| {
            let roll = to[1].atan2(to[0]) - place[1].atan2(place[0]);
            (roll + PI).rem_euclid(TAU) - PI
        });
        let (sin, cos) = median(rolls).unwrap_or(0.0).sin_cos();
        let if_rolled = places
            .iter()
            .map(|&[to, [x, y]]| distance(to, [x * cos - y * sin, x * sin + y * cos]));
        let by_clock = places.iter().map(|&[to, place]| distance(to, place));
        Some(Off {
            by_stars: median(off_by_stars.into_iter())?,
            by_clock: median(by_clock).unwrap_or(f64::INFINITY),
            if_rolled: median(if_rolled).unwrap_or(f64::INFINITY),
        })
    }

    /// The stars that two frames show, within `reach` of where the model puts them if the sky turned by `turn`.
    fn shared(
        &self,
        sky: &Sky,
        [first, second]: [usize; 2],
        turn: f64,
        reach: f64,
    ) -> impl Iterator<Item = Pair> {
        let [stars, there] = [first, second].map(|frame| &self.seen[frame].stars);
        stars
            .seen_again(sky, there, turn, FOLLOWED, reach)
            .filter(move |pair| self.is_no_lamp([first, second], pair.from, pair.expected))
    }

    /// How much further than by `turn` the sky really turned between two frames, by where their stars are.
    /// `None` if too few of them are in both.
    fn correction(&self, sky: &Sky, frames: [usize; 2], turn: f64) -> Option<f64> {
        const REACH: f64 = 6.0;
        const SMALL: f64 = 1e-5;
        let mut said: Vec<_> = self
            .shared(sky, frames, turn, REACH)
            .filter_map(|pair| {
                let next = sky.moved(pair.from, turn + SMALL)?;
                let speed = [0, 1].map(|i| (next[i] - pair.expected[i]) / SMALL);
                let squared = speed[0].powi(2) + speed[1].powi(2);
                let along = (0..2).map(|i| (pair.to[i] - pair.expected[i]) * speed[i]);
                Some((along.sum::<f64>() / squared, squared))
            })
            .collect();
        if said.len() < FEWEST_STARS {
            return None;
        }
        // The one in the middle, where a star counts more the faster it moves.
        said.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        let half = said.iter().map(|(_, weight)| weight).sum::<f64>() / 2.0;
        let mut sum = 0.0;
        let middle = said.iter().find(|(_, weight)| {
            sum += weight;
            sum >= half
        });
        middle.map(|&(correction, _)| correction)
    }

    /// How far the brighter stars of all frames typically are from where the model puts them from the frame
    /// before. `None` if there are none.
    fn typical_error(&self, sky: &Sky) -> Option<f64> {
        let steps = (1..self.frames.len()).into_par_iter();
        let errors: Vec<_> = steps
            .flat_map_iter(|frame| self.stars_close_to(sky, [frame - 1, frame]))
            .map(|pair| distance(pair.expected, pair.to))
            .collect();
        median(errors.into_iter())
    }

    /// Whether at least two frames show enough stars that move as the model says.
    fn is_shown_by_stars(&self, sky: &Sky) -> bool {
        let last = self.frames.len() - 1;
        let stars_in = |frames: [usize; 2]| {
            let pairs = self.stars_close_to(sky, frames).into_iter();
            // A lit foreground stands still, and so does almost everything in the picture of a far too wide lens.
            let moving = pairs.filter(|pair| distance(pair.from, pair.expected) > HARDLY);
            let errors: Vec<_> = moving
                .map(|pair| distance(pair.expected, pair.to))
                .collect();
            // Some spots are there by chance, as often in one place as in another. So a third as many of them are
            // in the inner half of the reach as in the ring around it, which has three times its area.
            let near = errors.iter().filter(|error| **error < CLOSE / 2.0).count();
            near.saturating_sub((errors.len() - near).div_ceil(3))
        };
        // Clouds leave the most stars in neighbouring frames, if they move far enough from one to the next.
        let span_of = self.span_of_each();
        let away = self.frames_to_move(sky);
        let both = (0..last).into_par_iter().flat_map_iter(|first| {
            let go_together = |second: &usize| span_of[*second] == span_of[first];
            let far = (first + 1..=last.min(first + away)).rfind(go_together);
            let second = far.into_iter().chain([first + 1]);
            second.map(move |second| [first, second])
        });
        both.map(stars_in).max() >= Some(FEWEST_STARS)
    }

    /// The brighter stars of a frame that have a spot close to where the model puts them in another one.
    fn stars_close_to(&self, sky: &Sky, [first, second]: [usize; 2]) -> Vec<Pair> {
        let angle = self.turned[second] - self.turned[first];
        let there = &self.frames[second];
        let pairs = self.frames[first].seen_again(sky, there, angle, FOLLOWED, CLOSE);
        pairs.collect()
    }

    /// Bright stars that are in the next frame too, where the model puts them. Their paths together go through
    /// most parts of the picture, but only a few parts have more than one.
    fn bright_stars(&self, model: &SkyModel, sky: &Sky) -> Vec<BrightStar> {
        const PARTS: f64 = 30.0; // along the longer side
        const REACH: f64 = 2.0;
        let size = self.size[0].max(self.size[1]) / PARTS;
        let [across, down] = self.size.map(|side| (side / size).ceil() as usize);
        let part = |place: [f64; 2]| {
            let [column, row] = place.map(|place| (place / size).floor());
            let is_inside =
                (0.0..across as f64).contains(&column) && (0.0..down as f64).contains(&row);
            is_inside.then(|| row as usize * across + column as usize)
        };
        let mut taken = vec![false; across * down];
        let mut found = Vec::new();
        let last = self.frames.len() - 2;
        // Some stars only come up later, and clouds may hide a part of the sky for a while.
        for frame in [last / 2, 0, last, last / 4, 3 * last / 4] {
            let turn = self.turned[frame + 1] - self.turned[frame];
            for &place in &self.frames[frame].places {
                let is_there = |next| self.frames[frame + 1].nearest(next, REACH).is_some();
                let is_free = part(place).is_some_and(|part| !taken[part]);
                if is_free && sky.moved(place, turn).is_some_and(is_there) {
                    let star = BrightStar {
                        place,
                        turned_degrees: self.turned[frame].to_degrees(),
                    };
                    for place in model.path(&star).into_iter().flatten() {
                        if let Some(part) = part(place) {
                            taken[part] = true;
                        }
                    }
                    found.push(star);
                }
            }
        }
        found
    }
}

/// The frames whose times go together if nobody changed the clock without leaving a trace.
fn frames_of_each_clock(known: &[Known]) -> Vec<Vec<usize>> {
    let mut frames: Vec<Vec<usize>> = Vec::new();
    for (frame, known) in known.iter().enumerate() {
        if let Some(clock) = known.clock() {
            frames.resize(frames.len().max(clock + 1), Vec::new());
            frames[clock].push(frame);
        }
    }
    frames
}

/// How many stars of one frame are in another one, and how many could be.
struct Fit {
    fitting: usize,
    all: usize,
}

impl Fit {
    fn is_good(&self) -> bool {
        /// Clouds can hide most of them, but by chance, hardly one in 25 fits.
        const ONE_IN: usize = 4;
        self.fitting * ONE_IN > self.all
    }
}

/// How far stars typically are from where they should be, in pixels.
struct Off {
    /// If the time is right that suits them best.
    by_stars: f64,
    /// If the clock is right.
    by_clock: f64,
    /// If the clock is right and the camera rolled around the middle of what the lens shows.
    if_rolled: f64,
}

/// Each frame on one side of a step with each on the other side.
fn pairs_across([before, after]: &[Vec<usize>; 2]) -> Vec<[usize; 2]> {
    let with_all = |&first: &usize| after.iter().map(move |&second| [first, second]);
    before.iter().flat_map(with_all).collect()
}

/// A star in two frames.
struct Pair {
    from: [f64; 2],
    /// Where the model put it in the second one when it was looked for.
    expected: [f64; 2],
    to: [f64; 2],
}

impl Motion {
    /// Fits an even speed to the places on the way.
    fn along(way: &[[f64; 2]], turned: &[f64]) -> Self {
        let count = way.len() as f64;
        let when = turned.iter().sum::<f64>() / count;
        let place = [0, 1].map(|i| way.iter().map(|place| place[i]).sum::<f64>() / count);
        let spread: f64 = turned.iter().map(|turned| (turned - when).powi(2)).sum();
        let speed = [0, 1].map(|i| {
            let steps = way.iter().zip(turned);
            steps
                .map(|(at, turned)| (at[i] - place[i]) * (turned - when))
                .sum::<f64>()
                / spread
        });
        Self { place, speed }
    }
}

/// Where a star will be next, from so many of its last places: straight on from two of them, and on a curve from
/// three.
fn go_on(way: &[[f64; 2]], turned: &[f64], places: usize) -> [f64; 2] {
    let next = turned[way.len()];
    let first = way.len().saturating_sub(places);
    let (places, turned) = (&way[first..], &turned[first..way.len()]);
    // Lagrange's formula for the curve through all of them.
    let share = |place: usize| {
        let others = (0..places.len()).filter(|&other| other != place);
        others
            .map(|other| (next - turned[other]) / (turned[place] - turned[other]))
            .product::<f64>()
    };
    [0, 1].map(|i| {
        (0..places.len())
            .map(|place| share(place) * places[place][i])
            .sum()
    })
}

/// Leaves out what is at the same place in frames some minutes before or after: lamps and hot pixels. A few stars
/// right next to the pole go too.
pub(crate) fn without_those_that_stand_still(stars: &[&[Star]], usual_turn: f64) -> Vec<Stars> {
    const REACH: f64 = 1.0;
    /// In five minutes, the sky turns this far.
    const TURN: f64 = 1.25 / 180.0 * PI;
    let all: Vec<_> = stars
        .par_iter()
        .map(|stars| Stars::new(stars.iter().copied()))
        .collect();
    let last = stars.len() - 1;
    let near = ((TURN / usual_turn).ceil() as usize).max(5);
    let [near, far] = [near, near.saturating_mul(8) / 5].map(|away| away.min(last / 2).max(1));
    (0..stars.len())
        .into_par_iter()
        .map(|frame| {
            let before = [near, far].map(|away| frame.checked_sub(away));
            let after = [near, far].map(|away| Some(frame + away).filter(|&other| other <= last));
            let others: Vec<_> = before.into_iter().chain(after).flatten().collect();
            let stands_still = |star: &Star| {
                let is_there = |&&other: &&usize| all[other].nearest(star.place, REACH).is_some();
                others.iter().filter(is_there).count() >= 2
            };
            Stars::new(
                stars[frame]
                    .iter()
                    .copied()
                    .filter(|star| !stands_still(star)),
            )
        })
        .collect()
}

/// For a given lens, finds the axis the sky has to turn around so that stars move the way they do. Also returns
/// how badly it fits.
///
/// How fast a star moves is proportional to the sky's turning, taken as an arrow along the axis. So this needs
/// no search: three equations give the arrow. Its length has to be 1, because the turning is known.
fn axis_for(lens: Lens, motions: &[Motion], turn: f64) -> Option<(Sky, f64)> {
    const SMALL: f64 = 1e-5;
    const TRIES: usize = 24;
    // How each star moves if the sky turns around each of the three directions.
    let moves = |motion: &Motion| {
        let star = lens.direction(motion.place)?;
        let mut moves = [[0.0; 3]; 2];
        for (i, axis) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .enumerate()
        {
            let place = |angle| lens.place(turned(star, axis, angle));
            let (before, after) = (place(-SMALL)?, place(SMALL)?);
            for side in 0..2 {
                moves[side][i] = (after[side] - before[side]) / (2.0 * SMALL);
            }
        }
        Some((moves, motion.speed))
    };
    let stars: Vec<_> = motions.iter().filter_map(moves).collect();
    if stars.len() < motions.len() {
        return None; // the lens is wrong if it can't show a star that is in the picture
    }
    let error = |arrow: &[f64], (moves, speed): &([[f64; 3]; 2], [f64; 2])| {
        let miss = |side: usize| {
            let moved: f64 = moves[side].iter().zip(arrow).map(|(a, b)| a * b).sum();
            moved - speed[side]
        };
        miss(0).hypot(miss(1))
    };
    let best_for = |some: &mut dyn Iterator<Item = &([[f64; 3]; 2], [f64; 2])>| {
        let (mut squares, mut results) = (vec![vec![0.0; 3]; 3], vec![0.0; 3]);
        for (moves, speed) in some {
            for (moves, speed) in moves.iter().zip(speed) {
                for i in 0..3 {
                    (0..3).for_each(|j| squares[i][j] += moves[i] * moves[j]);
                    results[i] += moves[i] * speed;
                }
            }
        }
        solve(squares, results)
    };
    let typical = |arrow: &[f64]| median(stars.iter().map(|star| error(arrow, star)));

    // Some motions are wrong, so try a few stars at a time and keep what suits most of the others.
    let tried = (0..TRIES).filter_map(|number| {
        let mut some = (0..3).map(|place| &stars[(number * 7919 + place * 104_729) % stars.len()]);
        let arrow = best_for(&mut some)?;
        Some((typical(&arrow)?, arrow))
    });
    let (mut typical_error, mut arrow) = tried.min_by(|(a, _), (b, _)| a.total_cmp(b))?;
    for _ in 0..5 {
        let mut good = stars
            .iter()
            .filter(|star| error(&arrow, star) <= 3.0 * typical_error);
        arrow = best_for(&mut good)?;
        typical_error = typical(&arrow)?;
    }
    let axis = unit([arrow[0], arrow[1], arrow[2]])?;
    let length = arrow.iter().map(|part| part * part).sum::<f64>().sqrt();
    let speed = median(
        motions
            .iter()
            .map(|motion| motion.speed[0].hypot(motion.speed[1])),
    )?;
    let misses = (typical_error * turn).hypot(speed * turn * length.ln());
    Some((Sky { lens, axis }, misses))
}

/// Describes models near a first one by a few numbers. The axis (two) and the focal length are 0 for the first
/// one. The lens's centre (two) and its distortion (two) are 0 for a perfect lens, and 1 for one that is as far
/// from it as lenses normally are.
struct Shape {
    first: Sky,
    aside: [Direction; 2],
    size: [f64; 2],
}

impl Shape {
    /// As shares of half the picture's diagonal.
    const USUAL_CENTRE: f64 = 0.005;
    const USUAL_DISTORTION: f64 = 0.05;

    fn new(first: Sky, size: [f64; 2]) -> Self {
        let axis = first.axis;
        let flattest = (0..3).min_by(|&a, &b| axis[a].abs().total_cmp(&axis[b].abs()));
        let mut other = [0.0; 3];
        other[flattest.expect("there are three")] = 1.0;
        let one = unit(cross(axis, other)).expect("they aren't parallel");
        Self {
            first,
            aside: [one, cross(axis, one)],
            size,
        }
    }

    /// The numbers of the first model.
    fn numbers(&self) -> [f64; 7] {
        let lens = &self.first.lens;
        let half_diagonal = self.size[0].hypot(self.size[1]) / 2.0;
        let aside = [0, 1].map(|i| {
            (lens.centre[i] - (self.size[i] - 1.0) / 2.0) / (Self::USUAL_CENTRE * half_diagonal)
        });
        let [bent, more_bent] = lens.distortion.map(|part| part / Self::USUAL_DISTORTION);
        [0.0, 0.0, 0.0, aside[0], aside[1], bent, more_bent]
    }

    fn sky(&self, numbers: &[f64]) -> Sky {
        let number = |place: usize| numbers.get(place).copied().unwrap_or(0.0);
        let axis = [0, 1, 2].map(|i| {
            self.first.axis[i] + number(0) * self.aside[0][i] + number(1) * self.aside[1][i]
        });
        let half_diagonal = self.size[0].hypot(self.size[1]) / 2.0;
        let middle = self.size.map(|size| (size - 1.0) / 2.0);
        let lens = Lens::new(
            self.first.lens.projection,
            self.first.lens.focal_length * number(2).exp(),
            [0, 1].map(|i| middle[i] + number(3 + i) * Self::USUAL_CENTRE * half_diagonal),
            [0, 1].map(|i| number(5 + i) * Self::USUAL_DISTORTION),
            self.size,
        );
        let axis = unit(axis).unwrap_or(self.first.axis);
        Sky { lens, axis }
    }
}

/// How far two places are apart.
pub(crate) fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The value in the middle. `None` if there are none.
pub(crate) fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<_> = values.collect();
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f64::total_cmp).1)
}
