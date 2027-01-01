//! Works out how each frame is added to the stack, so that trails are even and the sky is dark:
//!
//! 1. Each frame is multiplied so that all of them are as bright as each other. The trails need something else if
//!    the exposure time was changed: a star that moves draws them as fast as ever.
//! 2. The night sky that the trails lie on is the average of some frames from the darkest and clearest stretch,
//!    if they collected enough light to show it.
//! 3. From every frame, that night sky is taken away with the frame's own glow in place of the usual one. What is
//!    left is the light of the stars, and of whatever else wasn't there all the time.
//!    Beside the land, in windows and in notches, the light of the land hides what the sky does. The closest square
//!    that shows only sky tells it.
//! 4. Of that, the brightest is kept. Where a frame is noisier than the night, as at dusk, only spots that look
//!    like stars count, because its noise would win everywhere else. Deep in the land, in windows and notches, other
//!    light counts too, but less.
//!
//! The foreground is the average of all frames, each only where the land is as dark as in the night.

use libraw::Turn;

use crate::closest_sky::ClosestSky;
use crate::coarse::Coarse;
use crate::exposure::Exposures;
use crate::known_stars::{FrameSpots, KnownStars, Spots};
use crate::photo::Frame;
use crate::picture::turned_size;
use crate::processor::brightness;
use crate::relief::Relief;
use crate::sky_model::median;
use crate::stars::{self, Star, UNSEEN_NOISE};
use crate::{SkyModel, glow};

/// How much of what goes into the stack, for squares of the picture before it is turned upright. For each point,
/// that is `frame` × its light − `glow` − `night` × the night sky, and the share `only_stars` of it counts just
/// where a star may be.
pub(crate) type Share = Coarse<6>;

/// How much of a frame goes into the average for the foreground, for squares of the picture before it is turned upright:
/// how much the frame counts, how many times its light is taken, and how much brighter noise can make a point. Whatever
/// is much brighter than the night, and by more than that, is a light that moves, such as a car's.
pub(crate) type ForegroundShare = Coarse<3>;

/// One square of a [`Share`].
#[derive(Clone, Copy, Debug)]
struct Amounts {
    frame: f32,
    glow: [f32; 3],
    night: f32,
    only_stars: f32,
}

impl Amounts {
    /// In the order that `stacking.wgsl` and `processor.rs` read them.
    fn values(self) -> [f32; 6] {
        let [red, green, blue] = self.glow;
        [self.frame, red, green, blue, self.night, self.only_stars]
    }
}

/// The light of the frame itself, everywhere.
pub(crate) fn plain() -> Share {
    let amounts = Amounts {
        frame: 1.0,
        glow: [0.0; 3],
        night: 0.0,
        only_stars: 0.0,
    };
    Coarse {
        across: 1,
        down: 1,
        size: 1,
        values: vec![amounts.values()],
    }
}

/// Whether only the stars of a frame count anywhere.
pub(crate) fn needs_stars(share: &Share) -> bool {
    (share.values.iter()).any(|[.., only_stars]| *only_stars > 0.0)
}

impl Share {
    /// What is left of a frame's glow. The squares have to be the same.
    pub fn taken_from(&self, glow: &Coarse<3>) -> Coarse<3> {
        glow.map_places(|square, _, _| {
            let [times, red, green, blue, ..] = self.values[square];
            let taken = [red, green, blue];
            std::array::from_fn(|colour| times * glow.values[square][colour] - taken[colour])
        })
    }
}

/// What is kept from looking at a frame for the first time. It takes little memory, because a night has hundreds.
pub(crate) struct Look {
    /// In the upright picture, the brightest first.
    stars: Vec<Star>,
    /// These and all that are fainter.
    spots: Spots,
    noise: Coarse<1>,
    glow: Coarse<3>,
    /// How far the light of a star spreads.
    spread: Option<f64>,
    relief: Relief,
}

impl Look {
    pub fn relief(&self) -> &Relief {
        &self.relief
    }

    /// Puts everything where `place` says that it is after the frame is turned back.
    pub fn move_stars(&mut self, place: impl Fn([f64; 2]) -> [f64; 2]) {
        for star in &mut self.stars {
            star.place = place(star.place);
        }
        self.spots = Spots::new(self.spots.all().map(|(spot, light)| (place(spot), light)));
    }

