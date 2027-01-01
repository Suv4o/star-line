//! Finds out how the camera moved: somebody bumped into it, or its tripod sank. Its place hardly matters, because the stars
//! are infinitely far away and the land mostly is far too, so it only ever turned.
//!
//! 1. The land shows how the camera had turned in each frame, but waves, leaves and moving shadows spoil that a little.
//! 2. The stars show very exactly how it turned from one frame to the next. They say nothing about slow movement, because
//!    the sky model takes that for a slightly different sky.
//! 3. So the turns are found that agree with both. What only one of them shows in a single frame is a mistake: a torch that
//!    moves the shadows on the land, or a wrong time that turns the sky.
//! 4. A bump also spoils the sky model that the stars are compared with. So the model is made again from the stars as they
//!    are after the turns are undone, and the turns are found again. A few rounds of that are enough.
//! 5. The frames stay as they are where the camera pointed to about the same place in most of them. The others are turned
//!    back.

use std::ops::Range;

use libraw::Turn;
use rayon::prelude::*;
use serde::Serialize;

use crate::SkyModel;
use crate::balance::Look;
use crate::land;
use crate::least_squares::{inverse, solve, solve_chain};
use crate::lens::{Lens, cross, dot, turned, unit};
use crate::sky_model::{
    FITS, RADIANS_PER_SECOND, Stars, distance, median, without_those_that_stand_still,
};
use crate::stars::Star;
use crate::straighten::Shifts;

/// How everything in the picture turned about the camera: the axis, as long as the angle in radians.
pub(crate) type Rotation = [f64; 3];

/// Two turns, one after the other. That isn't quite their sum: after turns by 4 degrees about two axes, the corners of a small
/// picture are off by a pixel.
pub(crate) fn one_after_the_other(first: Rotation, then: Rotation) -> Rotation {
    // As quaternions.
    let [(a, first), (b, then)] = [first, then].map(|turn| {
        let half = dot(turn, turn).sqrt() / 2.0;
        // The limit of the sine of a tiny angle divided by it is 1.
        let part = if half > 1e-9 { half.sin() / half } else { 1.0 } / 2.0;
        (half.cos(), turn.map(|along| part * along))
    });
    let aside = cross(then, first);
    let axis = [0, 1, 2].map(|i| b * first[i] + a * then[i] + aside[i]);
    let sine = dot(axis, axis).sqrt();
    let half = sine.atan2(a * b - dot(first, then));
    let part = if sine > 1e-9 { 2.0 * half / sine } else { 2.0 };
    axis.map(|along| part * along)
}

/// The turn that leads from one to another.
pub(crate) fn turn_between(from: Rotation, to: Rotation) -> Rotation {
    one_after_the_other(from.map(|along| -along), to)
}

/// The sigma of a Gaussian is so many times the median distance from its middle.
pub(crate) const SIGMA: f64 = 1.48;

/// A frame stays as it is if nothing in it moved further than this, in pixels. Nobody sees less, and turning it would cost
/// a little sharpness.
const HARDLY_MOVED: f64 = 0.5;

/// How the camera moved during the sequence.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CameraMovement {
    /// Where it moved, in the order in which that happened. Movements of less than a pixel are only here if frames were turned
    /// back and there was no larger one. Empty if no frame was turned back.
    pub moves: Vec<CameraMove>,
    /// For each frame that is used, how far the picture is from where it is in most frames, in pixels at its worst place.
    pub moved_pixels: Vec<f64>,
    /// The files of the frames that were turned back, because they had moved by more than half a pixel.
    pub straightened: Vec<String>,
    /// The part of the upright picture that all frames show after that. The rest is cut off. `None` if nothing is.
    pub cropped_to: Option<Part>,
}

/// A movement of the camera.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CameraMove {
    /// The file names of the last frame before it and the first one after it.
    pub between: [String; 2],
    /// How far the picture moved, in pixels at its worst place.
    pub pixels: f64,
    pub kind: MoveKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveKind {
    /// It moved from one frame to the next: somebody bumped into it, or a gust of wind shook it.
    Bump,
    /// It moved slowly, frame after frame, such as on a tripod that sinks into sand.
    Drift,
}

/// A part of a picture, in pixels from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

/// Something in the picture that tells in one direction how far the camera turned.
#[derive(Clone, Copy)]
pub(crate) struct Clue {
    /// How many pixels it moves for a small turn about each of the three directions.
    pub moves: [f64; 3],
    /// How far it did move, in pixels.
    pub off: f64,
    /// How exactly that is known (a sigma).
    pub doubt: f64,
    /// How much it counts compared with others, up to 1.
    pub trust: f64,
}

/// How the camera turned, as some clues say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turned {
    pub by: Rotation,
    covariance: [[f64; 3]; 3],
}

impl Clue {
    /// How much it counts if the camera turned like this. A clue that is far off hardly does.
    fn weight(&self, by: Rotation) -> f64 {
        /// So many sigmas away, it counts half as much.
        const FAR: f64 = 2.0;
        let miss = (self.off - dot(self.moves, by)) / self.doubt;
        self.trust / (self.doubt.powi(2) * (1.0 + (miss / FAR).powi(2)))
    }
}

impl Turned {
    /// What has to be added to another turn to get that one and then this one.
    fn as_added_to(self, first: Rotation) -> Self {
        let both = one_after_the_other(first, self.by);
        let by = [0, 1, 2].map(|i| both[i] - first[i]);
        Self { by, ..self }
    }

    /// How exactly the turn about an axis is known, in radians (a sigma).
    pub fn doubt(&self, axis: Rotation) -> f64 {
        dot(axis, self.covariance.map(|row| dot(row, axis)))
            .max(0.0)
            .sqrt()
    }

    /// How far one of the clues is off, in pixels, compared with what all others say. With its own help, the turn that is
    /// found is never far from it, however wrong it is.
    pub fn miss(&self, clue: &Clue) -> f64 {
        /// Without a clue that counts more than this, the others say nothing.
        const DECIDES: f64 = 0.999;
        let own = clue.weight(self.by) * self.doubt(clue.moves).powi(2);
        (clue.off - dot(clue.moves, self.by)) / (1.0 - own.min(DECIDES))
    }
}

/// Finds the turn that explains most clues.
pub(crate) fn fit(clues: &[Clue]) -> Option<Turned> {
    const ROUNDS: usize = 10;
    let mut found = [0.0; 3];
    let mut certain = [[0.0; 3]; 3];
    for _ in 0..ROUNDS {
        certain = [[0.0; 3]; 3];
        let mut sums = [0.0; 3];
        for clue in clues {
            let weight = clue.weight(found);
            for i in 0..3 {
                sums[i] += weight * clue.moves[i] * clue.off;
                (0..3).for_each(|j| certain[i][j] += weight * clue.moves[i] * clue.moves[j]);
            }
        }
        let solved = solve(certain.map(|row| row.to_vec()).to_vec(), sums.to_vec())?;
        found = [solved[0], solved[1], solved[2]];
    }
    Some(Turned {
        by: found,
        covariance: inverse(&certain)?,
    })
}

/// Where something at a place is after a turn. `None` if the lens can't show it.
pub(crate) fn place_after(lens: &Lens, place: [f64; 2], by: Rotation) -> Option<[f64; 2]> {
    let Some(axis) = unit(by) else {
        return Some(place);
    };
    lens.place(turned(lens.direction(place)?, axis, dot(by, by).sqrt()))
}

