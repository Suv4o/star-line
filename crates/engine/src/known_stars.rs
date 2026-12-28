//! Tells stars from everything else that is small and bright: a star turns with the sky, so the frames before and
//! after show it where the sky has turned it by then. Clouds, lamps and everything on land don't move like that. But
//! where the sky is full of stars, there is one close to almost any place, so it also counts how likely that is.

use std::f64::consts::PI;

use libraw::Turn;
use rayon::prelude::*;

use crate::SkyModel;
use crate::sky_model::distance;
use crate::stars::{self, Star};

/// The two ends of a piece of trail, in the photo as it was taken.
pub(crate) type PieceOfTrail = [[f64; 2]; 2];

/// What a frame shows that is as small as a star.
pub(crate) struct Spots {
    /// The place in the upright picture and the light of each, from the top down.
    spots: Vec<([f32; 2], f32)>,
}

impl Spots {
    pub fn new(spots: impl Iterator<Item = ([f64; 2], f32)>) -> Self {
        let small = |place: [f64; 2]| place.map(|side| side as f32);
        let mut spots: Vec<_> = spots.map(|(place, light)| (small(place), light)).collect();
        spots.sort_unstable_by(|(a, _), (b, _)| a[1].total_cmp(&b[1]));
        Self { spots }
    }

    /// All of them, the place and the light of each.
    pub fn all(&self) -> impl Iterator<Item = ([f64; 2], f32)> {
        (self.spots.iter()).map(|&(place, light)| (place.map(f64::from), light))
    }

    /// Those that are less than `reach` above or below a place, and maybe much further to its sides.
    fn around(&self, place: [f64; 2], reach: f64) -> impl Iterator<Item = ([f64; 2], f32)> {
        let from = |row: f64| {
            self.spots
                .partition_point(|(place, _)| f64::from(place[1]) < row)
        };
        let spots = &self.spots[from(place[1] - reach)..from(place[1] + reach)];
        spots
            .iter()
            .map(|&(place, light)| (place.map(f64::from), light))
    }
}

/// One frame of the sequence.
pub(crate) struct FrameSpots<'a> {
    pub spots: &'a Spots,
    /// How much its light is multiplied by, to compare it with other frames.
    pub times: f32,
    /// How long it was exposed, if the photo says so.
    pub seconds: Option<f64>,
}

/// All frames of the sequence, and how the sky turns.
pub(crate) struct KnownStars<'a> {
    pub model: &'a SkyModel,
    /// The width and height of the upright picture.
    pub size: [f64; 2],
    pub frames: Vec<FrameSpots<'a>>,
}

/// A spot that may be a star.
struct Candidate<F> {
    frame: usize,
    place: [f64; 2],
    light: f32,
    /// Half of the line that a star draws there during one exposure.
    half_a_line: f64,
    /// Where it has to be in another frame if it is a star. `None` if that isn't in the picture.
    way: F,
}

/// How far from where a star should be it may be, in pixels.
struct Limits {
    /// How far it moves from one frame that is looked at to the next.
    step: f64,
    close: f64,
    /// So much more for each pixel it moved, because the sky model isn't perfect.
    more: f64,
}

/// Another frame that could show a spot again.
struct Chance {
    /// Whether it does.
    is_shown: bool,
    /// How likely it is that something is close enough to where the spot should be, whatever the spot is.
    by_accident: f64,
}

/// How many frames before it and as many after it are looked at.
const LOOKED_AT: usize = 4;