    /// The stars of a look, or none if there couldn't be any.
    pub fn stars(look: &Option<Self>) -> &[Star] {
        look.as_ref().map_or(&[], |look| &look.stars)
    }

    /// `None` if the frame is too small to show a sky.
    pub fn at(frame: &Frame, turn: Turn) -> Option<Self> {
        /// The squares in which the glow is kept are so many times as large as those in which it is measured.
        const KEPT: usize = 4;
        stars::is_large_enough(frame.size()).then(|| {
            let found = stars::find(frame, turn);
            Self {
                stars: found.stars,
                spots: found.spots,
                noise: found.noise,
                spread: found.spread,
                glow: glow::measure(frame).smaller(KEPT),
                relief: Relief::of(frame),
            }
        })
    }
}

/// Noise is never so many times as strong as usual.
const NO_NOISE: f32 = 20.0;

/// How the frames of a sequence are added to its stack.
pub(crate) struct Balance<'a> {
    model: Option<&'a SkyModel>,
    /// The frames that the night sky is made from, in the order they were taken.
    pub night_frames: Vec<usize>,
    /// What each of them adds to it: how many times its light, and how much of its glow is taken away.
    night_shares: Vec<Coarse<4>>,
    /// The noise in one frame at night.
    night_noise: Coarse<1>,
    /// How far the light of a star spreads to the sides of its way: the sigma of a Gaussian, in pixels.
    pub spread: f64,
    looks: Vec<Look>,
    /// The width and height of the upright picture.
    size: [f64; 2],
    /// How much the light of each frame of the sequence is multiplied by.
    times: Vec<f32>,
    /// How long each was exposed, if the photo says so.
    seconds: Vec<Option<f64>>,
    /// How much its trails are multiplied by then, for squares of the picture. `None` if that is 1 everywhere.
    trails_times: Vec<Option<Coarse<1>>>,
}

impl<'a> Balance<'a> {
    /// `size` is that of the upright picture, and `turn` how a frame is turned to get it.
    pub fn new(
        looks: Vec<Look>,
        exposures: &Exposures,
        model: Option<&'a SkyModel>,
        size: (usize, usize),
        turn: Turn,
    ) -> Self {
        let times: Vec<_> = (exposures.relative.iter())
            .map(|relative| (1.0 / relative) as f32)
            .collect();
        let seconds = exposures.own_seconds();
        let size_of_all = [size.0, size.1].map(|side| side as f64);
        let known_stars =
            model.map(|model| known_stars(model, size_of_all, &looks, &times, &seconds));
        let night_frames = night::frames(&looks, &times, |frame, star| {
            (known_stars.as_ref()).is_none_or(|known_stars| known_stars.is_star(frame, star))
        });
        let chosen = || {
            night_frames
                .iter()
                .map(|&frame| (&looks[frame], times[frame]))
        };
        let night_shares = night::shares(chosen());
        let noises: Vec<_> = chosen()
            .map(|(look, times)| look.noise.map(|[noise]| [noise * times]))
            .collect();
        let spread = median(looks.iter().filter_map(|look| look.spread)).unwrap_or(1.0);
        let trails_times = model.map(|model| {
            let size = turned_size(size, turn); // turning twice gives the frame's own size
            let upright = |place| stars::upright(place, (size.0 as f64, size.1 as f64), turn);
            let trails = MovingStars {
                speeds: glow::squares(size).map_places(|_, x, y| {
                    // What the lens doesn't show has no stars.
                    let speed = model.speed_at(upright([x as f64, y as f64]));
                    [speed.unwrap_or(0.0) as f32]
                }),
                spread,
            };
            (exposures.seconds.iter())
                .map(|seconds| seconds.and_then(|(own, usual)| trails.times(own, usual)))
                .collect()
        });
        Self {
            model,
            size: size_of_all,
            seconds,
            trails_times: trails_times.unwrap_or_else(|| vec![None; looks.len()]),
            night_noise: Coarse::middle_of(&noises),
            spread,
            night_frames,
            night_shares,
            looks,
            times,
        }
    }