/// How far something at a place moves to the right, and how far down, for a small turn about each of the three directions.
pub(crate) fn moves(lens: &Lens, place: [f64; 2]) -> Option<[[f64; 3]; 2]> {
    const SMALL: f64 = 1e-4;
    let mut moves = [[0.0; 3]; 2];
    for axis in 0..3 {
        let mut by = [0.0; 3];
        by[axis] = SMALL;
        let after = place_after(lens, place, by)?;
        (0..2).for_each(|side| moves[side][axis] = (after[side] - place[side]) / SMALL);
    }
    Some(moves)
}

/// The smallest turn that brings something from one place to another.
pub(crate) fn rotation_between(lens: &Lens, from: [f64; 2], to: [f64; 2]) -> Option<Rotation> {
    let (from, to) = (lens.direction(from)?, lens.direction(to)?);
    let axis = cross(from, to);
    let sine = dot(axis, axis).sqrt();
    let angle = sine.atan2(dot(from, to));
    Some(axis.map(|part| if sine > 0.0 { part / sine * angle } else { 0.0 }))
}

/// How far a turn moves the picture at its worst place.
pub(crate) fn furthest(lens: &Lens, size: [f64; 2], by: Rotation) -> f64 {
    let far =
        worst_places(size).filter_map(|place| Some(distance(place, place_after(lens, place, by)?)));
    far.fold(0.0, f64::max)
}

/// By how many pixels a small turn about an axis moves the picture at its worst place, for each radian.
pub(crate) fn pixels_for(lens: &Lens, size: [f64; 2], axis: Rotation) -> f64 {
    const SMALL: f64 = 1e-4;
    furthest(lens, size, axis.map(|part| SMALL * part)) / SMALL
}

/// Where a turn can move the picture the furthest: its corners, the middles of its sides, and its middle. An ordinary lens
/// stretches the edge, and a fisheye squeezes it.
fn worst_places([width, height]: [f64; 2]) -> impl Iterator<Item = [f64; 2]> {
    let places = [width, height].map(|side| [0.0, (side - 1.0) / 2.0, side - 1.0]);
    (0..9).map(move |place| [places[0][place % 3], places[1][place / 3]])
}

/// Finds out how the camera moved, and what the sky model is without that. `still` is the one that was found as if the camera
/// had stood still, from the `stars` of all frames. `make` makes another one from stars at other places, and `find` finds how
/// the camera turned, from a model and the turns that it was made with.
///
/// The movement of the camera looks as if the lens distorted the sky, and it takes the right lens to say how the camera moved.
/// So each of them makes the other more exact. If they don't settle, nobody knows how the camera moved.
pub(crate) fn follow(
    still: SkyModel,
    stars: &[&[Star]],
    make: impl Fn(&[&[Star]]) -> Option<SkyModel>,
    find: impl Fn(&SkyModel, Option<&CameraTurns>) -> Option<CameraTurns>,
) -> (SkyModel, Option<CameraTurns>) {
    /// More rounds hardly ever change anything.
    const ROUNDS: usize = 10;
    /// Nobody can see a difference of so many pixels.
    const SAME: f64 = 0.1;
    /// If it still changes by more than this, in pixels, that is no answer. With less, a large bump that is found well
    /// enough would count as unknown. With more, frames could be turned to a wrong place.
    const UNSETTLED: f64 = 1.0;
    let Some(mut turns) = find(&still, None) else {
        return (still, None);
    };
    let mut straightened = turns.straightened_stars(stars);
    let mut best: Option<(SkyModel, CameraTurns)> = None;
    let mut change = f64::INFINITY;
    for round in 0..ROUNDS {
        if turns.is_confirmed && !turns.is_any_moved() {
            return (still, Some(turns));
        }
        let places: Vec<_> = straightened.iter().map(Vec::as_slice).collect();
        let next = make(&places).and_then(|model| Some((find(&model, Some(&turns))?, model)));
        let Some((next, model)) = next else { break };
        change = if turns.is_confirmed && next.is_confirmed {
            next.furthest_from(&turns)
        } else {
            f64::INFINITY
        };
        let after = next.straightened_stars(stars);
        straightened = if round > 0 {
            // After a large bump, each round overshoots by about as much as the one before was off. Half the way is right then.
            let before = next.as_it_shows_them(turns.steady, &straightened);
            halfway(&before, &after)
        } else {
            after
        };
        turns = next;
        // With few frames, they may never settle, and move further and further away from where the stars fit.
        let is_better = |(best, _): &(SkyModel, CameraTurns)| {
            change < SAME || model.typical_error < best.typical_error
        };
        // Without the stars, the land alone can be far off, however well the sky model fits.
        if change < UNSETTLED && best.as_ref().is_none_or(is_better) {
            best = Some((model, turns.clone()));
        }
        if change < SAME {
            break;
        }
    }
    // By chance, two rounds in between can agree too.
    let has_settled = change < UNSETTLED;
    let is_right = |(model, turns): &(SkyModel, CameraTurns)| {
        has_settled && !is_denied(stars, &make, &still, (model, turns))
    };
    match best.filter(is_right) {
        Some((model, turns)) if turns.is_any_moved() => (model, Some(turns)),
        Some((_, turns)) => (still, Some(turns)),
        None => (still, None),
    }
}

/// The stars of all frames, each in the middle between two places.
fn halfway(a: &[Vec<Star>], b: &[Vec<Star>]) -> Vec<Vec<Star>> {
    let middle = |(a, b): (&Star, &Star)| Star {
        place: [0, 1].map(|side| (a.place[side] + b.place[side]) / 2.0),
        ..*a
    };
    let frames = a.iter().zip(b);
    frames
        .map(|(a, b)| a.iter().zip(b).map(middle).collect())
        .collect()
}