impl KnownStars<'_> {
    /// Whether a spot of light in a frame is a star.
    pub fn is_star(&self, frame: usize, spot: &Star) -> bool {
        /// So close to the edge of the picture a star may not be found, because a part of it is outside.
        const EDGE: f64 = 10.0;
        /// The furthest that a star moves from one frame that is looked at to the next.
        const LONGEST_STEP: f64 = 20.0;
        /// At least so many frames have to show it if there are enough, and at least this part of them. With more, stars
        /// between the clouds of the dusk are lost.
        const SHOWN: usize = 2;
        const PART_SHOWN: f64 = 3.0 / 8.0;

        let way = self.model.way_of(spot.place, frame);
        let in_picture = |place: &[f64; 2]| {
            let is_inside = |side: usize| (EDGE..self.size[side] - EDGE).contains(&place[side]);
            is_inside(0) && is_inside(1)
        };
        // Before the next frame that is looked at, or after the last one, it is outside.
        let leaves = |others: &mut dyn Iterator<Item = usize>| {
            let outside = others.map_while(&way).find(|place| !in_picture(place));
            outside.is_some_and(|outside| distance(spot.place, outside) < LONGEST_STEP)
        };
        let is_leaving =
            leaves(&mut (0..frame).rev()) || leaves(&mut (frame + 1..self.frames.len()));
        let one = &self.frames[frame];
        let line = (one.seconds.zip(self.model.speed_at(spot.place)))
            .map_or(0.0, |(seconds, speed)| seconds * speed);
        let can_be_a_bump = spot.can_be_a_bump;
        let spot = Candidate {
            frame,
            place: spot.place,
            light: spot.light * one.times,
            half_a_line: line / 2.0,
            way: |other| way(other).filter(&in_picture),
        };

        // Far away, a light that stands still or drifts isn't at the right place. Most stars are very close to it, but
        // the camera may have been pushed a little.
        let step = (self.furthest(&spot) / 4.0).clamp(1.5, LONGEST_STEP);
        let very_close = Limits {
            step,
            close: 2.0,
            more: 0.01,
        };
        let pushed = Limits {
            step,
            close: 8.0,
            more: 0.06,
        };
        let is_known = |limits| {
            let chances: Vec<_> = self.look(&spot, limits).into_iter().flatten().collect();
            if is_leaving && !can_be_a_bump && chances.len() < SHOWN {
                return shown(&chances) == chances.len();
            }
            let least = SHOWN.min(chances.len()) as f64;
            shown(&chances) as f64 >= least.max(PART_SHOWN * chances.len() as f64)
                && !can_be_accidents(&chances)
        };
        // The dusk has bumps all along the land, so most frames can show one that is about where a star would be.
        let is_star = if can_be_a_bump {
            is_known(&very_close)
        } else {
            [very_close, pushed].iter().any(is_known)
        };
        if is_star {
            return true;
        }
        // If the camera was moved, only the frames on one side fit. Those next to it have to fit well.
        let near = Limits {
            step: 3.0,
            close: 2.0,
            more: 0.0,
        };
        (self.look(&spot, &near).iter()).any(|side| {
            shown(side) >= SHOWN && shown(side) + 1 >= side.len() && !can_be_accidents(side)
        })
    }

    /// The pieces of trails in each frame. `turn` is how it is turned to get the upright picture. Spots that can be
    /// anything else than a star are left out, even if they are at the right place.
    pub fn pieces_of_trails(&self, turn: Turn) -> Vec<Vec<PieceOfTrail>> {
        let frames = (0..self.frames.len()).into_par_iter();
        frames
            .map(|frame| self.pieces_of_trails_in(frame, turn).collect())
            .collect()
    }

    fn pieces_of_trails_in(&self, frame: usize, turn: Turn) -> impl Iterator<Item = PieceOfTrail> {
        let [width, height] = self.size.map(|side| side as usize);
        let as_taken = stars::undo_turn((width, height), turn);
        let one = &self.frames[frame];
        one.spots.all().filter_map(move |(place, light)| {
            let spot = Star {
                place,
                light,
                whole_light: None,
                can_be_a_bump: true,
            };
            let line = || self.model.line_at(place, one.seconds.unwrap_or(0.0));
            let line = self.is_star(frame, &spot).then(line).flatten()?;
            Some(line.map(&as_taken))
        })
    }

    /// About how far a spot gets in the picture if it is a star.
    fn furthest(&self, spot: &Candidate<impl Fn(usize) -> Option<[f64; 2]>>) -> f64 {
        let last = self.frames.len() - 1;
        // The two ends, and a few frames that are further and further away.
        let away = (0..)
            .map(|power| 1 << power)
            .take_while(|&away| away <= last);
        away.flat_map(|away| {
            [
                spot.frame.saturating_sub(away),
                (spot.frame + away).min(last),
            ]
        })
        .chain([0, last])
        .filter_map(&spot.way)
        .map(|place| distance(spot.place, place))
        .fold(0.0, f64::max)
    }

    /// Looks for a spot in the frames before it and after it.
    fn look(
        &self,
        spot: &Candidate<impl Fn(usize) -> Option<[f64; 2]>>,
        limits: &Limits,
    ) -> [Vec<Chance>; 2] {
        let side = |others: &mut dyn Iterator<Item = usize>| {
            let mut before = spot.place;
            let places = others.map_while(|other| Some((other, (spot.way)(other)?)));
            let far_enough = places.filter(|&(_, place)| {
                let is_far = distance(before, place) >= limits.step;
                if is_far {
                    before = place;
                }
                is_far
            });
            far_enough
                .take(LOOKED_AT)
                .map(|(other, expected)| self.chance(spot, other, expected, limits))
                .collect()
        };
        [
            side(&mut (0..spot.frame).rev()),
            side(&mut (spot.frame + 1..self.frames.len())),
        ]
    }

    /// Whether another frame shows a spot where it has to be if it is a star.
    fn chance<F>(
        &self,
        spot: &Candidate<F>,
        other: usize,
        expected: [f64; 2],
        limits: &Limits,
    ) -> Chance {
        /// Up to how many times as bright it may be.
        const ALIKE: f32 = 4.0;
        /// If something is still so close to where it was, in pixels, it stands there: it is a light or an edge of the
        /// land, and what is seen where a star should be is another one.
        const STANDS: f64 = 3.0;

        let FrameSpots { spots, times, .. } = &self.frames[other];
        let is_alike =
            |light: f32| (spot.light / ALIKE..spot.light * ALIKE).contains(&(light * times));
        let moved = distance(spot.place, expected);
        let stands = STANDS.min(moved / 2.0);
        let mut there = spots.around(spot.place, stands);
        let stands =
            there.any(|(place, light)| distance(place, spot.place) < stands && is_alike(light));
        let close = limits.close + limits.more * moved;
        let ahead = [0, 1].map(|side| (expected[side] - spot.place[side]) / moved);
        let reach = close + spot.half_a_line;
        let is_close = |place: [f64; 2]| {
            let off = [0, 1].map(|side| place[side] - expected[side]);
            let along = off[0] * ahead[0] + off[1] * ahead[1];
            let across = off[0] * ahead[1] - off[1] * ahead[0];
            // A line is sometimes found in two halves, so along it there is more room. But the spot has to be closer
            // to where it should be than to where it was.
            let off = (along.abs() - spot.half_a_line).max(0.0).hypot(across);
            off < close && distance(place, expected) < distance(place, spot.place)
        };
        // All that are as high or low in the picture, to see how close together such spots are.
        let alike = spots.around(expected, reach);
        let alike: Vec<_> = alike.filter(|&(_, light)| is_alike(light)).collect();
        let area = close * (PI * close + 4.0 * spot.half_a_line);
        let is_shown = alike.iter().any(|&(place, _)| is_close(place));
        // The one that may be the same star doesn't count.
        let others = alike.len() - usize::from(is_shown);
        let usual = others as f64 * area / (2.0 * reach * self.size[0]);
        Chance {
            is_shown: is_shown && !stands,
            by_accident: 1.0 - (-usual).exp(),
        }
    }
}

fn shown(chances: &[Chance]) -> usize {
    chances.iter().filter(|chance| chance.is_shown).count()
}

/// Whether as many frames could show a spot again although it is no star.
fn can_be_accidents(chances: &[Chance]) -> bool {
    /// How likely that may be.
    const HARDLY: f64 = 0.1;
    // How likely it is that none of the frames shows it by accident, one of them, two, and so on.
    let mut likely = vec![1.0];
    for Chance { by_accident, .. } in chances {
        likely.push(0.0);
        for number in (0..likely.len()).rev() {
            let one_less = if number == 0 { 0.0 } else { likely[number - 1] };
            likely[number] = likely[number] * (1.0 - by_accident) + one_less * by_accident;
        }
    }
    likely[shown(chances)..].iter().sum::<f64>() > HARDLY
}