    /// What one of `night_frames` adds to the night sky, for the squares of its `glow`.
    pub fn of_night_frame(&self, number: usize, glow: &Coarse<3>) -> Share {
        let share = &self.night_shares[number];
        glow.map_places(|_, x, y| {
            let [frame, red, green, blue] = share.at(x, y);
            let amounts = Amounts {
                frame,
                glow: [red, green, blue],
                night: 0.0,
                only_stars: 0.0,
            };
            amounts.values()
        })
    }

    /// What a frame adds to the trails. `glows` are its own, and `night_glows` those of the night sky.
    /// `closest_sky` is `None` if no star shows where the sky is.
    pub fn of_frame(
        &self,
        frame: usize,
        glows: &Coarse<3>,
        night_glows: &Coarse<3>,
        closest_sky: Option<&ClosestSky>,
    ) -> Share {
        /// In open sky, all of a frame counts if it is at most so many times as noisy as the night.
        const CALM: f32 = 1.2;
        /// Noise that is a smaller part of the night's light than this can't be seen in it.
        const SEEN: f32 = 0.02;
        /// From so many times the noise on, only its stars count in open sky.
        const NOISY: f32 = 1.6;
        /// So many steps from the sky, a square is deep in the land, where the sky only shows in windows and notches.
        /// With fewer, clouds and ships that pass right above the skyline would be in the picture. With more, trails
        /// would end where they get into a notch.
        const DEEP: usize = 4;
        let (times, noise) = (&self.times[frame], &self.looks[frame].noise);
        let change = |square: usize| {
            brightness(glows.values[square]) * times - brightness(night_glows.values[square])
        };
        // A share that goes by the light of one square, so many steps away if it isn't the share's own.
        let with_light_of = |square: usize, of_trails: f32, steps: Option<usize>| {
            let (x, y) = glows.middle(square);
            let night_glow = night_glows.values[square];
            let brighter = times_as_bright(glows.values[square], *times, night_glow);
            let ([noise], [night_noise]) = (noise.at(x, y), self.night_noise.at(x, y));
            // Noise can only be seen if it isn't much weaker than the sky. Photos without any are never noisy.
            let unseen = UNSEEN_NOISE.max(SEEN * brightness(night_glow));
            let noisier = (noise * times + unseen) / (night_noise + unseen);
            // The noise of light grows with its square root.
            let noisier = of_trails * noisier.max(brighter.max(0.0).sqrt());
            let in_open_sky = ((noisier - CALM) / (NOISY - CALM)).clamp(0.0, 1.0);
            // Beside the land, stronger noise than the night's would stay: `finish.rs` measures it in squares that are
            // larger than a window. So the noisier light is, the less it counts, as when measurements are averaged.
            let beside_the_land = 1.0 - 1.0 / noisier.max(1.0).powi(2);
            let only_stars = match steps {
                None => in_open_sky,
                Some(..DEEP) => in_open_sky.max(beside_the_land),
                // Many stars aren't recognised there. If only those counted that are, trails would have gaps.
                Some(DEEP..) => beside_the_land,
            };
            // On land, all details are as many times as bright as their surroundings. In the sky there is nothing but
            // some faint starlight, which was in the night's frames. It is laid below the trails again just once.
            let night = 1.0 + (1.0 - only_stars) * (brighter.clamp(0.0, NOISY * NOISY) - 1.0);
            // Stars are in the sky. Close to the land, squares are half land, and some of a bright dusk would be left
            // around the stars there. The sky is what changed the most since the night: snow or a lit house can be
            // brighter, but they always are.
            let of_sky = (glows.around_an_edge(square, brightness))
                .max_by(|a, b| change(*a).total_cmp(&change(*b)))
                .unwrap_or(square);
            let taken = |square: usize, colour: usize| {
                glows.values[square][colour] * times - night * night_glows.values[square][colour]
            };
            Amounts {
                frame: of_trails * times,
                glow: std::array::from_fn(|colour| {
                    let [own, of_sky] = [square, of_sky].map(|square| taken(square, colour));
                    of_trails * (own + only_stars * (of_sky - own))
                }),
                night: of_trails * night,
                only_stars,
            }
        };
        glows.map_places(|square, x, y| {
            let of_trails =
                (self.trails_times[frame].as_ref()).map_or(1.0, |times| times.at(x, y)[0]);
            // If the land changed more than the sky, something lit it up. Its light would be left if only the sky's was
            // taken away.
            let sky = closest_sky.and_then(|closest| closest.of(square));
            let sky = sky.filter(|&(sky, _)| change(sky) > change(square));
            let amounts = match sky {
                Some((sky, steps)) => with_light_of(sky, of_trails, Some(steps)),
                None => with_light_of(square, of_trails, None),
            };
            amounts.values()
        })
    }