/// Whether the stars say that the camera never moved like that. Fog that creeps past dark land looks just like a tripod that
/// sinks, but it doesn't take the stars along.
///
/// From one frame to the next, the stars hardly show such a movement, because the sky only seems to turn about another pole.
/// Over a long time they do: undoing one that never happened puts them in the wrong place. Undoing a real one can cost a
/// little too, because nobody knows it exactly. But then undoing it the wrong way round costs much more.
fn is_denied(
    stars: &[&[Star]],
    make: impl Fn(&[&[Star]]) -> Option<SkyModel>,
    still: &SkyModel,
    (undone, turns): (&SkyModel, &CameraTurns),
) -> bool {
    /// So large a part of the sequence is a long time. With less, the stars of a short one would hardly show the difference.
    /// With more, too few of them would be in the picture from one end of it to the other.
    const LATER: f64 = 0.75;
    /// How much further off the stars may typically be because nobody knows a real movement exactly, in pixels. With less, a
    /// tripod that hardly sinks would count as fog. With more, slow fog would count as movement.
    const INEXACT: f64 = 0.18;
    /// The wrong way round, a real movement costs more than so many times as much. With less, fog would count as movement
    /// more often. With more, a real movement that is only roughly known would count as fog.
    const MUCH_MORE: f64 = 3.0;
    /// It has to be clear by so many times what chance can do. Otherwise, the land is right. With less, a few stars could
    /// make a real movement count as fog. With more, they could hardly ever show that it was fog.
    const CLEAR: f64 = 5.0;
    let later = (LATER * stars.len() as f64) as usize;
    let as_still = still.misses_after(later, stars);
    // By how much each star is further off than if the camera stood still, in square pixels. `None` if
    // none is close to where it should be, either way.
    let costs = |model: &SkyModel, turns: &CameraTurns| {
        let straightened = turns.straightened_stars(stars);
        let straightened: Vec<_> = straightened.iter().map(Vec::as_slice).collect();
        let misses = model.misses_after(later, &straightened);
        let square = |miss: Option<f64>| miss.unwrap_or(FITS).powi(2);
        let both = misses.into_iter().zip(&as_still);
        let costs = both.map(|(miss, still)| {
            (miss.is_some() || still.is_some()).then(|| square(miss) - square(*still))
        });
        costs.collect::<Vec<_>>()
    };
    let right_way = costs(undone, turns);
    let is_inexact = |(cost, _): (f64, f64)| cost < INEXACT.powi(2);
    if mean_and_doubt(right_way.iter().flatten().copied()).is_none_or(is_inexact) {
        return false;
    }
    let mut wrong_way = turns.clone();
    for turned in &mut wrong_way.turned {
        *turned = turned.map(|part| -part);
    }
    let straightened = wrong_way.straightened_stars(stars);
    let straightened: Vec<_> = straightened.iter().map(Vec::as_slice).collect();
    let Some(model) = make(&straightened) else {
        return false;
    };
    let wrong_way = costs(&model, &wrong_way);
    let both = right_way.iter().zip(&wrong_way);
    let too_little = both.filter_map(|(right, wrong)| Some(MUCH_MORE * (*right)? - (*wrong)?));
    mean_and_doubt(too_little).is_some_and(|(mean, doubt)| mean > CLEAR * doubt)
}

/// The mean of some values, and how far it may be off by chance. `None` if there are none.
fn mean_and_doubt(values: impl Iterator<Item = f64> + Clone) -> Option<(f64, f64)> {
    let count = values.clone().count() as f64;
    let mean = values.clone().sum::<f64>() / count;
    let scatter = values.map(|value| (value - mean).powi(2)).sum::<f64>() / count;
    (count > 0.0).then(|| (mean, (scatter / count).sqrt()))
}

/// How the camera had turned in each frame of a sequence, compared with where it pointed in most of them.
#[derive(Clone)]
pub(crate) struct CameraTurns {
    lens: Lens,
    /// The size of the upright picture, and how a frame is turned to get it.
    size: (usize, usize),
    turn: Turn,
    turned: Vec<Rotation>,
    /// How far that moves the places of the picture where it shows the most, to the right and down, in pixels.
    moved: Vec<Vec<[f64; 2]>>,
    /// The frame that the others are turned back to.
    steady: usize,
    is_any_moved: bool,
    /// Whether the stars confirm it.
    is_confirmed: bool,
}

impl CameraTurns {
    /// `names` are those of the frames' files, `size` is that of the upright picture, and `turn` how a frame is turned to
    /// get it. `None` if there is too little steady land to tell.
    ///
    /// `before` is how the camera had turned by the round before, which the sky model was made with. Without it, the sky model
    /// is that of a camera that stood still.
    ///
    /// If land and stars don't agree, this is what the land alone says. The sky model can be wrong because of the movement,
    /// so that may help to find a better one.
    pub fn find(
        names: &[String],
        looks: &[Option<Look>],
        model: &SkyModel,
        before: Option<&Self>,
        size: (usize, usize),
        turn: Turn,
    ) -> Option<Self> {
        /// If nobody knows better than this where the camera was, in pixels, that is of no use.
        const UNKNOWN: f64 = 1.0;
        let reliefs: Vec<_> = (looks.iter())
            .map(|look| Some(look.as_ref()?.relief()))
            .collect::<Option<_>>()?;
        let stars: Vec<_> = looks.iter().map(Look::stars).collect();
        let sky = FollowedStars::new(&stars, model, before);
        let starry: Vec<_> = (0..stars.len())
            .into_par_iter()
            .map(|frame| sky.seen_in(frame))
            .collect();
        let lens = model.lens;
        let sky_step = |place: [f64; 2], frame: usize| {
            let after = sky.next_place(place, frame)?;
            Some([0, 1].map(|side| after[side] - place[side]))
        };
        let known = before.map(|before| before.turned.as_slice());
        let land = land::how_it_turned(&reliefs, &starry, sky_step, known, lens, size, turn)?;
        let mut steps: Vec<_> = (0..stars.len())
            .into_par_iter()
            .map(|frame| {
                let before = frame.checked_sub(1)?;
                let by_land = land[before].as_ref().zip(land[frame].as_ref());
                let by_land = by_land.map(|((a, _), (b, _))| turn_between(a.by, b.by));
                sky.step_to(frame, by_land)
            })
            .collect();
        // From here on, what the stars say is added to how the camera had turned before.
        let mut last = [0.0; 3];
        for (step, land) in steps.iter_mut().zip(&land) {
            *step = step.map(|step| step.as_added_to(last));
            last = land.as_ref().map_or(last, |(land, _)| land.by);
        }

        let side = [size.0, size.1].map(|side| side as f64);
        let axes = axes(model.north_pole).map(|axis| (axis, pixels_for(&lens, side, axis)));
        // A smooth dune doesn't show how far it moved along itself. That is the same in all frames, so many of them don't tell
        // more than one.
        let is_vague = |(axis, pixels): &(Rotation, f64)| {
            let doubts = land.iter().flatten();
            let doubts = doubts.map(|(turned, _)| pixels * turned.doubt(*axis));
            median(doubts).is_none_or(|doubt| doubt > UNKNOWN)
        };
        if axes.iter().any(is_vague) {
            return None;
        }
        let is_time_known = sky.known_steps(names);
        let follow = |steps: &[Option<Turned>], is_lost: &[bool]| {
            let mut turned = vec![[0.0; 3]; steps.len()];
            let mut doubts = vec![0.0_f64; steps.len()];
            let [mut about_pole, second, third] =
                axes.map(|(axis, pixels)| AboutAxis::about(axis, pixels, &land, steps, is_lost));
            about_pole.doubt_times(axes[0].1, sky.usual_turn, &is_time_known, [&second, &third]);
            for ((axis, pixels), way) in axes.into_iter().zip([about_pole, second, third]) {
                if !way.is_plausible() {
                    return None;
                }
                for (frame, (way, doubt)) in way.find().into_iter().enumerate() {
                    (0..3).for_each(|i| turned[frame][i] += way / pixels * axis[i]);
                    doubts[frame] = doubts[frame].hypot(doubt);
                }
            }
            Some((turned, doubts))
        };
        let mut agree = || {
            let is_lost = sky.lost_steps(&steps);
            let found = follow(&steps, &is_lost)?;
            if !is_lost.contains(&true) {
                return Some(found);
            }
            // By a single frame, the land can be wrong. Together with those next to it, it shows the stars where to look.
            let (turned, doubts) = found;
            for frame in (0..steps.len()).filter(|&frame| is_lost[frame]) {
                let about = turn_between(turned[frame - 1], turned[frame]);
                let doubt = doubts[frame - 1].hypot(doubts[frame]);
                steps[frame] = match sky.step_near(frame, about) {
                    Some((step, _)) => Some(step.as_added_to(turned[frame - 1])),
                    // The land knows how far it turned, and that isn't too far for the stars. So something else hides
                    // them, such as lamps, or the camera shook.
                    None if furthest(&lens, side, about) < REACH && doubt < UNKNOWN => None,
                    None => return None,
                };
            }
            follow(&steps, &vec![false; steps.len()])
        };
        let agreed = agree();
        let is_confirmed = agreed.is_some();
        let (turned, doubts) = agreed.or_else(|| {
            let ways = axes.map(|(axis, pixels)| AboutAxis::about(axis, pixels, &land, &[], &[]));
            ways.iter()
                .all(AboutAxis::is_mostly_still)
                .then(|| by_land(&land, axes))
        })?;
        if median(doubts.iter().copied()).is_none_or(|doubt| doubt > UNKNOWN) {
            return None;
        }
        let mut turns = Self {
            lens,
            size,
            turn,
            turned,
            moved: Vec::new(),
            steady: 0,
            is_any_moved: false,
            is_confirmed,
        };
        turns.compare_with(0);
        turns.compare_with(turns.steadiest()?);
        turns.is_any_moved = (doubts.iter().enumerate())
            .any(|(frame, doubt)| turns.moved(frame) > HARDLY_MOVED.max(SURELY * doubt));
        Some(turns)
    }

