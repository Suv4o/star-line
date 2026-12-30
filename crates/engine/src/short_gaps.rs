//! Finds the short gaps, which the dead time leaves in every trail, and how to close them.
//!
//! Between two frames in a row, the camera records nothing for a second or two. So the sky model turns both frames towards
//! that moment, and what both of them show then is kept: that is the star, seen twice. What only one of them
//! shows doesn't turn with the sky, such as a satellite or a hot pixel, and adds nothing.
//!
//! The frames are turned only as far as it takes to close the gap, and at most until the middles of their exposures meet.
//! The further they are turned, the thicker a branch can be and still have the same star on both sides of it, and the
//! wider the margin of the picture where one of the two frames has the star outside. A gap in that margin or right beside
//! the land stays open.
//!
//! A gap also stays open where the camera paused, and where it recorded less than it left out: the pieces of trail are
//! shorter than the gap then, and most of it would be guessed.

use std::ops::Range;

use libraw::Turn;

use crate::SkyModel;
use crate::balance::{Balance, error_function};
use crate::coarse::Coarse;
use crate::lens::Direction;
use crate::picture::turned_size;
use crate::stars;

/// How to close one gap, for some points of the picture before it is turned upright. In between, the numbers are blended
/// evenly. `short_gaps.wgsl` does the same.
pub(crate) struct Gap {
    /// How many of these points are in each row.
    pub across: usize,
    /// Row by row from the top left point of the picture. The last ones are at its edge or outside.
    ///
    /// The first four numbers say how far away the point's light is in both frames if they are turned towards each other:
    /// to the right and down in the one before the gap, and in the one after it. The next one is how much brighter noise
    /// can make a colour, and the two after it how much of the night sky comes from each of the two frames. The last three
    /// are for branches: how much of a star's light both frames together show at the point itself, at least, how bright
    /// the night sky is there, at least, and how bright its glow is around the point.
    pub values: Vec<[f32; 10]>,
}

impl Gap {
    /// How many points are from one of them to the next. The lens bends the sky so little in between that nobody can see
    /// the difference.
    pub const APART: usize = 32;

    /// So far away is what the lens doesn't show. Blended with anything, it is still outside every picture.
    const NOWHERE: f32 = 1e9;

    /// The numbers for one row of points.
    pub fn row(&self, y: usize, row: &mut [[f32; 10]]) {
        let blend = |a: [f32; 10], b: [f32; 10], share: usize| -> [f32; 10] {
            let share = share as f32 / Self::APART as f32;
            std::array::from_fn(|n| a[n] + (b[n] - a[n]) * share)
        };
        let of_row = |row: usize| &self.values[row * self.across..][..self.across];
        let (above, below) = (of_row(y / Self::APART), of_row(y / Self::APART + 1));
        let blended: Vec<_> = (above.iter().zip(below))
            .map(|(&above, &below)| blend(above, below, y % Self::APART))
            .collect();
        for (points, ends) in row.chunks_mut(Self::APART).zip(blended.windows(2)) {
            for (point, values) in points.iter_mut().enumerate() {
                *values = blend(ends[0], ends[1], point);
            }
        }
    }

    /// The rows of both frames that have the light for some rows of the picture, which is so many points high.
    pub fn rows_for(&self, rows: Range<usize>, height: usize) -> Range<usize> {
        let of_gap = rows.start / Self::APART..(rows.end - 1) / Self::APART + 2;
        let shifts = self.values[of_gap.start * self.across..of_gap.end * self.across].iter();
        let down = shifts.flat_map(|&[_, before, _, after, ..]| [before, after]);
        // What the lens doesn't show is in no row.
        let (up, down) = (down.filter(|&down| down != Self::NOWHERE))
            .fold((0.0_f32, 0.0_f32), |(up, down), shift| {
                (up.min(shift), down.max(shift))
            });
        // Around each place, the light of two rows on both sides counts.
        let first = rows.start as i64 + up.floor() as i64 - 1;
        let end = rows.end as i64 + down.floor() as i64 + 2;
        first.max(0) as usize..(end as usize).min(height)
    }
}

/// A gap that is closed, in seconds. That decides how far the two frames are turned.
struct ShortGap {
    dead: f64,
    /// How long the frame before the gap was exposed, and the one after it.
    exposures: [f64; 2],
}

/// A star that a place in the picture can show.
#[derive(Clone, Copy)]
struct Star {
    direction: Direction,
    /// How fast it moves over the picture, in pixels per second.
    speed: f64,
}

/// The short gaps of a sequence.
pub(crate) struct ShortGaps<'a> {
    model: &'a SkyModel,
    /// For each frame, the gap before it. `None` if there is none or if it stays open.
    gaps: Vec<Option<ShortGap>>,
    /// The places of the points of a [`Gap`] in the picture as it was taken, and where in the sky each of them is.
    places: Vec<([f64; 2], Option<Star>)>,
    across: usize,
    /// The width and height of the picture as it was taken.
    size: (usize, usize),
    turn: Turn,
}