    /// What a frame adds to the foreground, for the squares of its glow.
    pub fn of_foreground(
        &self,
        frame: usize,
        glows: &Coarse<3>,
        night_glows: &Coarse<3>,
    ) -> ForegroundShare {
        /// A frame counts where it is at most so many times as bright as the night, and from the second number on it
        /// doesn't: something lit up the land, or it was dusk.
        const DARK: f32 = 1.15;
        const LIT: f32 = 1.3;
        /// The same for a frame that is darker than the night: the lens was covered.
        const DARKER: f32 = 0.75;
        const COVERED: f32 = 0.6;
        let (times, noise) = (self.times[frame], &self.looks[frame].noise);
        glows.map_places(|square, x, y| {
            // The light doesn't end where a square does.
            let brighter = (glows.around(square))
                .map(|near| times_as_bright(glows.values[near], times, night_glows.values[near]))
                .fold(0.0, f32::max);
            let [noise] = noise.at(x, y).map(|noise| noise * times + UNSEEN_NOISE);
            let [night_noise] = (self.night_noise.at(x, y)).map(|noise| noise + UNSEEN_NOISE);
            let dark = ((LIT - brighter) / (LIT - DARK)).clamp(0.0, 1.0);
            let open = ((brighter - COVERED) / (DARKER - COVERED)).clamp(0.0, 1.0);
            // With such weights, an average has the least noise.
            let calm = (night_noise / noise).powi(2);
            [dark * open * calm, times, NO_NOISE * noise]
        })
    }

    /// How much brighter noise can make a point of a frame's trails.
    pub fn most_noise(&self, frame: usize, [x, y]: [usize; 2]) -> f32 {
        let [noise] = self.looks[frame].noise.at(x, y);
        let of_trails = (self.trails_times[frame].as_ref()).map_or(1.0, |times| times.at(x, y)[0]);
        NO_NOISE * of_trails * noise * self.times[frame]
    }

    /// How much of the night sky comes from each of two frames at a point. Zeros if it comes from hardly any other: then
    /// nobody can tell what is the sky and what is a trail in it.
    pub fn shares_of_night(&self, frames: [usize; 2], [x, y]: [usize; 2]) -> [f32; 2] {
        const HARDLY_ANY_OTHER: f32 = 0.7;
        let shares = frames.map(|frame| {
            let number = (self.night_frames.iter()).position(|&of_night| of_night == frame);
            number.map_or(0.0, |number| {
                self.night_shares[number].at(x, y)[0] / self.times[frame]
            })
        });
        if shares[0] + shares[1] > HARDLY_ANY_OTHER {
            [0.0; 2]
        } else {
            shares
        }
    }

    /// How bright the night sky is at a point, at least, if no dark branch is in front of it. `night_glow` is the sky's
    /// glow.
    pub fn darkest_sky(&self, night_glow: &Coarse<3>, [x, y]: [usize; 2]) -> f32 {
        /// Dark branches have less than this part of the light of the sky behind them, apart from those that are thinner
        /// than a point. With more, uneven sky would count as branches, and with less, branches as sky.
        const OF_GLOW: f32 = 0.8;
        /// So many times the noise of its average, the sky can be darker still. With less, there would be dark dots in the
        /// trails of noisy nights, and with more, branches would count as sky there. The noise of a single point is several
        /// times as large, so this only makes room for a part of it.
        const SIGMAS: f32 = 3.0;
        let [noise] = self.night_noise.at(x, y);
        let noise = noise / (self.night_frames.len() as f32).sqrt();
        OF_GLOW * brightness(night_glow.at(x, y)) - SIGMAS * noise
    }