    /// Counts all turns from where the camera pointed in this frame.
    fn compare_with(&mut self, steady: usize) {
        let from = self.turned[steady];
        for turned in &mut self.turned {
            *turned = turn_between(from, *turned);
        }
        let side = [self.size.0, self.size.1].map(|side| side as f64);
        let moved = |turned: &Rotation| {
            let after = worst_places(side).map(|place| {
                let after = place_after(&self.lens, place, *turned).unwrap_or(place);
                [0, 1].map(|side| after[side] - place[side])
            });
            after.collect()
        };
        self.moved = self.turned.iter().map(moved).collect();
        self.steady = steady;
    }

    /// How far the picture moved from one frame to another, in pixels at its worst place.
    fn apart(&self, a: usize, b: usize) -> f64 {
        let places = self.moved[a].iter().zip(&self.moved[b]);
        let far = places.map(|(&a, &b)| distance(a, b));
        far.fold(0.0, f64::max)
    }

    /// The frame that most others can be turned back to while they stay as they are. If the camera sank all night, one is as
    /// good as another. From one in the middle, less of the edge is lost.
    fn steadiest(&self) -> Option<usize> {
        /// So large a part of the most frames that can stay as they are is nearly as good.
        const ENOUGH: f64 = 0.8;
        let count = self.turned.len();
        // For each frame, how many others hardly differ from it, and how far away the furthest is.
        let others: Vec<_> = (0..count)
            .into_par_iter()
            .map(|frame| {
                let others = (0..count).map(|other| self.apart(frame, other));
                others.fold((0, 0.0), |(still, furthest), apart| {
                    let is_still = usize::from(apart <= HARDLY_MOVED);
                    (still + is_still, f64::max(furthest, apart))
                })
            })
            .collect();
        let most = others.iter().map(|(still, _)| *still).max()?;
        let is_enough = |&frame: &usize| others[frame].0 as f64 >= ENOUGH * most as f64;
        let enough = (0..count).filter(is_enough);
        enough.min_by(|&a, &b| others[a].1.total_cmp(&others[b].1))
    }

    /// How far a frame is from the steady ones, in pixels at its worst place.
    fn moved(&self, frame: usize) -> f64 {
        self.apart(self.steady, frame)
    }

    /// Whether a frame has to be turned back.
    pub fn is_moved(&self, frame: usize) -> bool {
        self.is_any_moved() && self.moved(frame) > HARDLY_MOVED
    }

    /// Whether the camera surely moved at all. A steady one can seem to move by as much as the engine may be mistaken. But if
    /// it surely moved, all frames are turned back to where they most likely were: if some of them stayed because that is less
    /// clear, all trails would have a step there.
    pub fn is_any_moved(&self) -> bool {
        self.is_any_moved
    }

    /// Where something that is at a place in a frame is after the frame is turned back. Both are in the upright picture.
    pub fn straightened(&self, frame: usize, place: [f64; 2]) -> [f64; 2] {
        if !self.is_moved(frame) {
            return place;
        }
        let back = self.turned[frame].map(|part| -part);
        place_after(&self.lens, place, back).unwrap_or(place)
    }

    /// How to turn a frame back. `None` if it stays as it is.
    pub fn shifts(&self, frame: usize) -> Option<Shifts> {
        let turned = self.turned[frame];
        self.is_moved(frame).then(|| {
            Shifts::new(self.size, self.turn, |place| {
                place_after(&self.lens, place, turned)
            })
        })
    }

    /// The stars of all frames after these are turned back.
    fn straightened_stars(&self, stars: &[&[Star]]) -> Vec<Vec<Star>> {
        let frames = stars.iter().enumerate();
        frames
            .map(|(frame, stars)| self.straightened_all(frame, stars))
            .collect()
    }

    /// Stars at the places where one frame shows them, at those where the steady one does.
    fn as_it_shows_them(&self, frame: usize, stars: &[Vec<Star>]) -> Vec<Vec<Star>> {
        let stars = stars.iter();
        stars
            .map(|stars| self.straightened_all(frame, stars))
            .collect()
    }

    fn straightened_all(&self, frame: usize, stars: &[Star]) -> Vec<Star> {
        let straightened = |star: &Star| Star {
            place: self.straightened(frame, star.place),
            ..*star
        };
        stars.iter().map(straightened).collect()
    }

    /// How far a frame is from where others say that it is, in pixels at its worst place, whichever frame is the steady one.
    pub fn furthest_from(&self, other: &Self) -> f64 {
        let side = [self.size.0, self.size.1].map(|side| side as f64);
        let from = other.turned[self.steady];
        let apart = self.turned.iter().zip(&other.turned).flat_map(|(a, b)| {
            let b = turn_between(from, *b);
            worst_places(side).filter_map(move |place| {
                let there = place_after(&self.lens, place, *a)?;
                Some(distance(there, place_after(&other.lens, place, b)?))
            })
        });
        apart.fold(0.0, f64::max)
    }

    /// The part of the upright picture that all frames show after they are turned back.
    fn shared_part(&self) -> Option<Part> {
        /// So many places on each side of the picture are looked at.
        const PLACES: usize = 33;
        let last = [self.size.0, self.size.1].map(|side| side as f64 - 1.0);
        let (mut from, mut to) = ([0.0_f64; 2], last);
        for frame in (0..self.turned.len()).filter(|&frame| self.is_moved(frame)) {
            for place in 0..PLACES {
                let part = place as f64 / (PLACES - 1) as f64;
                for side in 0..2 {
                    let on_edge = |at: f64| {
                        let mut place = [0.0; 2];
                        place[side] = at;
                        place[1 - side] = part * last[1 - side];
                        self.straightened(frame, place)[side]
                    };
                    from[side] = from[side].max(on_edge(0.0));
                    to[side] = to[side].min(on_edge(last[side]));
                }
            }
        }
        let [left, top] = from.map(|from| from.ceil() as usize);
        let [right, bottom] = to.map(|to| to.floor().max(0.0) as usize);
        let part = Part {
            left,
            top,
            width: (right + 1).saturating_sub(left).max(1),
            height: (bottom + 1).saturating_sub(top).max(1),
        };
        ((part.width, part.height) != self.size).then_some(part)
    }