impl<'a> ShortGaps<'a> {
    /// `usual_steps` is what [`Sequence`](crate::sequence::Sequence) says. For each frame, `exposures` has how many seconds
    /// it was exposed, if the photo says so. `size` is that of the upright picture, and `turn` how a frame is turned to
    /// get it.
    pub fn find(
        model: &'a SkyModel,
        usual_steps: &[Option<f64>],
        exposures: &[Option<f64>],
        size: (usize, usize),
        turn: Turn,
    ) -> Self {
        let gap = |frame: usize| {
            let before = frame.checked_sub(1)?;
            let passed = model.seconds_between(before, frame);
            short_gap(
                passed,
                usual_steps[frame]?,
                exposures[before].zip(exposures[frame]),
            )
        };
        let size = turned_size(size, turn); // turning twice gives the frame's own size
        let [across, down] = [size.0, size.1].map(|side| (side - 1) / Gap::APART + 2);
        let places = (0..across * down).map(|place| {
            let place = [place % across, place / across].map(|at| (at * Gap::APART) as f64);
            let upright = stars::upright(place, (size.0 as f64, size.1 as f64), turn);
            let star = |direction| Star {
                direction,
                speed: model.speed_at(upright).unwrap_or(0.0),
            };
            (place, model.lens.direction(upright).map(star))
        });
        Self {
            gaps: (0..exposures.len()).map(gap).collect(),
            places: places.collect(),
            across,
            model,
            size,
            turn,
        }
    }

    /// Whether the gap before a frame is closed.
    pub fn is_closed_before(&self, frame: usize) -> bool {
        self.gaps.get(frame).is_some_and(Option::is_some)
    }

    /// How to close the gap before a frame. `None` if there is none or if it stays open. `night_glow` is that of the night
    /// sky.
    pub fn before(&self, frame: usize, balance: &Balance, night_glow: &Coarse<3>) -> Option<Gap> {
        /// So many times the spread of a star's light, it is about a hundredth as bright as in the middle.
        const WHOLE_STAR: f64 = 3.0;
        /// The light of the sharpest stars spreads this part as far as usual.
        const SHARPEST: f64 = 0.8;
        let gap = self.gaps[frame].as_ref()?;
        let size = (self.size.0 as f64, self.size.1 as f64);
        let shift = |place: [f64; 2], star: Star, seconds: f64| {
            let then = self.model.place_after(star.direction, seconds);
            then.map_or([Gap::NOWHERE; 2], |then| {
                let then = stars::as_taken(then, size, self.turn);
                [0, 1].map(|side| (then[side] - place[side]) as f32)
            })
        };
        let values = self.places.iter().map(|&(place, star)| {
            let shifts = star.map_or([[Gap::NOWHERE; 2]; 2], |star| {
                // The end of the piece before the gap has to reach across it, with all of the star's light. If the frame
                // was turned further, a star on both sides of a mast would shine on the mast.
                let across = gap.dead + WHOLE_STAR * balance.spread / star.speed.max(1e-9);
                // In the middle of the gap, the piece reaches as far to both sides.
                let [first, second] = gap
                    .exposures
                    .map(|exposure| across.min((exposure + gap.dead) / 2.0));
                // The star was at another place in the frame before the gap, and it will be in the one after it.
                [shift(place, star, -first), shift(place, star, second)]
            });
            let [[a, b], [c, d]] = shifts;
            let point = place.map(|at| at as usize);
            let frames = [frame - 1, frame];
            let [noise, later_noise] = frames.map(|frame| balance.most_noise(frame, point));
            let [first, second] = balance.shares_of_night(frames, point);
            // In the middle of the gap, both pieces have ended. Half of what they still show there is enough, and stars can
            // be sharper than usual.
            let away =
                star.map_or(0.0, |star| gap.dead * star.speed / 2.0) / (SHARPEST * balance.spread);
            let shown = 0.5 * (1.0 - error_function(away / std::f64::consts::SQRT_2));
            [
                a,
                b,
                c,
                d,
                noise.max(later_noise),
                first,
                second,
                shown as f32,
                balance.darkest_sky(night_glow, point),
                Balance::brightest_glow(night_glow, point),
            ]
        });
        Some(Gap {
            across: self.across,
            values: values.collect(),
        })
    }
}

/// The gap between two frames, if `passed` seconds are between the middles of their exposures, and `usual` ones between
/// their starts if the camera goes straight on. `None` if it stays open.
fn short_gap(passed: f64, usual: f64, exposures: Option<(f64, f64)>) -> Option<ShortGap> {
    /// Cameras need a little longer now and then, and the stars show the time to about a second. More than that is a pause.
    const LONGER: f64 = 2.0;
    /// With long exposures it can be more: so large a part of the usual step, as in `steps.rs`.
    const PART_LONGER: f64 = 0.05;
    /// Hardly any camera needs longer between two photos. If they don't say how long they were exposed, a gap can be
    /// longer than that and stays open in part. If more was taken for granted, noise would be enough to put the light of
    /// stars in front of branches.
    const USUALLY_DEAD: f64 = 2.0;
    let (first, second) = exposures.unwrap_or_else(|| {
        let exposure = passed - USUALLY_DEAD.min(passed / 2.0);
        (exposure, exposure)
    });
    let dead = passed - (first + second) / 2.0;
    let is_usual = first + dead <= usual + LONGER.max(PART_LONGER * usual);
    let reaches_across = dead <= first.min(second);
    (is_usual && reaches_across).then_some(ShortGap {
        dead,
        exposures: [first, second],
    })
}