    /// How bright the sky's glow is around a point. The squares at the land take in some of it. Most land is darker than the
    /// sky, so the brightest one counts. Beside land that is lit, it says nothing about the sky.
    pub fn brightest_glow(night_glow: &Coarse<3>, [x, y]: [usize; 2]) -> f32 {
        let [column, row] = [(x, night_glow.across), (y, night_glow.down)]
            .map(|(place, squares)| (place / night_glow.size).min(squares - 1));
        let around = night_glow.around(row * night_glow.across + column);
        let light = around.map(|square| brightness(night_glow.values[square]));
        light.fold(f32::MIN, f32::max)
    }

    /// What tells the stars in a frame from everything else. `None` without a sky model: then nobody knows.
    pub fn known_stars(&self) -> Option<KnownStars<'_>> {
        (self.model)
            .map(|model| known_stars(model, self.size, &self.looks, &self.times, &self.seconds))
    }
}

fn known_stars<'a>(
    model: &'a SkyModel,
    size: [f64; 2],
    looks: &'a [Look],
    times: &[f32],
    seconds: &[Option<f64>],
) -> KnownStars<'a> {
    let frames = looks.iter().zip(times).zip(seconds);
    KnownStars {
        model,
        size,
        frames: frames
            .map(|((look, &times), &seconds)| FrameSpots {
                spots: &look.spots,
                times,
                seconds,
            })
            .collect(),
    }
}

/// How many times as bright a frame's glow is as the night's.
fn times_as_bright(glow: [f32; 3], times: f32, night_glow: [f32; 3]) -> f32 {
    /// It can't be told from less light than this.
    const FAINT: f32 = 1e-4;
    (brightness(glow.map(|glow| glow * times)) + FAINT) / (brightness(night_glow) + FAINT)
}

/// The stars that move while the shutter is open.
struct MovingStars {
    /// In pixels per second.
    speeds: Coarse<1>,
    /// How far their light spreads: the sigma of a Gaussian, in pixels.
    spread: f64,
}

impl MovingStars {
    /// How much a frame's trails have to be multiplied by, after everything that stands still is as bright as in a
    /// frame with the usual exposure time. `None` if the time is the usual one.
    fn times(&self, seconds: f64, usual: f64) -> Option<Coarse<1>> {
        if (seconds / usual - 1.0).abs() < 0.02 {
            return None;
        }
        Some(self.speeds.map(|[speed]| {
            let share = |seconds| self.time_at_a_point(speed.into(), seconds) / seconds;
            [(share(usual) / share(seconds)) as f32]
        }))
    }

    /// How long the light of a star falls on a point in the middle of its way, if it is open for so many `seconds`.
    fn time_at_a_point(&self, speed: f64, seconds: f64) -> f64 {
        let way = speed * seconds / (2.0 * std::f64::consts::SQRT_2 * self.spread);
        if way < 1e-3 {
            return seconds; // it stands still
        }
        // How much of a Gaussian passes by: √π erf(x) / 2x.
        seconds * std::f64::consts::PI.sqrt() * error_function(way) / (2.0 * way)
    }
}

/// The error function of a number that isn't below 0, by the formula 7.1.26 of Abramowitz and Stegun.
pub(crate) fn error_function(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let factors = [
        1.061_405_429,
        -1.453_152_027,
        1.421_413_741,
        -0.284_496_736,
        0.254_829_592,
    ];
    let sum = factors
        .into_iter()
        .fold(0.0, |sum, factor| (sum + factor) * t);
    1.0 - sum * (-x * x).exp()
}

/// The choice of the frames that the night sky is made from.
mod night {
    use rayon::prelude::*;

    use super::{Coarse, Look, Star, UNSEEN_NOISE, brightness};

    /// So many frames make a night sky that has hardly any noise left.
    const MOST: usize = 16;

    /// No black level is more exact than this. In a frame that has to be made much brighter, that is a lot.
    const BLACK_IS_OFF: f32 = 1e-4;