    /// The two of these frames between which the picture moved the furthest.
    fn widest(&self, frames: Range<usize>) -> Option<[usize; 2]> {
        let end = frames.end;
        let pairs = frames.flat_map(|from| (from + 1..end).map(move |to| [from, to]));
        pairs.max_by(|&[a, b], &[c, d]| self.apart(a, b).total_cmp(&self.apart(c, d)))
    }

    /// Whether a movement of less than a pixel was a bump, and between which two frames. It was one if most of it happened
    /// at once.
    fn small_move(&self, [from, to]: [usize; 2]) -> ([usize; 2], MoveKind) {
        let steps = (from + 1..=to).map(|frame| [frame - 1, frame]);
        let largest =
            steps.max_by(|&[a, b], &[c, d]| self.apart(a, b).total_cmp(&self.apart(c, d)));
        match largest {
            Some([a, b]) if 2.0 * self.apart(a, b) > self.apart(from, to) => {
                ([a, b], MoveKind::Bump)
            }
            _ => ([from, to], MoveKind::Drift),
        }
    }

    /// The frames before which the picture moved all of a sudden.
    fn bumps(&self) -> Vec<usize> {
        let sudden: Vec<_> = (1..self.turned.len())
            .filter(|&frame| self.apart(frame - 1, frame) > SUDDEN)
            .collect();
        let rows = sudden.chunk_by(|&frame, &next| next == frame + 1);
        rows.flat_map(|row| self.bumps_in_a_row(row)).collect()
    }

    /// Which of the large steps before some frames in a row are bumps, and not a part of one faster movement.
    fn bumps_in_a_row(&self, row: &[usize]) -> Vec<usize> {
        /// So many in a row are one movement that takes a while,
        const IN_A_ROW: usize = 3;
        /// if each of them is at most this part of the whole way. When a camera shakes, they don't lead anywhere.
        const LARGEST: f64 = 0.5;
        if row.len() < IN_A_ROW {
            return row.to_vec();
        }
        let step = |frame: usize| self.apart(frame - 1, frame);
        let largest = (0..row.len()).max_by(|&a, &b| step(row[a]).total_cmp(&step(row[b])));
        let ahead = self.apart(row[0] - 1, row[row.len() - 1]);
        match largest {
            // Somebody can bump into a tripod that sinks.
            Some(largest) if step(row[largest]) > LARGEST * ahead => {
                let mut bumps = self.bumps_in_a_row(&row[..largest]);
                bumps.push(row[largest]);
                bumps.extend(self.bumps_in_a_row(&row[largest + 1..]));
                bumps
            }
            _ => Vec::new(),
        }
    }

    /// Finds the slow movements in some frames, the largest one first.
    fn find_drifts(&self, frames: Range<usize>, found: &mut Vec<([usize; 2], MoveKind)>) {
        let widest = self.widest(frames.clone());
        let Some(widest) = widest.filter(|&[from, to]| self.apart(from, to) > SUDDEN) else {
            return;
        };
        let [from, to] = self.without_rest(widest);
        found.push(([from, to], MoveKind::Drift));
        self.find_drifts(frames.start..from + 1, found);
        self.find_drifts(to..frames.end, found);
    }

    /// When a slow movement between two frames started and stopped, if the camera stood still at first or in the end.
    fn without_rest(&self, [from, to]: [usize; 2]) -> [usize; 2] {
        /// Closer than this to where it stood, in pixels, nobody can tell whether it moves already.
        const RESTS: f64 = 0.25;
        let left = (from..to).find(|&frame| self.apart(from, frame + 1) > RESTS);
        let arrived = (from..to).rfind(|&frame| self.apart(frame, to) > RESTS);
        let (Some(left), Some(arrived)) = (left, arrived.map(|frame| frame + 1)) else {
            return [from, to];
        };
        // It started earlier than that, by as long as it takes to get so far.
        let speed = self.apart(left, arrived) / (arrived - left) as f64;
        let earlier = (RESTS / speed).round() as usize;
        [
            left.saturating_sub(earlier).max(from),
            (arrived + earlier).min(to),
        ]
    }

    /// What the report says. `names` are those of the frames' files.
    pub fn report(&self, names: &[String]) -> CameraMovement {
        let count = self.turned.len();
        let mut found = Vec::new();
        if self.is_any_moved() {
            let bumps = self.bumps();
            found.extend(
                bumps
                    .iter()
                    .map(|&frame| ([frame - 1, frame], MoveKind::Bump)),
            );
            let starts = std::iter::once(0).chain(bumps.iter().copied());
            let ends = bumps.iter().copied().chain([count]);
            for (start, end) in starts.zip(ends) {
                self.find_drifts(start..end, &mut found);
            }
            // Frames were turned back for less than that, so say at least when it moved the most.
            if found.is_empty() {
                found.extend(
                    self.widest(0..count)
                        .map(|between| self.small_move(between)),
                );
            }
            found.sort_by_key(|(between, _)| *between);
        }
        let name = |frame: usize| names[frame].clone();
        CameraMovement {
            moves: (found.into_iter())
                .map(|([from, to], kind)| CameraMove {
                    between: [name(from), name(to)],
                    pixels: self.apart(from, to),
                    kind,
                })
                .collect(),
            moved_pixels: (0..count).map(|frame| self.moved(frame)).collect(),
            straightened: (0..count)
                .filter(|&frame| self.is_moved(frame))
                .map(name)
                .collect(),
            cropped_to: self.shared_part(),
        }
    }
}

/// How the camera had turned in each frame by the land alone, and how exactly that is known, in pixels. `axes` come with how
/// many pixels a turn about them moves the picture. Where the land doesn't tell, the camera is where it was before.
fn by_land(
    land: &[Option<(Turned, f64)>],
    axes: [(Rotation, f64); 3],
) -> (Vec<Rotation>, Vec<f64>) {
    let mut last = land.iter().flatten().next();
    let mut turned = Vec::new();
    let mut doubts = Vec::new();
    for land in land {
        last = land.as_ref().or(last);
        let (by, doubt) = last.map_or(([0.0; 3], 0.0), |(turned, doubt)| {
            let doubts = axes.map(|(axis, pixels)| pixels * turned.doubt(axis));
            (turned.by, doubts.into_iter().fold(*doubt, f64::hypot))
        });
        turned.push(by);
        doubts.push(doubt);
    }
    (turned, doubts)
}

/// Three directions at right angles, the first of which is that of the pole.
///
/// If the time of a frame is a little wrong, all its stars are turned about the pole. So this turn is the one that the
/// stars show the least exactly, and it has to be told from the others.
fn axes(pole: [f64; 3]) -> [Rotation; 3] {
    let pole = unit(pole).unwrap_or([0.0, 0.0, 1.0]);
    let start = if pole[0].abs() < 0.7 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let second = unit(cross(pole, start)).unwrap_or(start);
    [pole, second, cross(pole, second)]
}

/// So many stars of a frame are compared with the next one.
const COMPARED: usize = 500;

/// So far from where it is expected a star can be, in pixels.
const REACH: f64 = 6.0;

/// The stars that move, and the sky model that says where they have to be.
struct FollowedStars<'a> {
    model: &'a SkyModel,
    /// How the camera had turned in each frame, as far as that is known already.
    turned: Vec<Rotation>,
    /// How far it usually turns from one frame to the next, in radians.
    usual_turn: f64,
    frames: Vec<Stars>,
}

