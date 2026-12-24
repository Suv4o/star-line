//! The sky model: how the sky turned during a sequence and what the lens did with it, found from nothing but the
//! stars in the frames and the times between them.
//!
//! 1. Spots that stay in place are lamps and hot pixels, and are left out.
//! 2. Stars are followed through a few frames in a row. For a given lens, how fast they move depends on the
//!    sky's axis in the simplest way there is, so all kinds of lenses and focal lengths are tried in no time.
//! 3. That first guess says where each star has to be some minutes later. Stars that are found there make it
//!    more exact, so that it holds for longer, until it holds for the whole night.
//! 4. Where the camera's clock doesn't tell how much time passed, the stars do: the sky is turned until they fit.
//!
//! Clouds, dusk and lit frames only cost stars: what isn't where the sky would take it doesn't count.

use std::f64::consts::{PI, TAU};

use rayon::prelude::*;
use serde::Serialize;

use crate::least_squares::{minimise, solve};
use crate::lens::{Direction, Lens, Projection, cross, turned, unit};
use crate::paths::BrightStar;
use crate::stars::Star;
use crate::steps::{Known, Moments};

/// How fast the sky turns: once in a sidereal day.
const RADIANS_PER_SECOND: f64 = TAU / 86_164.090_5;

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
    /// the middle of the first one. If neither the clock nor the stars tell, the usual step is assumed.
    pub turned_degrees: Vec<f64>,
    pub lens: Lens,
    /// How far a star typically is from where the model puts it from the frame before, in pixels.
    pub typical_error: f64,
    /// Bright stars from all over the picture that are where the model says.
    #[serde(skip)]
    pub(crate) bright_stars: Vec<BrightStar>,
}

/// Why there is no sky model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoSkyModel {
    /// It takes at least three frames to see how the stars move.
    TooFewFrames,
    /// Hardly any photos say when they were taken, so nobody knows how far the sky turned between them.
    NoCaptureTimes,
    /// There are too few stars that turn together.
    TooFewStars,
}

const FEWEST_FRAMES: usize = 3;

/// How many different stars it takes. With 6 of them, others can be several pixels from where the model puts them
/// by the end of a night. With 12, it is less than 0.1.
const FEWEST_STARS: usize = 10;

/// How many stars of a frame are followed at first, and how many when the model is made more exact.
const FOLLOWED: usize = 300;
const COMPARED: usize = 700;

/// Finds the model for the stars of all frames, in the order they were taken. `size` is the picture's.
pub(crate) fn find(
    stars: &[Vec<Star>],
    moments: &Moments,
    size: [f64; 2],
) -> Result<SkyModel, NoSkyModel> {
    if stars.len() < FEWEST_FRAMES {
        return Err(NoSkyModel::TooFewFrames);
    }
    let mut evidence = Evidence::new(stars, moments, size).ok_or(NoSkyModel::NoCaptureTimes)?;
    let guesses = evidence.first_guesses().ok_or(NoSkyModel::TooFewStars)?;
    let mut best: Option<(Sky, f64)> = None;
    for guess in guesses {
        let Some((sky, error)) = evidence.refine(guess) else {
            continue;
        };
        // One that isn't clearly better than an ordinary lens is an ordinary lens.
        if best.as_ref().is_none_or(|(_, least)| error < 0.97 * least) {
            best = Some((sky, error));
        }
    }
    let (sky, _) = best.ok_or(NoSkyModel::TooFewStars)?;
    evidence.set_the_clock_by_the_stars(&sky);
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
            .map(|turned| turned.to_degrees())
            .collect(),
        lens: sky.lens,
        typical_error,
        bright_stars: Vec::new(),
    };
    model.bright_stars = evidence.bright_stars(&model, &sky);
    Ok(model)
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
struct Stars {
    places: Vec<[f64; 2]>,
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

    fn nearest(&self, place: [f64; 2], reach: f64) -> Option<(usize, f64)> {
        self.near(place, reach)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
    }
}