    /// Finds the darkest and clearest stretch of the sequence, and chooses some good frames that are spread over it.
    /// `is_star` tells the stars of a frame from hot pixels and other lights.
    pub fn frames(
        looks: &[Look],
        times: &[f32],
        is_star: impl Fn(usize, &Star) -> bool + Sync,
    ) -> Vec<usize> {
        /// How much of the sequence the stretch is, if it is a long one.
        const PART: usize = 5;
        /// At least a quarter of the stretch is used, and whatever isn't so many times worse than that.
        const WORSE: f32 = 1.5;
        /// However bad one frame is, a good stretch may have some that aren't used. A usual frame has about 1.
        const WORST: f32 = 3.0;
        let scores = scores(looks, times, is_star);
        let long = (looks.len() / PART).max(MOST).min(looks.len());
        let sum = |scores: &[f32]| scores.iter().map(|score| score.min(WORST)).sum::<f32>();
        let stretches = scores.windows(long).map(sum);
        let (first, _) = (stretches.enumerate())
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .expect("the stretch is as long as the sequence at most");
        let stretch = &scores[first..first + long];
        let mut sorted = stretch.to_vec();
        sorted.sort_unstable_by(f32::total_cmp);
        let most = WORSE * sorted[(long - 1) / 4];
        let good: Vec<_> = (first..)
            .zip(stretch)
            .filter(|&(_, score)| *score <= most)
            .collect();
        let count = good.len().min(MOST);
        let spread = |number: usize| good[(2 * number + 1) * good.len() / (2 * count)].0;
        (0..count).map(spread).collect()
    }

    /// How far each frame is from a dark and clear one that collected enough light to show its sky. The lower the
    /// better.
    fn scores(
        looks: &[Look],
        times: &[f32],
        is_star: impl Fn(usize, &Star) -> bool + Sync,
    ) -> Vec<f32> {
        /// So many stars are more than enough to tell whether there are clouds.
        const STARS: usize = 100;
        /// What counts for a frame without any stars, so that being dark never makes up for it: with the lens cap on, it
        /// is darker than any sky.
        const HARDLY_ANY: f32 = 1e-3;
        let frames = || looks.iter().zip(times);
        let glows = frames().map(|(look, times)| {
            let glow = look.glow.values.iter();
            glow.map(|glow| (brightness(*glow).max(0.0) + BLACK_IS_OFF) * times)
                .collect()
        });
        let glows = compared_with_usual(glows.collect());
        // A sky that drowns in the noise looks dark too, but its colour is lost.
        let noises = frames().map(|(look, times)| {
            let noise = look.noise.values.iter();
            noise.map(|[noise]| noise * times + UNSEEN_NOISE).collect()
        });
        let noises = compared_with_usual(noises.collect());
        // How many stars it shows of those that a usual frame shows.
        let light = |(frame, look): (usize, &Look)| -> Vec<f32> {
            let stars = look.stars.iter().filter(|star| is_star(frame, star));
            stars.map(|star| star.light * times[frame]).collect()
        };
        let lights: Vec<_> = looks.par_iter().enumerate().map(light).collect();
        let enough = (lights.iter())
            .map(|lights| {
                lights
                    .get(STARS - 1)
                    .or(lights.last())
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect();
        let enough = middle(enough);
        let counts: Vec<_> = (lights.iter())
            .map(|lights| lights.iter().take_while(|&&light| light >= enough).count() as f32)
            .collect();
        // A quarter of the frames show as many as a clear one. A single frame can show many more spots, such as a lit
        // cloud's.
        let mut most_first = counts.clone();
        most_first.sort_unstable_by(|a, b| b.total_cmp(a));
        let many = most_first[(counts.len() - 1) / 4].max(1.0);
        let clear = |count: f32| (count / many).clamp(HARDLY_ANY, 1.0);
        (glows.iter().zip(noises).zip(counts))
            .map(|((glow, noise), count)| glow * noise / clear(count).powi(2))
            .collect()
    }

    /// How large the values of each frame are, compared with how large they usually are in the same squares.
    fn compared_with_usual(frames: Vec<Vec<f32>>) -> Vec<f32> {
        let usual: Vec<_> = (0..frames[0].len())
            .map(|square| middle(frames.iter().map(|values| values[square]).collect()))
            .collect();
        let compared = frames.iter().map(|values| {
            let compared = values
                .iter()
                .zip(&usual)
                .map(|(value, usual)| value / usual);
            middle(compared.collect())
        });
        compared.collect()
    }

    /// What each of the chosen frames adds to the night sky: how many times its light, and how much of its glow is
    /// taken away, so that all of them have the same.
    pub fn shares<'a>(chosen: impl Iterator<Item = (&'a Look, f32)>) -> Vec<Coarse<4>> {
        const HARDLY: f32 = 1e-3;
        let (times, glows): (Vec<_>, Vec<_>) = chosen
            .map(|(look, times)| (times, look.glow.map(|glow| glow.map(|glow| glow * times))))
            .unzip();
        let black_is_off = BLACK_IS_OFF * times.iter().copied().fold(0.0, f32::max);
        let brightest_unlit = glows[0].map_places(|square, _, _| {
            let lights = glows.iter().map(|glow| brightness(glow.values[square]));
            [brightest_unlit(lights.collect(), black_is_off)]
        });
        let is_unlit = |glow: &Coarse<3>, square: usize| {
            brightness(glow.values[square]) <= brightest_unlit.values[square][0]
        };
        let dark: Coarse<3> = glows[0].map_places(|square, _, _| {
            let unlit = || {
                glows
                    .iter()
                    .zip(&times)
                    .filter(|(glow, _)| is_unlit(glow, square))
            };
            std::array::from_fn(|colour| {
                let lights = unlit().map(|(glow, times)| (glow.values[square][colour], *times));
                weighed_middle(lights.collect())
            })
        });
        let weights: Vec<Vec<f32>> = (glows.iter())
            .map(|glow| {
                let squares = 0..glow.values.len();
                let weight = |square| if is_unlit(glow, square) { 1.0 } else { HARDLY };
                squares.map(weight).collect()
            })
            .collect();
        let weight_of_all = |square: usize| weights.iter().map(|all| all[square]).sum::<f32>();
        (glows.iter().zip(&times).zip(&weights))
            .map(|((glow, times), weights)| {
                glow.map_places(|square, _, _| {
                    let share = weights[square] / weight_of_all(square);
                    let (glow, dark) = (glow.values[square], dark.values[square]);
                    let [red, green, blue] =
                        std::array::from_fn(|colour| share * (glow[colour] - dark[colour]));
                    [share * times, red, green, blue]
                })
            })
            .collect()
    }