impl<'a> FollowedStars<'a> {
    fn new(stars: &[&[Star]], model: &'a SkyModel, known: Option<&CameraTurns>) -> Self {
        let turns = model
            .turned_degrees
            .windows(2)
            .map(|pair| pair[1] - pair[0]);
        let usual_turn = median(turns).unwrap_or(0.0).to_radians().max(1e-9);
        Self {
            model,
            turned: known.map_or(vec![[0.0; 3]; stars.len()], |known| known.turned.clone()),
            usual_turn,
            frames: without_those_that_stand_still(stars, usual_turn),
        }
    }

    /// Where a star that is at this place in the frame before has to be, if the camera stood still in between. A camera that
    /// was bumped sees the sky turn about another place than before.
    fn next_place(&self, place: [f64; 2], frame: usize) -> Option<[f64; 2]> {
        let before = frame - 1;
        let turned = self.turned[before];
        let steady = place_after(&self.model.lens, place, turned.map(|part| -part))?;
        let after = self.model.way_of(steady, before)(frame)?;
        place_after(&self.model.lens, after, turned)
    }

    /// For each frame, whether the step before it is as long as usual by the camera's clock. Where only the stars or nobody
    /// can tell how long a step was, they don't tell how the camera turned about their pole.
    fn known_steps(&self, names: &[String]) -> Vec<bool> {
        /// A step that differs more than this from the usual one, in seconds, is a pause.
        const PAUSE: f64 = 2.0;
        let turns = &self.model.turned_degrees;
        let is_known = |(frame, name): (usize, &String)| {
            let Some(before) = frame.checked_sub(1) else {
                return false;
            };
            let step = (turns[frame] - turns[before]).to_radians();
            let is_usual = (step - self.usual_turn).abs() < PAUSE * RADIANS_PER_SECOND;
            let mut assumed = self.model.unconfirmed_steps.iter();
            is_usual && !assumed.any(|step| step.between[1] == *name)
        };
        names.iter().enumerate().map(is_known).collect()
    }

    /// For each frame, whether nobody knows how the camera turned before it although there are enough stars to tell: it
    /// turned too far for them. With few stars, such as behind clouds, there is no reason to think that it moved.
    fn lost_steps(&self, steps: &[Option<Turned>]) -> Vec<bool> {
        /// So large a part of the usual number of stars is enough.
        const ENOUGH: f64 = 0.5;
        let count = |frame: usize| self.frames[frame].places.len() as f64;
        let followed = (0..steps.len()).filter(|&frame| steps[frame].is_some());
        let usual = median(followed.map(count)).unwrap_or(f64::INFINITY);
        let has_stars = |frame: usize| count(frame) > ENOUGH * usual;
        (0..steps.len())
            .map(|frame| {
                frame > 0 && steps[frame].is_none() && has_stars(frame - 1) && has_stars(frame)
            })
            .collect()
    }

    /// The places of a frame's stars that were there in the frame before it too, and some on their way from there.
    fn seen_in(&self, frame: usize) -> Vec<[f64; 2]> {
        /// So close to where the sky model expects it, it is the same star, even after a small movement.
        const CLOSE: f64 = 3.0;
        /// With so many steps, no patch that the star passes on its way is left out.
        const ON_THE_WAY: usize = 4;
        let Some(before) = frame.checked_sub(1) else {
            return Vec::new();
        };
        let stars = self.frames[before].places.iter();
        let seen = stars.filter_map(|&star| {
            let expected = self.next_place(star, frame)?;
            let (seen, _) = self.frames[frame].nearest(expected, CLOSE)?;
            let seen = self.frames[frame].places[seen];
            Some((0..=ON_THE_WAY).map(move |part| {
                let part = part as f64 / ON_THE_WAY as f64;
                [0, 1].map(|side| star[side] + part * (seen[side] - star[side]))
            }))
        });
        seen.flatten().collect()
    }

    /// How the camera turned before a frame since the one before that. `by_land` is what the land says about it, if it
    /// says anything.
    fn step_to(&self, frame: usize, by_land: Option<Rotation>) -> Option<Turned> {
        let steps = [Some([0.0; 3]), by_land].into_iter().flatten();
        let steps = steps.filter_map(|about| self.step_near(frame, about));
        steps
            .rev()
            .max_by_key(|(_, close)| *close)
            .map(|(step, _)| step)
    }

    /// Whether what looks like stars is on the land: then it is where it was in the frame before, and not where the sky and
    /// this turn of the camera would take it. In the dusk, there can be more of that than of real stars. If the turn just
    /// undoes what the sky does, it is at both places, and that says nothing for the turn.
    fn stay_where_they_are(&self, frame: usize, turned: Rotation) -> bool {
        /// Stars that hardly move say nothing about it, in pixels.
        const MOVES: f64 = 1.0;
        /// So close to a place, a star is there.
        const CLOSE: f64 = 1.5;
        let before = frame - 1;
        let (mut stay, mut go) = (0, 0);
        for &star in self.frames[before].places.iter().take(COMPARED) {
            let Some(by_sky) = self.next_place(star, frame) else {
                continue;
            };
            let Some(expected) = place_after(&self.model.lens, by_sky, turned) else {
                continue;
            };
            // Without the turn of the camera, or a turn that undoes what the sky does would hide what stays.
            let way = distance(star, by_sky);
            if way > MOVES {
                let is_at = |place| {
                    let near = self.frames[frame].nearest(place, CLOSE.min(way / 2.0));
                    near.is_some()
                };
                if is_at(star) {
                    stay += 1;
                } else if is_at(expected) {
                    go += 1;
                }
            }
        }
        stay > go
    }

    /// How the camera turned since the frame before, if that is about as much as `about`, and how many stars fit. `None` if
    /// too few do.
    fn step_near(&self, frame: usize, about: Rotation) -> Option<(Turned, usize)> {
        /// Among fewer stars, a few that fit by chance could decide.
        const FEWEST: usize = 12;
        /// So close to each other, two places are the same one.
        const SAME: f64 = 0.7;
        /// Stars are never found more exactly than this, and if they fit worse than that, they are others, in pixels.
        const EXACTLY: f64 = 0.1;
        const BADLY: f64 = 1.0;
        /// After a long pause they fit worse, by so large a part of their way, because the sky model is never quite right.
        /// But other stars would fit about as badly as this, in pixels.
        const OF_WAY: f64 = 1e-3;
        const OTHERS: f64 = 2.0;
        /// So close to its place, a star fits.
        const CLOSE: f64 = 1.5;
        let lens = &self.model.lens;
        let before = frame - 1;
        let pairs = self.frames[before]
            .places
            .iter()
            .take(COMPARED)
            .filter_map(|&star| {
                let expected = self.next_place(star, frame)?;
                let near = place_after(lens, expected, about)?;
                let (seen, _) = self.frames[frame].nearest(near, REACH)?;
                let seen = self.frames[frame].places[seen];
                // Lit rocks and lamps can look like stars, but they don't move.
                let stands_still = distance(star, expected) > 2.0 * SAME
                    && self.frames[before].nearest(seen, SAME).is_some();
                if stands_still {
                    return None;
                }
                let moves = moves(lens, expected)?;
                // As if it moved by exactly so many times as much if the camera turned so many times as far.
                Some([0, 1].map(|side| Clue {
                    moves: moves[side],
                    off: seen[side] - near[side] + dot(moves[side], about),
                    doubt: BADLY,
                    trust: 1.0,
                }))
            });
        let mut clues: Vec<_> = pairs.flatten().collect();
        if clues.len() < 2 * FEWEST {
            return None;
        }
        for _ in 0..3 {
            let turned = fit(&clues)?.by;
            let misses = clues
                .iter()
                .map(|clue| (clue.off - dot(clue.moves, turned)).abs());
            let doubt = (SIGMA * median(misses)?).max(EXACTLY);
            clues.iter_mut().for_each(|clue| clue.doubt = doubt);
        }
        let stars = self.frames[before].places.iter().take(COMPARED);
        let way = stars.filter_map(|&star| Some(distance(star, self.next_place(star, frame)?)));
        let badly = (BADLY + OF_WAY * median(way)?).min(OTHERS);
        if clues[0].doubt > badly {
            return None;
        }
        let turned = fit(&clues)?;
        let close = clues
            .iter()
            .filter(|clue| (clue.off - dot(clue.moves, turned.by)).abs() < CLOSE)
            .count();
        // If most of them are somewhere else, these aren't the same stars.
        let is_sky = 2 * close > clues.len() && !self.stay_where_they_are(frame, turned.by);
        is_sky.then_some((turned, close))
    }
}