/// What the model is made from: the stars in the frames, and the times between them.
struct Evidence {
    frames: Vec<Stars>,
    /// How far the sky had turned by the middle of each frame, in radians.
    turned: Vec<f64>,
    known: Vec<Known>,
    /// The frames whose times go together, for each time the clock was changed.
    by_clock: Vec<Vec<usize>>,
    /// How far it turns from one frame to the next, usually.
    usual_turn: f64,
    size: [f64; 2],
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
    fn new(stars: &[Vec<Star>], moments: &Moments, size: [f64; 2]) -> Option<Self> {
        let turned: Vec<_> = (moments.seconds.iter().map(|s| s * RADIANS_PER_SECOND)).collect();
        let mut by_clock: Vec<Vec<usize>> = Vec::new();
        for (frame, known) in moments.known.iter().enumerate() {
            if let Some(clock) = known.clock() {
                by_clock.resize(by_clock.len().max(clock + 1), Vec::new());
                by_clock[clock].push(frame);
            }
        }
        if by_clock.iter().all(|frames| frames.len() < FEWEST_FRAMES) {
            return None;
        }
        let steps = by_clock.iter().flat_map(|frames| frames.windows(2));
        Some(Self {
            frames: without_those_that_stand_still(stars),
            usual_turn: median(steps.map(|pair| turned[pair[1]] - turned[pair[0]]))?,
            turned,
            known: moments.known.clone(),
            by_clock,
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
                    let expected = go_on(&way, &turned);
                    let Some((next, _)) = stars.nearest(expected, TOLERANCE) else {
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

    /// Finds the axis and the focal length for each kind of lens that could fit, from how fast stars move.
    fn first_guesses(&self) -> Option<Vec<Sky>> {
        const MOST_MOTIONS: usize = 1500;
        const FOCAL_LENGTHS: i32 = 50;
        let frames = self.by_clock.iter().map(Vec::len).max()?.min(5);
        let turn = self.usual_turn * (frames - 1) as f64;
        let windows = (self.by_clock.iter()).flat_map(|times| times.windows(frames));
        let windows: Vec<_> = windows
            .filter(|window| {
                let mut steps = window.windows(2);
                let turned = self.turned[window[frames - 1]] - self.turned[window[0]];
                // Without fractions of a second, two short exposures can have the same time.
                steps.all(|step| self.turned[step[1]] > self.turned[step[0]]) && turned < 1.4 * turn
            })
            .collect();
        let mut motions: Vec<_> = windows
            .par_iter()
            .flat_map_iter(|window| self.motions(window))
            // What hardly moves is no star, or too close to the pole to say much.
            .filter(|motion| motion.speed[0].hypot(motion.speed[1]) * turn > 2.0)
            .collect();
        if motions.len() < FEWEST_STARS {
            return None;
        }
        // Take them evenly from the whole night.
        let every = motions.len().div_ceil(MOST_MOTIONS);
        motions = motions.into_iter().step_by(every).collect();

        let tried = Projection::ALL.map(|projection| {
            // From a fisheye that shows the whole sky to a very long lens.
            let guesses = (0..FOCAL_LENGTHS).into_par_iter().filter_map(|step| {
                let share = 0.25 * 60_f64.powf(f64::from(step) / f64::from(FOCAL_LENGTHS - 1));
                let focal_length = share * self.size[0].max(self.size[1]);
                let lens = Lens::new(projection, focal_length, self.middle(), [0.0; 2], self.size);
                axis_for(lens, &motions, turn)
            });
            let guesses: Vec<_> = guesses.collect();
            let best = guesses.into_iter().min_by(|(_, a), (_, b)| a.total_cmp(b));
            best.map(|(sky, _)| self.polish(sky, &motions, turn))
        });
        let tried: Vec<_> = tried.into_iter().flatten().collect();
        let least = tried
            .iter()
            .map(|(_, error)| *error)
            .fold(f64::INFINITY, f64::min);
        let could_fit = |error: f64| error < 1.5 * least + 0.1;
        let guesses = tried.into_iter().filter(|(_, error)| could_fit(*error));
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

    /// Makes the model more exact over longer and longer turns, up to the whole night. Also returns its typical
    /// error over all of them. `None` if too few stars are where it puts them.
    fn refine(&self, guess: Sky) -> Option<(Sky, f64)> {
        /// How long the turns are, in seconds and at least in frames, and how many numbers may change: the axis
        /// and the focal length, then the lens's centre, then its distortion.
        const ROUNDS: [(f64, f64, usize); 6] = [
            (200.0, 2.2, 3),
            (600.0, 4.2, 5),
            (1800.0, 8.2, 7),
            (5400.0, 20.2, 7),
            (f64::INFINITY, f64::INFINITY, 7),
            (f64::INFINITY, f64::INFINITY, 7),
        ];
        const MOST_PAIRS: usize = 12_000;
        /// How much more exact the positions must become before a number is believed that is as far from the
        /// usual one as lenses normally are, as a share of the picture's longer side: 0.06 pixels of 7360. A
        /// long lens hardly shows where its centre is, and would otherwise end up far outside the picture. A
        /// stereographic one doesn't show it at all: moving its centre and its poles gives the same paths.
        const WORTH: f64 = 8e-6;
        let mut shape = Shape::new(guess, self.size);
        let mut numbers = [0.0; 7];
        let (mut reach, mut error) = (6.0, f64::INFINITY);
        for (seconds, frames, free) in ROUNDS {
            let longest = (seconds * RADIANS_PER_SECOND).max(frames * self.usual_turn);
            let mut pairs = self.pairs(&shape.sky(&numbers), longest, reach);
            if pairs.len() < 3 * FEWEST_STARS {
                return None;
            }
            let every = pairs.len().div_ceil(MOST_PAIRS);
            pairs = pairs.into_iter().step_by(every).collect();

            let misses = |sky: &Sky| -> Vec<[f64; 2]> {
                let miss = |pair: &Pair| match sky.moved(pair.from, pair.angle) {
                    Some(place) => [0, 1].map(|i| place[i] - pair.to[i]),
                    None => [30.0; 2],
                };
                pairs.par_iter().map(miss).collect()
            };
            let with = |changed: &[f64]| {
                let mut all = numbers;
                all[..changed.len()].copy_from_slice(changed);
                all
            };
            let mut changed = numbers[..free].to_vec();
            let steps = [1e-4, 1e-4, 1e-4, 0.05, 0.05, 0.01, 0.01];
            let longer_side = self.size[0].max(self.size[1]);
            let unusual = WORTH * longer_side * (pairs.len() as f64).sqrt();
            let pulls = [0.0, 0.0, 0.0, unusual, unusual, unusual, unusual];
            minimise(
                &mut changed,
                &steps[..free],
                0.5,
                &pulls[..free],
                |changed| misses(&shape.sky(&with(changed))),
            );
            numbers = with(&changed);
            error = median(
                misses(&shape.sky(&numbers))
                    .into_iter()
                    .map(|[x, y]| x.hypot(y)),
            )?;
            reach = (5.0 * error).clamp(2.0, 6.0);
            shape = shape.around(&mut numbers);
        }
        Some((shape.sky(&numbers), error))
    }

    /// Finds stars that are in two frames, where the model says they are. The sky turned by at most `longest`
    /// in between.
    fn pairs(&self, sky: &Sky, longest: f64, reach: f64) -> Vec<Pair> {
        const FRAMES: usize = 24;
        // Frames from the whole night, each with the one after it.
        let last = self.frames.len() - 1;
        let mut chosen: Vec<_> = (0..FRAMES)
            .map(|place| place * last / (FRAMES - 1))
            .flat_map(|frame| [frame, (frame + 1).min(last)])
            .collect();
        chosen.sort_unstable();
        chosen.dedup();
        let both = |(place, &first): (usize, &usize)| {
            let later = chosen[place + 1..].iter();
            later
                .map(move |&second| (first, second))
                .collect::<Vec<_>>()
        };
        let both: Vec<_> = chosen.iter().enumerate().flat_map(both).collect();
        both.into_par_iter()
            .filter(|&(first, second)| {
                let clock = self.known[first].clock();
                clock.is_some() && clock == self.known[second].clock()
            })
            .map(|(first, second)| (first, second, self.turned[second] - self.turned[first]))
            .filter(|(_, _, angle)| angle.abs() <= longest)
            .flat_map_iter(|(first, second, angle)| {
                self.seen_again(sky, [first, second], angle, COMPARED, reach)
            })
            // What hardly moves could be anything.
            .filter(|pair| distance(pair.from, pair.expected) > 2.0)
            .collect()
    }

    /// Takes the brightest stars of the first of two frames, and finds those that are in the second one within
    /// `reach` of where the model puts them. The sky turned by `angle` in between.
    fn seen_again(
        &self,
        sky: &Sky,
        [first, second]: [usize; 2],
        angle: f64,
        most: usize,
        reach: f64,
    ) -> impl Iterator<Item = Pair> {
        let (stars, there) = (&self.frames[first].places, &self.frames[second]);
        stars.iter().take(most).filter_map(move |&from| {
            let expected = sky.moved(from, angle)?;
            let (star, _) = there.nearest(expected, reach)?;
            Some(Pair {
                from,
                expected,
                to: there.places[star],
                angle,
            })
        })
    }

    /// Finds out how far the sky had turned by each frame whose time the clock doesn't tell, or not exactly.
    fn set_the_clock_by_the_stars(&mut self, sky: &Sky) {
        /// How many frames on each side are compared with the ones to place.
        const SIDE: usize = 2;
        // First the frames after each change of the clock, all by the same angle.
        let mut placed: Vec<usize> = Vec::new();
        for frames in self.by_clock.clone() {
            if let (Some(&last), Some(&first)) = (placed.last(), frames.first()) {
                let before = &placed[placed.len().saturating_sub(SIDE)..];
                let after = &frames[..frames.len().min(SIDE)];
                let range = [self.turned[last] - self.turned[first], TAU];
                let missing = self.search(sky, before, after, range);
                let missing = missing.unwrap_or(0.0);
                for &frame in &frames {
                    self.turned[frame] += missing;
                }
            }
            placed.extend(frames);
        }
        // Then those without any time, each between its neighbours.
        for frame in 0..self.frames.len() {
            if self.known[frame] != Known::No {
                continue;
            }
            let next = placed.partition_point(|&other| other < frame);
            let near = &placed[next.saturating_sub(SIDE)..(next + SIDE).min(placed.len())];
            let now = self.turned[frame];
            let earliest = next
                .checked_sub(1)
                .map(|before| self.turned[placed[before]]);
            let latest = placed.get(next).map(|&after| self.turned[after]);
            let range = [
                earliest.map_or(-TAU, |earliest| earliest - now),
                latest.map_or(TAU, |latest| latest - now),
            ];
            let missing = self.search(sky, near, &[frame], range).unwrap_or(0.0);
            self.turned[frame] += missing;
            placed.insert(next, frame);
        }
        self.make_whole_seconds_exact(sky);
        let first = self.turned[0];
        self.turned.iter_mut().for_each(|turned| *turned -= first);
    }

    /// Cameras that don't write fractions of a second leave them out, so their times are up to a second early.
    /// The stars tell them from other frames nearby.
    fn make_whole_seconds_exact(&mut self, sky: &Sky) {
        const ROUNDS: usize = 3;
        const AWAY: [usize; 5] = [1, 2, 4, 8, 16];
        let by_clock = self.turned.clone();
        for _ in 0..ROUNDS {
            let exact = |frame: usize| {
                if !self.known[frame].is_in_whole_seconds() {
                    return self.turned[frame];
                }
                let before = AWAY.iter().filter_map(|&away| frame.checked_sub(away));
                let after = AWAY.iter().map(|&away| frame + away);
                let others = before.chain(after.filter(|&other| other < self.frames.len()));
                let said: Vec<_> = others
                    .filter_map(|other| {
                        let turn = self.turned[frame] - self.turned[other];
                        Some(self.turned[frame] + self.correction(sky, other, frame, turn)?)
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

    /// Finds by how much further the sky had turned by all of some `frames` than it says now, so that the stars of
    /// frames that are `placed` already end up where stars are. `range` is where to look. `None` if nothing fits.
    fn search(
        &self,
        sky: &Sky,
        placed: &[usize],
        frames: &[usize],
        range: [f64; 2],
    ) -> Option<f64> {
        /// How close to a star is close enough, in pixels.
        const REACH: f64 = 3.0;
        let both: Vec<_> = (placed.iter())
            .flat_map(|&first| frames.iter().map(move |&second| (first, second)))
            .collect();
        // How many stars fit, less those that would do so by chance, and how sure that is.
        let area = self.size[0] * self.size[1];
        let fit_of = |missing: f64| {
            let fits = both.iter().map(|&(first, second)| {
                let turn = self.turned[second] - self.turned[first] + missing;
                let there = &self.frames[second];
                let stars = self.frames[first].places.iter().take(FOLLOWED);
                let (mut fitting, mut all) = (0.0, 0.0);
                for place in stars.filter_map(|&star| sky.moved(star, turn)) {
                    let is_inside = (0..2).all(|i| (0.0..self.size[i]).contains(&place[i]));
                    all += f64::from(is_inside);
                    fitting += f64::from(is_inside && there.nearest(place, REACH).is_some());
                }
                let chance = all * there.places.len() as f64 * PI * REACH.powi(2) / area;
                fitting - chance - 5.0 * chance.sqrt()
            });
            fits.fold(f64::NEG_INFINITY, f64::max)
        };
        // A star far from the poles moves by about the focal length when the sky turns by 1.
        let step = REACH / sky.lens.focal_length;
        let steps = ((range[1] - range[0]).clamp(0.0, TAU) / step).ceil() as usize;
        let tried: Vec<_> = (0..=steps)
            .into_par_iter()
            .map(|number| {
                let missing = (range[0] + number as f64 * step).min(range[1]);
                (fit_of(missing), missing)
            })
            .collect();
        let best = tried.into_iter().max_by(|(a, _), (b, _)| a.total_cmp(b));
        let (_, mut missing) = best.filter(|(fit, _)| *fit >= FEWEST_STARS as f64)?;
        for _ in 0..3 {
            let corrections = both.iter().filter_map(|&(first, second)| {
                let turn = self.turned[second] - self.turned[first] + missing;
                self.correction(sky, first, second, turn)
            });
            missing += median(corrections)?;
        }
        Some(missing)
    }

    /// How much further than by `turn` the sky really turned between two frames, by where their stars are.
    /// `None` if too few of them are in both.
    fn correction(&self, sky: &Sky, first: usize, second: usize, turn: f64) -> Option<f64> {
        const REACH: f64 = 6.0;
        const SMALL: f64 = 1e-5;
        let mut said: Vec<_> = self
            .seen_again(sky, [first, second], turn, FOLLOWED, REACH)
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
    /// before. `None` if there is no frame with enough of them.
    fn typical_error(&self, sky: &Sky) -> Option<f64> {
        const REACH: f64 = 4.0;
        let errors_in = |frame: usize| -> Vec<f64> {
            let angle = self.turned[frame] - self.turned[frame - 1];
            self.seen_again(sky, [frame - 1, frame], angle, FOLLOWED, REACH)
                .map(|pair| distance(pair.expected, pair.to))
                .collect()
        };
        let errors: Vec<_> = (1..self.frames.len())
            .into_par_iter()
            .map(errors_in)
            .collect();
        // Some spots are there by chance, as often in one place as in another. So a third as many of them are in
        // the inner half of the reach as in the ring around it, which has three times its area.
        let stars_in = |errors: &Vec<f64>| {
            let near = errors.iter().filter(|error| **error < REACH / 2.0).count();
            near.saturating_sub((errors.len() - near).div_ceil(3))
        };
        let most = errors.iter().map(stars_in).max()?;
        (most >= FEWEST_STARS).then(|| median(errors.into_iter().flatten()))?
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

/// A star in two frames.
struct Pair {
    from: [f64; 2],
    /// Where the model put it in the second one when it was looked for.
    expected: [f64; 2],
    to: [f64; 2],
    /// How far the sky turned in between.
    angle: f64,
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

/// Where a star will be next, from its last places: straight on after two of them, and on a curve after more.
fn go_on(way: &[[f64; 2]], turned: &[f64]) -> [f64; 2] {
    let next = turned[way.len()];
    let first = way.len().saturating_sub(3);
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
fn without_those_that_stand_still(stars: &[Vec<Star>]) -> Vec<Stars> {
    const REACH: f64 = 1.0;
    let all: Vec<_> = stars
        .par_iter()
        .map(|stars| Stars::new(stars.iter().copied()))
        .collect();
    let last = stars.len() - 1;
    let [near, far] = [5, 8].map(|away: usize| away.min(last / 2).max(1));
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

/// Describes models near a first one by a few numbers, each of them 0 for the first one: the axis (two), the
/// focal length, the lens's centre (two) and its distortion (two). The last four are 1 for a lens that is as
/// far from a perfect one as lenses normally are.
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

    /// The same models, but counted from the one with these numbers. They change to stay the same model.
    fn around(&self, numbers: &mut [f64; 7]) -> Self {
        let first = self.sky(numbers);
        numbers[..3].fill(0.0);
        Self::new(first, self.size)
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The value in the middle. `None` if there are none.
fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<_> = values.collect();
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f64::total_cmp).1)
}