    /// How bright a place is in the brightest of the frames in which nothing shines on it.
    ///
    /// From each frame to the next brighter one, the dusk, clouds and waves change its light only a little. A torch and
    /// headlights change it a lot at once. How much it changes in all says nothing: where waves break, some unlit frames
    /// have more than twice the light of others. So does nearly black land if the settings of the camera change.
    fn brightest_unlit(mut lights: Vec<f32>, black_is_off: f32) -> f32 {
        /// With 1.1, the sea has dark patches where waves break.
        const AT_ONCE: f32 = 1.2;
        lights.sort_unstable_by(f32::total_cmp);
        // Beside a busy road, three quarters of the frames can show land that is lit. In the sea, the darkest one or two
        // are far darker than the others, and on their own they show too much noise.
        let (darkest, others) = lights.split_at((lights.len() - 1) / 4 + 1);
        let mut brightest = darkest[darkest.len() - 1];
        for &light in others {
            if light > AT_ONCE * brightest.max(0.0) + black_is_off {
                break;
            }
            brightest = light;
        }
        brightest
    }

    /// The middle one of some lights that come with what each was multiplied by.
    ///
    /// The larger that number, the less light the frame collected, and the less its light weighs here. If the land is
    /// nearly black, such a frame shows it too dark and in other colours.
    fn weighed_middle(mut lights: Vec<(f32, f32)>) -> f32 {
        lights.sort_unstable_by(|(a, _), (b, _)| a.total_cmp(b));
        let weight = |times: f32| 1.0 / times;
        let half = 0.5 * lights.iter().map(|(_, times)| weight(*times)).sum::<f32>();
        let mut sum = 0.0;
        let middle = lights.iter().find(|(_, times)| {
            sum += weight(*times);
            sum > half
        });
        middle
            .or(lights.last())
            .expect("the darkest frame is always unlit")
            .0
    }

    fn middle(mut values: Vec<f32>) -> f32 {
        let middle = values.len() / 2;
        *values.select_nth_unstable_by(middle, f32::total_cmp).1
    }
}