/// Less than this from one frame to the next, in pixels, isn't sudden.
const SUDDEN: f64 = 1.0;

/// More than so many sigmas are no mistake.
const SURELY: f64 = 3.0;

/// That is how fast slow movement is at most, in pixels for each frame. The stars don't notice it. If a camera moves faster,
/// every single frame is blurred.
const SLOW: f64 = 1.0;

/// How far the camera had turned about one axis, by the land and by the stars, in pixels at the worst place.
struct AboutAxis {
    /// How far the sky turns about this axis from one frame to the next, in pixels.
    sky: f64,
    /// In each frame, and how exactly that is known.
    land: Vec<Option<(f64, f64)>>,
    /// From the frame before each one, and how exactly that is known.
    steps: Vec<Option<(f64, f64)>>,
    /// Whether nobody knows how far it turned since the frame before, and it can be far.
    is_lost: Vec<bool>,
}

impl AboutAxis {
    /// A turn about this axis moves the picture by so many pixels.
    fn about(
        axis: Rotation,
        pixels: f64,
        land: &[Option<(Turned, f64)>],
        steps: &[Option<Turned>],
        is_lost: &[bool],
    ) -> Self {
        let known = |turned: &Turned| (pixels * dot(turned.by, axis), pixels * turned.doubt(axis));
        let by_land = |(turned, common): &(Turned, f64)| {
            let (way, doubt) = known(turned);
            (way, doubt.hypot(*common))
        };
        Self {
            sky: 0.0,
            land: (land.iter().map(|land| land.as_ref().map(by_land))).collect(),
            steps: (steps.iter().map(|step| step.as_ref().map(known))).collect(),
            is_lost: is_lost.to_vec(),
        }
    }

    /// Prepares the way about the sky's pole, for which a wrong time looks just like a turn of the camera. `others` are the
    /// ways about the other two axes.
    fn doubt_times(
        &mut self,
        pixels: f64,
        usual_turn: f64,
        is_time_known: &[bool],
        others: [&Self; 2],
    ) {
        /// The camera's clock only has whole seconds, and the stars make up for that. So in each frame, the turn is
        /// typically off by so many seconds. That doesn't add up from frame to frame.
        const CLOCK: f64 = 0.3;
        self.sky = pixels * usual_turn;
        for (_, doubt) in self.land.iter_mut().flatten() {
            *doubt = doubt.hypot(pixels * CLOCK * RADIANS_PER_SECOND);
        }
        for frame in (0..self.steps.len()).filter(|&frame| !is_time_known[frame]) {
            self.steps[frame] = None;
            // A camera that turned about the other axes hardly did it about those alone.
            let aside = others.map(|way| way.steps[frame].map_or(0.0, |(step, _)| step));
            self.is_lost[frame] |= aside[0].hypot(aside[1]) > HARDLY_MOVED;
        }
    }

    /// Whether the land moved about as the stars say, from one frame to the next. If it steadily moves in another way, what
    /// was taken for land is something else, such as faint stars that turn with the sky, or clouds.
    fn is_plausible(&self) -> bool {
        // No single patch may show clearly that it turns with the sky, but then all of them together do.
        let step = median((1..self.land.len()).filter_map(|frame| self.step_by_land(frame)));
        if self.sky > 0.0 && step.is_some_and(|step| step.abs() > self.sky / 2.0) {
            return false;
        }
        let apart: Vec<_> = self
            .steps_of_both()
            .map(|(land, stars)| land - stars)
            .collect();
        let Some(steady) = median(apart.iter().copied()) else {
            return true;
        };
        let scatter = median(apart.iter().map(|apart| (apart - steady).abs())).unwrap_or(0.0);
        let doubt = SIGMA * scatter / (apart.len() as f64).sqrt();
        steady.abs() < SLOW.hypot(SURELY * doubt)
    }

    /// Whether the land hardly moves from most frames to the next. If it does, it isn't land, but maybe clouds.
    fn is_mostly_still(&self) -> bool {
        let steps = (1..self.land.len()).filter_map(|frame| self.step_by_land(frame));
        median(steps).is_some_and(|step| step.abs() < SLOW)
    }

    /// How far the camera turned from one frame to the next by the land and by the stars, wherever both tell.
    fn steps_of_both(&self) -> impl Iterator<Item = (f64, f64)> {
        (1..self.land.len())
            .filter_map(|frame| Some((self.step_by_land(frame)?, self.steps[frame]?.0)))
    }

    fn step_by_land(&self, frame: usize) -> Option<f64> {
        Some(self.land[frame]?.0 - self.land[frame - 1]?.0)
    }

    /// The way that agrees with both, frame by frame, and how exactly it is known (sigmas).
    ///
    /// It is found step by step from a first guess, and never gets past land that seems to be somewhere else in many frames
    /// in a row, as when cars light it up. So it is looked for from two guesses.
    fn find(&self) -> Vec<(f64, f64)> {
        let guesses = [self.near_the_land(), self.along_the_stars()];
        let ways = guesses.map(|guess| self.find_from(guess));
        let [near, along] = ways;
        let best = if along.1 < near.1 { along } else { near };
        best.0
    }

    /// The way that agrees with both, close to a first guess, and how badly it does.
    fn find_from(&self, mut way: Vec<f64>) -> (Vec<(f64, f64)>, f64) {
        const ROUNDS: usize = 60;
        const DONE: f64 = 1e-3;
        /// How much more the stars leave out from one frame to the next, at most, in pixels: slow movement starts slowly.
        const SLOWLY: f64 = 0.002;
        /// Without stars, the camera is taken to stand still, within about so many pixels.
        const STILL: f64 = 0.15;
        /// It can be anywhere, in pixels.
        const LOST: f64 = 1e4;
        /// So many sigmas away, the land counts half as much, and so do the stars.
        const FAR: f64 = 2.0;
        /// But the many stars of the sky don't miss a bump together.
        const VERY_FAR: f64 = 6.0;
        let count = self.land.len();
        let (by_land, by_stars) = self.doubts();
        let weight = |miss: f64, doubt: f64, far: f64| {
            1.0 / (doubt.powi(2) * (1.0 + (miss / doubt / far).powi(2)))
        };
        // How much a miss costs if it has this weight.
        let cost = |miss: f64, doubt: f64, far: f64| {
            (1.0 + (miss / doubt / far).powi(2)).ln() * far.powi(2)
        };
        // What the stars leave out of each step.
        let mut slow = vec![0.0; count];
        let mut certain = Vec::new();
        let mut costs = 0.0;
        for _ in 0..ROUNDS {
            costs = 0.0;
            // The unknown numbers take turns: how far the camera had turned in a frame, and what the stars leave out of the
            // step after it.
            let mut rows = vec![[0.0; 3]; 2 * count - 1];
            let mut results = vec![0.0; 2 * count - 1];
            for (frame, land) in self.land.iter().enumerate() {
                if let Some((land, doubt)) = land {
                    let (miss, doubt) = (land - way[frame], doubt.hypot(by_land));
                    costs += cost(miss, doubt, FAR);
                    let weight = weight(miss, doubt, FAR);
                    rows[2 * frame][2] += weight;
                    results[2 * frame] += weight * land;
                }
                let Some(before) = frame.checked_sub(1) else {
                    continue;
                };
                let (step, doubt, far, left_out) = match self.steps[frame] {
                    Some((step, doubt)) => (step, doubt.hypot(by_stars), VERY_FAR, 1.0),
                    None if self.is_lost[frame] => (0.0, LOST, FAR, 0.0),
                    None => (0.0, STILL, FAR, 0.0),
                };
                let miss = way[frame] - way[before] - left_out * slow[frame] - step;
                costs += cost(miss, doubt, far) + (slow[frame] / SLOW).powi(2);
                let weight = weight(miss, doubt, far);
                let (then, between, now) = (2 * before, 2 * frame - 1, 2 * frame);
                rows[then][2] += weight;
                rows[now][2] += weight;
                rows[now][0] -= weight;
                rows[between][2] += weight * left_out + 1.0 / SLOW.powi(2);
                rows[between][1] += weight * left_out;
                rows[now][1] -= weight * left_out;
                results[then] -= weight * step;
                results[now] += weight * step;
                results[between] -= weight * left_out * step;
                if frame > 1 {
                    costs += ((slow[frame] - slow[before]) / SLOWLY).powi(2);
                    let weight = 1.0 / SLOWLY.powi(2);
                    rows[between][2] += weight;
                    rows[between - 2][2] += weight;
                    rows[between][0] -= weight;
                }
            }
            let solved = solve_chain(&rows, &results);
            let change = (0..count).map(|frame| (solved[2 * frame] - way[frame]).abs());
            let change = change.fold(0.0, f64::max);
            (0..count).for_each(|frame| way[frame] = solved[2 * frame]);
            (1..count).for_each(|frame| slow[frame] = solved[2 * frame - 1]);
            certain = rows;
            if change < DONE {
                break;
            }
        }
        // The inverse of these equations is the covariance.
        let doubt = |frame: usize| {
            let mut one = vec![0.0; certain.len()];
            one[2 * frame] = 1.0;
            solve_chain(&certain, &one)[2 * frame].max(0.0).sqrt()
        };
        let known = (0..count).map(|frame| (way[frame], doubt(frame)));
        (known.collect(), costs)
    }

    /// How exactly the land shows where the camera is in a frame, and the stars how far it turned from one to the next. A
    /// sigma for each, in pixels.
    fn doubts(&self) -> (f64, f64) {
        /// They are never more exact than this.
        const LEAST: f64 = 0.05;
        /// So many steps that both show are enough to compare them.
        const ENOUGH: usize = 8;
        let of_both: Vec<_> = self.steps_of_both().collect();
        let variance = |values: &dyn Fn(usize) -> f64, count: usize| {
            let middle = median((0..count).map(values)).unwrap_or(0.0);
            let away = median((0..count).map(|n| (values(n) - middle).abs()));
            (SIGMA * away.unwrap_or(0.0)).powi(2)
        };
        if of_both.len() < ENOUGH {
            let steps: Vec<_> = (1..self.land.len())
                .filter_map(|frame| self.step_by_land(frame))
                .collect();
            let of_land = variance(&|n| steps[n], steps.len());
            return ((of_land / 2.0).sqrt().max(LEAST), LEAST);
        }
        // What both show is real, and what only one of them shows is its mistake.
        let count = of_both.len();
        let of_land = variance(&|n| of_both[n].0, count);
        let of_stars = variance(&|n| of_both[n].1, count);
        let apart = variance(&|n| of_both[n].0 - of_both[n].1, count);
        let in_land = ((of_land - of_stars + apart) / 2.0).max(0.0);
        let in_stars = ((of_stars - of_land + apart) / 2.0).max(0.0);
        // A step on the land has the mistakes of two frames.
        (
            (in_land / 2.0).sqrt().max(LEAST),
            in_stars.sqrt().max(LEAST),
        )
    }

    /// Where the camera is if it turned from frame to frame as the stars say. All frames that they link together say where it
    /// started.
    fn along_the_stars(&self) -> Vec<f64> {
        let count = self.land.len();
        let mut way: Vec<f64> = Vec::with_capacity(count);
        let mut first = 0;
        for frame in 0..count {
            let step = self.steps[frame].filter(|_| frame > first);
            way.push(step.map_or(0.0, |(step, _)| way[frame - 1] + step));
            let ends = frame + 1 == count || self.steps[frame + 1].is_none();
            if ends {
                let linked = first..frame + 1;
                let off = median(
                    linked
                        .clone()
                        .filter_map(|frame| Some(self.land[frame]?.0 - way[frame])),
                );
                // Without any land, it is where it was before.
                let before = first.checked_sub(1).map_or(0.0, |before| way[before]);
                let off = off.unwrap_or(before);
                way[linked].iter_mut().for_each(|way| *way += off);
                first = frame + 1;
            }
        }
        way
    }

    /// Where the camera is by the land, frame by frame. If one frame is far off, the stars say whether that is a mistake.
    fn near_the_land(&self) -> Vec<f64> {
        /// So many frames before and after one are enough that a single wrong one doesn't matter.
        const AROUND: usize = 4;
        let count = self.land.len();
        let usual: Vec<_> = (0..count)
            .map(|frame| {
                let near = |away: usize| {
                    let near = frame.saturating_sub(away)..(frame + away + 1).min(count);
                    median(near.filter_map(|frame| Some(self.land[frame]?.0)))
                };
                let mut away = AROUND;
                while near(away).is_none() && away < count {
                    away *= 2;
                }
                near(away).unwrap_or(0.0)
            })
            .collect();
        let own = |frame: usize| self.land[frame].map_or(usual[frame], |(land, _)| land);
        (0..count)
            .map(|frame| {
                let off = |way: &dyn Fn(usize) -> f64| -> f64 {
                    let steps = [frame, frame + 1]
                        .into_iter()
                        .filter(|&to| to > 0 && to < count);
                    let steps = steps.filter_map(|to| Some((to, self.steps[to]?.0)));
                    steps
                        .map(|(to, step)| (way(to) - way(to - 1) - step).abs())
                        .sum()
                };
                let around = |frame: usize| usual[frame];
                if off(&own) < off(&around) {
                    own(frame)
                } else {
                    around(frame)
                }
            })
            .collect()
    }
}
