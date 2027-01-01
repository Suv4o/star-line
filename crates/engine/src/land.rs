//! Measures on steady parts of the land how far the camera turned in each frame.
//!
//! 1. The land is looked at in small patches. Those that moving stars pass are sky.
//! 2. The frame that is most like all others says what the land looks like, with some that are close to it.
//! 3. For each frame, every patch tells how far it moved, and all of them together how the camera turned. Patches that
//!    disagree with the others count little.
//! 4. Over the whole night, the patches differ a lot in how steady they are. Rocks agree with each other to a fraction of a
//!    pixel. Waves, leaves in the wind and moving shadows don't, so they hardly count.

use libraw::Turn;
use rayon::prelude::*;

use crate::camera::{self, Clue, Rotation, SIGMA, Turned};
use crate::least_squares::inverse;
use crate::lens::{Lens, dot};
use crate::picture::turned_size;
use crate::relief::{Relief, unlimited};
use crate::sky_model::median;
use crate::stars;

/// How many cells wide and high a patch is.
const PATCH: usize = 16;

/// A patch has to look so much like it usually does to say how the camera turned. 1 is exactly alike, and 0 not at all.
const ALIKE: f64 = 0.3;

/// The land can look a little like itself further away, such as a fence. So another turn of the camera, such as that of the
/// frame next to it, only counts if the land looks so many times more like itself with it.
const CLEARLY: f64 = 1.2;

/// With fewer patches, one wrong one could decide.
const FEWEST: usize = 8;

/// How far a patch is off is only known to about this part of a pixel, however much relief it has.
const HARDLY: f64 = 0.15;

struct Patch {
    /// Its first cell.
    left: usize,
    top: usize,
    /// Its middle in the upright picture, in pixels.
    place: [f64; 2],
    /// How far that moves to the right, and how far down, for a small turn about each of the three directions.
    moves: [[f64; 3]; 2],
}

/// What a patch usually looks like.
struct UsualLook {
    /// The relief of each of its cells, how it changes from cell to cell to the right and down, and 1.
    shapes: Vec<[f32; 4]>,
    /// The sums of the products of any two of these numbers.
    products: [[f64; 4]; 4],
    /// The inverse of these sums.
    inverse: [[f64; 4]; 4],
    /// The direction to the right and down in which its relief changes the most, and the one in which it changes the least.
    /// An edge hardly shows how far it moved along itself.
    directions: [[f64; 2]; 2],
    /// How strongly it changes in each of them.
    changes: [f64; 2],
}

/// How far a patch moved in a frame.
#[derive(Clone, Copy)]
struct Moved {
    /// To the right and down in the upright picture, in pixels.
    by: [f64; 2],
    /// Two directions at right angles in the upright picture, across the patch's edges and along them. They are the same in
    /// all frames.
    directions: [[f64; 2]; 2],
    /// How exactly it is known how far it moved in each of the two (sigmas).
    doubt: [f64; 2],
    /// How much it looks like it usually does.
    alike: f64,
}

/// How a patch moved all night, in its two directions.
struct Followed {
    /// How far for a small turn of the camera about each of the three directions.
    moves: [[f64; 3]; 2],
    /// How far in each frame, and how exactly that is known (a sigma), in pixels.
    seen: Vec<Option<[(f64, f64); 2]>>,
    /// How exactly that is known in most frames.
    doubt: [f64; 2],
}

/// A frame whose camera had turned about like this, and how far each patch moved in it.
struct Surveyed {
    about: Rotation,
    moved: Vec<Option<Moved>>,
}

/// All that is needed to look at a frame.
struct Survey<'a> {
    reliefs: &'a [&'a Relief],
    lens: Lens,
    /// The size of the picture as it was taken.
    size: (f64, f64),
    turn: Turn,
    patches: Vec<Patch>,
}

/// For each frame, how everything in the picture turned about the lens, and how far all of the land together can seem to have
/// moved without that, in pixels (a sigma). A frame is `None` if the land doesn't tell, and everything is if there is too
/// little steady land.
///
/// `starry` says where moving stars are in each frame, in the upright picture, which is so many pixels wide and high.
/// `sky_step` says how far the sky moves at a place from the frame before one to that one. `idea` is about how the
/// camera had turned in each frame, if anybody knows already.
pub(crate) fn how_it_turned(
    reliefs: &[&Relief],
    starry: &[Vec<[f64; 2]>],
    sky_step: impl Fn([f64; 2], usize) -> Option<[f64; 2]> + Sync,
    idea: Option<&[Rotation]>,
    lens: Lens,
    size: (usize, usize),
    turn: Turn,
) -> Option<Vec<Option<(Turned, f64)>>> {
    /// So many frames next to the most usual one say what the land looks like at first, and later.
    const AT_FIRST: usize = 9;
    const LATER: usize = 25;
    let taken = turned_size(size, turn); // turning twice gives the size from before
    let mut survey = Survey {
        reliefs,
        lens,
        size: (taken.0 as f64, taken.1 as f64),
        turn,
        patches: Vec::new(),
    };
    survey.patches = survey.patches_without_stars(starry);
    let usual = survey.most_usual_frame()?;
    let still = vec![Some([0.0; 3]); reliefs.len()];
    // Without those from the other side of a bump.
    let alike = survey.those_alike(usual, survey.closest(usual, AT_FIRST, &still));
    let looks = survey.looks(&alike, &still);
    let since_usual = |frame: usize| {
        let idea = idea?;
        Some(camera::turn_between(idea[usual], idea[frame]))
    };
    let turned = (0..reliefs.len())
        .into_par_iter()
        .map(|frame| survey.turned(frame, &looks, since_usual(frame)))
        .collect();
    let turned = survey.as_next_to_it(turned, &looks);
    let found = survey.closest(usual, LATER, &turned);
    if found.is_empty() {
        return None;
    }
    let looks = survey.looks(&found, &turned);
    let moved: Vec<_> = (0..reliefs.len())
        .into_par_iter()
        .map(|frame| {
            let about = survey.settle(frame, &looks, turned[frame]?)?;
            let moved = survey.moved(frame, &looks, about);
            Some(Surveyed { about, moved })
        })
        .collect();
    let turned = survey.trust_the_steadiest(&moved, sky_step)?;
    let doubts = survey.doubts_by_light(&moved, &looks);
    let turned = turned.into_iter().zip(doubts);
    let known = turned.map(|(turned, doubt)| Some((turned?, doubt?)));
    Some(known.collect())
}

impl Survey<'_> {
    /// All patches that moving stars hardly ever pass.
    fn patches_without_stars(&self, starry: &[Vec<[f64; 2]>]) -> Vec<Patch> {
        /// One star in so many frames can be a mistake.
        const MISTAKES: usize = 50;
        let relief = self.reliefs[0];
        let [across, down] = [relief.across, relief.down].map(|cells| cells / PATCH);
        let points = (PATCH * relief.points) as f64;
        let mut frames_with_stars = vec![0; across * down];
        let mut last = vec![usize::MAX; across * down];
        for (frame, stars) in starry.iter().enumerate() {
            for &star in stars {
                let [x, y] = stars::as_taken(star, self.size, self.turn);
                let [x, y] = [x, y].map(|at| (at.max(0.0) / points) as usize);
                if x < across && y < down && last[y * across + x] != frame {
                    last[y * across + x] = frame;
                    frames_with_stars[y * across + x] += 1;
                }
            }
        }
        let most = starry.len() / MISTAKES;
        (0..across * down)
            .filter(|&patch| frames_with_stars[patch] <= most)
            .filter_map(|patch| {
                let (x, y) = (patch % across, patch / across);
                let middle = [x, y].map(|at| (at as f64 + 0.5) * points - 0.5);
                let place = stars::upright(middle, self.size, self.turn);
                Some(Patch {
                    left: x * PATCH,
                    top: y * PATCH,
                    place,
                    moves: camera::moves(&self.lens, place)?,
                })
            })
            .collect()
    }

    /// The frame whose land is the most like that of all others.
    fn most_usual_frame(&self) -> Option<usize> {
        /// So many frames all over the night are compared with each other.
        const COMPARED: usize = 24;
        let count = self.reliefs.len();
        let some: Vec<_> = (0..COMPARED.min(count))
            .map(|number| (2 * number + 1) * count / (2 * COMPARED.min(count)))
            .collect();
        let usual: Vec<_> = (some.par_iter())
            .map(|&frame| {
                let others = some.iter().filter(|&&other| other != frame);
                median(others.map(|&other| self.alike(frame, other)))
            })
            .collect();
        let best = (0..some.len()).rev().max_by(|&a, &b| {
            let [a, b] = [a, b].map(|number| usual[number].unwrap_or(-1.0));
            a.total_cmp(&b)
        });
        best.map(|number| some[number])
    }

    /// How much the land of two frames looks alike, if the camera didn't move in between.
    fn alike(&self, a: usize, b: usize) -> f64 {
        let [a, b] = [a, b].map(|frame| self.reliefs[frame]);
        let (mut both, mut of_a, mut of_b) = (0_i64, 0_i64, 0_i64);
        for patch in &self.patches {
            for y in patch.top..patch.top + PATCH {
                let from = y * a.across + patch.left;
                let [a, b] = [a, b].map(|relief| &relief.values()[from..from + PATCH]);
                for (&a, &b) in a.iter().zip(b) {
                    let (a, b) = (i32::from(a), i32::from(b));
                    both += i64::from(a * b);
                    of_a += i64::from(a * a);
                    of_b += i64::from(b * b);
                }
            }
        }
        both as f64 / (of_a as f64 * of_b as f64).sqrt().max(1.0)
    }

    /// Those of some frames whose land looks about as much like that of one as it does in the one that is most like it.
    fn those_alike(&self, to: usize, frames: Vec<usize>) -> Vec<usize> {
        /// At least so large a part of the likeness of the most similar one. With less, frames from before a large bump
        /// blur what the land looks like. With more, only a few are left to say it.
        const ABOUT: f64 = 0.7;
        let alike: Vec<_> = frames.iter().map(|&frame| self.alike(to, frame)).collect();
        let others = frames.iter().zip(&alike).filter(|(frame, _)| **frame != to);
        let most = others.map(|(_, alike)| *alike).fold(0.0, f64::max);
        let is_alike = |(frame, alike): &(usize, f64)| *frame == to || *alike >= ABOUT * most;
        let alike = frames.into_iter().zip(alike).filter(is_alike);
        alike.map(|(frame, _)| frame).collect()
    }

    /// Some frames next to one, that one included, for which it is known how the camera had turned.
    fn closest(&self, to: usize, most: usize, turned: &[Option<Rotation>]) -> Vec<usize> {
        let mut frames: Vec<_> = (0..turned.len()).filter(|&f| turned[f].is_some()).collect();
        frames.sort_by_key(|frame| (frame.abs_diff(to), *frame));
        frames.truncate(most);
        frames
    }

    /// What the patches look like, from some frames for which it is known how the camera had turned.
    fn looks(&self, frames: &[usize], turned: &[Option<Rotation>]) -> Vec<Option<UsualLook>> {
        let shifts: Vec<_> = (frames.iter())
            .map(|&frame| self.shifts(turned[frame].unwrap_or_default()))
            .collect();
        (self.patches.par_iter().enumerate())
            .map(|(number, patch)| {
                // One cell more on all sides, to see how the relief changes at the edge.
                const WIDE: usize = PATCH + 2;
                let mut several = vec![0.0; frames.len()];
                let cells: Vec<f32> = (0..WIDE * WIDE)
                    .map(|cell| {
                        let x = (patch.left + cell % WIDE) as f32 - 1.0;
                        let y = (patch.top + cell / WIDE) as f32 - 1.0;
                        for (value, (&frame, shifts)) in
                            several.iter_mut().zip(frames.iter().zip(&shifts))
                        {
                            let [right, down] = shifts[number].unwrap_or_default();
                            *value = self.reliefs[frame].at(x + right as f32, y + down as f32);
                        }
                        let middle = several.len() / 2;
                        *several.select_nth_unstable_by(middle, f32::total_cmp).1
                    })
                    .collect();
                let shapes = (0..PATCH * PATCH).map(|cell| {
                    let at = (cell / PATCH + 1) * WIDE + cell % PATCH + 1;
                    let right = (cells[at + 1] - cells[at - 1]) / 2.0;
                    let down = (cells[at + WIDE] - cells[at - WIDE]) / 2.0;
                    [cells[at], right, down, 1.0]
                });
                UsualLook::new(shapes.collect())
            })
            .collect()
    }

    /// How far each patch is from its usual place after a turn of the camera, in cells of the picture as it was taken.
    fn shifts(&self, turned: Rotation) -> Vec<Option<[f64; 2]>> {
        let points = self.reliefs[0].points as f64;
        let shift = |patch: &Patch| {
            let place = camera::place_after(&self.lens, patch.place, turned)?;
            let [before, after] =
                [patch.place, place].map(|place| stars::as_taken(place, self.size, self.turn));
            Some([0, 1].map(|side| (after[side] - before[side]) / points))
        };
        self.patches.iter().map(shift).collect()
    }

    /// How far each patch moved in a frame if the camera turned about like this.
    fn moved(
        &self,
        frame: usize,
        looks: &[Option<UsualLook>],
        about: Rotation,
    ) -> Vec<Option<Moved>> {
        let relief = self.reliefs[frame];
        let points = relief.points as f64;
        let shifts = self.shifts(about);
        let patches = self.patches.iter().zip(looks).zip(shifts);
        let moved = patches.map(|((patch, look), shift)| {
            let (look, shift) = (look.as_ref()?, shift?);
            // Beyond its edge, the photo shows nothing.
            let is_inside = |first: usize, shift: f64, cells: usize| {
                let first = first as f64 + shift;
                first >= 0.0 && first + PATCH as f64 <= cells as f64
            };
            if !is_inside(patch.left, shift[0], relief.across)
                || !is_inside(patch.top, shift[1], relief.down)
            {
                return None;
            }
            let (beyond, doubt, alike) = look.find(relief, patch, shift)?;
            let taken = stars::as_taken(patch.place, self.size, self.turn);
            let there = [0, 1].map(|side| taken[side] + (shift[side] + beyond[side]) * points);
            let there = stars::upright(there, self.size, self.turn);
            let directions = look.directions.map(|direction| {
                let further = [0, 1].map(|side| taken[side] + direction[side]);
                let further = stars::upright(further, self.size, self.turn);
                [0, 1].map(|side| further[side] - patch.place[side])
            });
            Some(Moved {
                by: [0, 1].map(|side| there[side] - patch.place[side]),
                directions,
                // What is a little wrong with the relief matters the more, the less it changes in a direction.
                doubt: [0, 1].map(|n| {
                    let weaker = (look.changes[0] / look.changes[n].max(1e-9)).sqrt();
                    (doubt[n] * points).hypot(HARDLY * weaker)
                }),
                alike,
            })
        });
        moved.collect()
    }

    /// How the camera had turned in a frame. `None` if too few patches agree. `idea` is about how, if anybody knows.
    fn turned(
        &self,
        frame: usize,
        looks: &[Option<UsualLook>],
        idea: Option<Rotation>,
    ) -> Option<Rotation> {
        let from_here = self.settle(frame, looks, [0.0; 3]);
        let from_idea = idea.and_then(|idea| self.settle(frame, looks, idea));
        let from_here = self.clearly_better(frame, looks, from_idea, from_here);
        // Maybe it moved so far that no patch overlaps with itself.
        let shift = self.search(frame, looks)?;
        let middle = [self.size.0 / 2.0, self.size.1 / 2.0];
        let [here, there] = [[0.0; 2], shift].map(|shift| {
            let place = [0, 1].map(|side| middle[side] + shift[side]);
            stars::upright(place, self.size, self.turn)
        });
        let there = (camera::rotation_between(&self.lens, here, there))
            .and_then(|about| self.settle(frame, looks, about));
        self.clearly_better(frame, looks, there, from_here)
    }

    /// The first of two turns if the land of a frame looks clearly more like itself with it, otherwise the second.
    fn clearly_better(
        &self,
        frame: usize,
        looks: &[Option<UsualLook>],
        maybe: Option<Rotation>,
        otherwise: Option<Rotation>,
    ) -> Option<Rotation> {
        let [better, than] = [maybe, otherwise].map(|turned| self.agreement(frame, looks, turned));
        if better > CLEARLY * than {
            maybe
        } else {
            otherwise
        }
    }

    /// How much the land of a frame looks like itself if the camera had turned like this.
    fn agreement(
        &self,
        frame: usize,
        looks: &[Option<UsualLook>],
        turned: Option<Rotation>,
    ) -> f64 {
        turned.map_or(0.0, |turned| {
            let moved = self.moved(frame, looks, turned);
            moved.iter().flatten().map(|moved| moved.alike).sum()
        })
    }

    /// Corrects how the camera had turned in some frames. After a large bump, the land may only be found by chance. But if it
    /// is found in one frame, that shows where to look in those before and after it.
    fn as_next_to_it(
        &self,
        mut turned: Vec<Option<Rotation>>,
        looks: &[Option<UsualLook>],
    ) -> Vec<Option<Rotation>> {
        let count = turned.len();
        let mut agree: Vec<_> = (turned.par_iter().enumerate())
            .map(|(frame, turned)| self.agreement(frame, looks, *turned))
            .collect();
        let after = (1..count).map(|frame| (frame - 1, frame));
        let before = (1..count).rev().map(|frame| (frame, frame - 1));
        for (known, frame) in after.chain(before) {
            let Some(about) = turned[known].filter(|_| agree[known] > CLEARLY * agree[frame])
            else {
                continue;
            };
            let next = self.settle(frame, looks, about);
            let of_next = self.agreement(frame, looks, next);
            if of_next > CLEARLY * agree[frame] {
                (turned[frame], agree[frame]) = (next, of_next);
            }
        }
        turned
    }

    /// Finds the turn of the camera near the one that is given.
    fn settle(
        &self,
        frame: usize,
        looks: &[Option<UsualLook>],
        about: Rotation,
    ) -> Option<Rotation> {
        const ROUNDS: usize = 6;
        /// In pixels at the worst place.
        const DONE: f64 = 0.02;
        /// What seems to be further away than this many cells is something else.
        const FURTHEST: f64 = 3.0;
        let furthest = FURTHEST * self.reliefs[frame].points as f64;
        // A smooth ridge hardly says how far it moved along itself. Then the turn stays about what it was, or noise alone would
        // take it anywhere.
        let stays = [0, 1, 2].map(|axis| {
            let mut by = [0.0; 3];
            by[axis] = 1.0;
            by[axis] = camera::pixels_for(&self.lens, self.upright_size(), by);
            Clue {
                moves: by,
                off: 0.0,
                doubt: furthest,
                trust: 1.0,
            }
        });
        let mut turned = about;
        for _ in 0..ROUNDS {
            let moved = self.moved(frame, looks, turned);
            let mut found = Vec::new();
            for (patch, moved) in self.patches.iter().zip(&moved) {
                let Some(moved) = moved else { continue };
                let Some(off) = self.beyond(patch, moved, turned) else {
                    continue;
                };
                if moved.alike > ALIKE && off[0].hypot(off[1]) < furthest {
                    found.extend([0, 1].map(|n| Clue {
                        moves: patch.moves_along(moved.directions[n]),
                        off: along(moved.directions[n], off),
                        doubt: moved.doubt[n],
                        trust: 1.0,
                    }));
                }
            }
            if found.len() < 2 * FEWEST {
                return None;
            }
            found.extend(stays);
            let more = camera::fit(&found)?.by;
            turned = [0, 1, 2].map(|i| turned[i] + more[i]);
            if camera::furthest(&self.lens, self.upright_size(), more) < DONE {
                break;
            }
        }
        Some(turned)
    }

    /// How much further a patch moved than a turn of the camera explains.
    fn beyond(&self, patch: &Patch, moved: &Moved, turned: Rotation) -> Option<[f64; 2]> {
        let expected = camera::place_after(&self.lens, patch.place, turned)?;
        Some([0, 1].map(|side| patch.place[side] + moved.by[side] - expected[side]))
    }

    fn upright_size(&self) -> [f64; 2] {
        match self.turn {
            Turn::None | Turn::Half => [self.size.0, self.size.1],
            Turn::Left | Turn::Right => [self.size.1, self.size.0],
        }
    }

    /// Finds out roughly how far the whole land moved, in pixels of the picture as it was taken.
    fn search(&self, frame: usize, looks: &[Option<UsualLook>]) -> Option<[f64; 2]> {
        /// How far in all directions, and how many cells from one try to the next. A camera that moved further points at
        /// something else, and too little of the picture would be left.
        const FURTHEST: isize = 40;
        const STEP: isize = 4;
        /// Around so many of the best, it looks closer, half as far from one try to the next.
        const BEST: usize = 8;
        /// The patches with the most relief are enough.
        const ENOUGH: usize = 150;
        let relief = self.reliefs[frame];
        let mut patches: Vec<_> = (self.patches.iter().zip(looks))
            .filter_map(|(patch, look)| Some((patch, look.as_ref()?)))
            .collect();
        patches.sort_by(|(_, a), (_, b)| b.strength().total_cmp(&a.strength()));
        patches.truncate(ENOUGH);
        let tries = || (-FURTHEST..=FURTHEST).step_by(STEP as usize);
        let alike = |right: isize, down: isize| -> f64 {
            let of_patch = |(patch, look): &(&Patch, &UsualLook)| {
                let left = patch.left.checked_add_signed(right)?;
                let top = patch.top.checked_add_signed(down)?;
                let is_inside = left + PATCH <= relief.across && top + PATCH <= relief.down;
                is_inside.then(|| look.alike(relief, left, top))
            };
            patches.iter().filter_map(of_patch).sum()
        };
        let all = tries().flat_map(|down| tries().map(move |right| [right, down]));
        let mut found: Vec<_> = all.map(|by| (by, alike(by[0], by[1]))).collect();
        found.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        found.truncate(BEST);
        for ([right, down], _) in found.clone() {
            let near = [-STEP / 2, 0, STEP / 2];
            let around = near.map(|more| near.map(|other| [right + more, down + other]));
            let around = around
                .as_flattened()
                .iter()
                .filter(|by| **by != [right, down]);
            found.extend(around.map(|&by| (by, alike(by[0], by[1]))));
        }
        let best = (found.into_iter()).max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        Some(best.0.map(|cells| cells as f64 * relief.points as f64))
    }

    /// How far all of the land can seem to have moved in each frame because the light on it changed, in pixels.
    ///
    /// When the moon sets or a car passes, every skyline and every rock looks a little different, and many of them in the
    /// same way. So they agree with each other although they are wrong. But then the relief gets stronger or weaker too.
    ///
    /// Made-up nights hardly show what this is for, so look at real ones after a change here.
    fn doubts_by_light(
        &self,
        frames: &[Option<Surveyed>],
        looks: &[Option<UsualLook>],
    ) -> Vec<Option<f64>> {
        /// So many cells for a relief that is about three times as strong or weak as usual.
        const BY_LIGHT: f64 = 0.7;
        let strength = |(frame, relief): (&Option<Surveyed>, &&Relief)| {
            let frame = frame.as_ref()?;
            let shifts = self.shifts(frame.about);
            let patches = self.patches.iter().zip(looks).zip(&frame.moved).zip(shifts);
            median(patches.filter_map(|(((patch, look), moved), shift)| {
                let is_seen = moved.is_some_and(|moved| moved.alike > ALIKE);
                let times = look.as_ref()?.times_as_strong(relief, patch, shift?);
                (is_seen && times > 0.0).then(|| times.ln())
            }))
        };
        let strengths: Vec<_> = (frames.par_iter().zip(self.reliefs))
            .map(strength)
            .collect();
        let usual = median(strengths.iter().flatten().copied()).unwrap_or(0.0);
        let points = self.reliefs[0].points as f64;
        let doubt = |strength: f64| BY_LIGHT * points * (strength - usual).abs();
        strengths
            .into_iter()
            .map(|strength| strength.map(doubt))
            .collect()
    }

    /// Finds how the camera had turned in each frame from how far each patch moved, trusting those the most that agree
    /// with the others all night.
    fn trust_the_steadiest(
        &self,
        frames: &[Option<Surveyed>],
        sky_step: impl Fn([f64; 2], usize) -> Option<[f64; 2]> + Sync,
    ) -> Option<Vec<Option<Turned>>> {
        /// A patch has to look like itself in most frames, at least so much.
        const USUALLY_ALIKE: f64 = 0.35;
        let of_patch = |number: usize| {
            frames.iter().map(move |frame| {
                let frame = frame.as_ref()?;
                Some((frame.about, frame.moved[number].as_ref()?))
            })
        };
        let used: Vec<_> = (self.patches.iter().enumerate())
            .filter(|&(number, _)| {
                let alike = of_patch(number).map(|seen| seen.map_or(0.0, |(_, moved)| moved.alike));
                median(alike).is_some_and(|alike| alike > USUALLY_ALIKE)
            })
            .filter_map(|(number, patch)| {
                // As if it moved by exactly as many times as much if the camera turned so many times as far.
                let shifts = of_patch(number).map(|seen| {
                    let (about, moved) = seen?;
                    let (beyond, by) = (self.beyond(patch, moved, about)?, patch.after(about));
                    Some([0, 1].map(|side| by[side] + beyond[side]))
                });
                let shifts: Vec<_> = shifts.collect();
                if is_sky(&shifts, |frame| sky_step(patch.place, frame)) {
                    return None;
                }
                let directions = of_patch(number).flatten().next()?.1.directions;
                let seen = of_patch(number).zip(shifts).map(|(seen, shift)| {
                    let (doubt, shift) = (seen?.1.doubt, shift?);
                    Some([0, 1].map(|n| (along(directions[n], shift), doubt[n])))
                });
                let moves = directions.map(|direction| patch.moves_along(direction));
                Some(Followed::new(moves, seen.collect()))
            })
            .collect();
        if used.len() < FEWEST {
            return None;
        }
        // Slow movements of many patches, such as shadows that turn with the moon, can look like a turn of the camera. So it
        // also tries out whether more patches agree that the camera stood still.
        let anywhere = vec![[(0.0, 1.0); 2]; used.len()];
        let where_they_are = used.iter().map(Followed::if_the_camera_stood_still);
        let [found, still] = [anywhere, where_they_are.collect()]
            .map(|usually| Agreement::from(&used, usually, frames.len()));
        let best = if still.strength() > found.strength() {
            still
        } else {
            found
        };
        Some(best.turned)
    }
}

/// How the camera had turned in each frame, and how steady each patch is, so that both fit together.
struct Agreement {
    turned: Vec<Option<Turned>>,
    /// For both directions of each patch: where it usually is, and how far from there (a sigma), in pixels.
    usually: Vec<[(f64, f64); 2]>,
}

impl Agreement {
    /// Finds it from where the patches could usually be.
    fn from(used: &[Followed], mut usually: Vec<[(f64, f64); 2]>, frames: usize) -> Self {
        const ROUNDS: usize = 12;
        /// One in so many patches says what is steady.
        const STEADIEST: usize = 10;
        let mut turned = Vec::new();
        for _ in 0..ROUNDS {
            // Where a patch doesn't show how far it moved, it seems to stand still.
            let scatters = usually.iter().zip(used);
            let scatters =
                scatters.map(|(usually, patch)| [0, 1].map(|n| usually[n].1.max(patch.doubt[n])));
            let scatters: Vec<_> = scatters.collect();
            let mut sorted = scatters.as_flattened().to_vec();
            let steadiest = sorted.len() / STEADIEST;
            let (_, steadiest, _) = sorted.select_nth_unstable_by(steadiest, f64::total_cmp);
            let steadiest = steadiest.max(HARDLY);
            // What one patch says about a frame.
            let clues = |number: usize, frame: usize| {
                let seen = used[number].seen[frame]?;
                Some([0, 1].map(|n| {
                    let ((middle, _), scatter) = (usually[number][n], scatters[number][n]);
                    let (by, doubt) = seen[n];
                    Clue {
                        moves: used[number].moves[n],
                        off: by - middle,
                        doubt: scatter.max(doubt),
                        // A few rocks are better than many waves, which can all be wrong in the same way.
                        trust: 1.0 / (1.0 + (scatter / steadiest).powi(4)),
                    }
                }))
            };
            turned = (0..frames)
                .into_par_iter()
                .map(|frame| {
                    let of_all = (0..used.len()).filter_map(|number| clues(number, frame));
                    let of_all: Vec<_> = of_all.flatten().collect();
                    let is_enough = of_all.len() >= 2 * FEWEST;
                    is_enough.then(|| camera::fit(&of_all)).flatten()
                })
                .collect::<Vec<_>>();
            usually = (0..used.len())
                .into_par_iter()
                .map(|number| {
                    let off: Vec<_> = (0..frames)
                        .filter_map(|frame| {
                            let (clues, turned) = (clues(number, frame)?, turned[frame].as_ref()?);
                            Some(clues.map(|clue| turned.miss(&clue)))
                        })
                        .collect();
                    let more = middle_and_scatter(&off);
                    [0, 1].map(|n| (usually[number][n].0 + more[n].0, more[n].1))
                })
                .collect();
        }
        Self { turned, usually }
    }

    /// How many patches agree with it exactly. What stands still does, and shadows only do about.
    fn strength(&self) -> f64 {
        /// In pixels.
        const EXACTLY: f64 = 0.06;
        let scatters = self.usually.as_flattened().iter();
        scatters
            .map(|(_, scatter)| 1.0 / (1.0 + (scatter / EXACTLY).powi(2)))
            .sum()
    }
}

impl Followed {
    fn new(moves: [[f64; 3]; 2], seen: Vec<Option<[(f64, f64); 2]>>) -> Self {
        let doubt = [0, 1].map(|n| {
            let doubts = seen.iter().flatten().map(|seen| seen[n].1);
            median(doubts).unwrap_or(f64::INFINITY)
        });
        Self { moves, seen, doubt }
    }

    fn if_the_camera_stood_still(&self) -> [(f64, f64); 2] {
        let seen = self.seen.iter().flatten();
        let off: Vec<_> = seen.map(|seen| seen.map(|(by, _)| by)).collect();
        middle_and_scatter(&off)
    }
}

/// Where a patch usually is in its two directions, and how far from there (a sigma), if it was so far off in some frames.
fn middle_and_scatter(off: &[[f64; 2]]) -> [(f64, f64); 2] {
    [0, 1].map(|n| {
        let middle = median(off.iter().map(|off| off[n])).unwrap_or(0.0);
        let away = median(off.iter().map(|off| (off[n] - middle).abs()));
        (middle, SIGMA * away.unwrap_or(f64::INFINITY))
    })
}

impl Patch {
    /// How far it moves if the camera turns a little.
    fn after(&self, turned: Rotation) -> [f64; 2] {
        self.moves.map(|moves| dot(moves, turned))
    }

    /// How far it moves in a direction for a small turn about each of the three directions.
    fn moves_along(&self, direction: [f64; 2]) -> [f64; 3] {
        [0, 1, 2].map(|axis| along(direction, self.moves.map(|moves| moves[axis])))
    }
}

impl UsualLook {
    fn new(shapes: Vec<[f32; 4]>) -> Option<Self> {
        /// If the relief changes along an edge by less than this part of what it changes across it, squared, the edge is
        /// straight. What is left are the steps of its cells, which say nothing.
        const STRAIGHT: f64 = 5e-3;
        let mut products = [[0.0; 4]; 4];
        for shape in &shapes {
            for (row, a) in products.iter_mut().zip(shape) {
                for (sum, b) in row.iter_mut().zip(shape) {
                    *sum += f64::from(a * b);
                }
            }
        }
        let [right, both, down] = [products[1][1], products[1][2], products[2][2]];
        let (sine, cosine) = ((2.0 * both).atan2(right - down) / 2.0).sin_cos();
        let (middle, apart) = ((right + down) / 2.0, ((right - down) / 2.0).hypot(both));
        let (across, along) = (middle + apart, middle - apart);
        let along = if along > STRAIGHT * across {
            along
        } else {
            0.0
        };
        Some(Self {
            shapes,
            products,
            inverse: inverse(&products)?,
            directions: [[cosine, sine], [-sine, cosine]],
            changes: [across, along],
        })
    }

    /// How much relief it has.
    fn strength(&self) -> f64 {
        self.products[1][1] + self.products[2][2]
    }

    /// How far the patch is in a relief from where it would be after a shift, in cells to the right and down, how exactly
    /// that is known in its two directions (sigmas), and how much it looks like itself. `None` if it can't be recognised at
    /// all.
    fn find(
        &self,
        relief: &Relief,
        patch: &Patch,
        shift: [f64; 2],
    ) -> Option<([f64; 2], [f64; 2], f64)> {
        const COUNT: f64 = (PATCH * PATCH) as f64;
        let [right, down] = shift.map(|shift| shift as f32);
        let (mut sums, mut squares) = ([0.0_f64; 4], 0.0_f64);
        for (row, shapes) in self.shapes.as_chunks::<PATCH>().0.iter().enumerate() {
            let y = (patch.top + row) as f32 + down;
            let (mut of_row, mut squares_of_row) = ([0.0_f32; 4], 0.0_f32);
            for (column, shape) in shapes.iter().enumerate() {
                let value = relief.at((patch.left + column) as f32 + right, y);
                (0..4).for_each(|n| of_row[n] += value * shape[n]);
                squares_of_row += value * value;
            }
            (0..4).for_each(|n| sums[n] += f64::from(of_row[n]));
            squares += f64::from(squares_of_row);
        }
        // The frame is taken for the usual look times a number, a little further to the right or down.
        let fit: [f64; 4] =
            std::array::from_fn(|n| (0..4).map(|m| self.inverse[n][m] * sums[m]).sum());
        let alike = self.likeness(sums[0], sums[3], squares);
        if fit[0] <= 0.0 || alike <= 0.0 {
            return None;
        }
        let left_over = squares - (0..4).map(|n| fit[n] * sums[n]).sum::<f64>();
        let noise = (left_over / COUNT).max(1e-6);
        let doubt = (self.changes).map(|changes| (noise / changes.max(1e-9)).sqrt() / fit[0]);
        Some(([1, 2].map(|n| -fit[n] / fit[0]), doubt, alike))
    }

    /// How many times as strong the relief of the patch is in a frame, in which it has moved by so many cells.
    fn times_as_strong(&self, relief: &Relief, patch: &Patch, shift: [f64; 2]) -> f64 {
        let [right, down] = shift.map(|shift| shift as f32);
        let (mut both, mut own) = (0.0_f32, 0.0_f32);
        for (row, shapes) in self.shapes.as_chunks::<PATCH>().0.iter().enumerate() {
            let y = (patch.top + row) as f32 + down;
            for (column, [usual, ..]) in shapes.iter().enumerate() {
                let usual = unlimited(*usual);
                both += usual * unlimited(relief.at((patch.left + column) as f32 + right, y));
                own += usual * usual;
            }
        }
        f64::from(both / own.max(1e-6))
    }

    /// How much some cells of a relief look like the patch, of which this is the first.
    fn alike(&self, relief: &Relief, left: usize, top: usize) -> f64 {
        let (mut both, mut sum, mut squares) = (0.0_f32, 0.0_f32, 0.0_f32);
        for (row, shapes) in self.shapes.as_chunks::<PATCH>().0.iter().enumerate() {
            let cells = &relief.values()[(top + row) * relief.across + left..][..PATCH];
            for (&cell, [shape, ..]) in cells.iter().zip(shapes) {
                let cell = f32::from(cell);
                both += cell * shape;
                sum += cell;
                squares += cell * cell;
            }
        }
        self.likeness(f64::from(both), f64::from(sum), f64::from(squares))
    }

    /// The correlation with cells that have these sums: of the products with the patch, of the cells and of their squares.
    fn likeness(&self, both: f64, sum: f64, squares: f64) -> f64 {
        const COUNT: f64 = (PATCH * PATCH) as f64;
        let of_patch = self.products[0][0] - self.products[0][3].powi(2) / COUNT;
        let of_cells = squares - sum * sum / COUNT;
        let together = both - sum * self.products[0][3] / COUNT;
        together / (of_patch * of_cells).max(1e-9).sqrt()
    }
}

/// How far a shift goes in a direction.
fn along(direction: [f64; 2], shift: [f64; 2]) -> f64 {
    direction[0] * shift[0] + direction[1] * shift[1]
}

/// Whether something moves with the sky. Close to a bright star, or where too few stars are found, a part of the sky can
/// look like land. `shifts` says where it is in each frame, and `sky_step` how far the sky moved there since the frame
/// before.
fn is_sky(shifts: &[Option<[f64; 2]>], sky_step: impl Fn(usize) -> Option<[f64; 2]>) -> bool {
    /// It has to be so many times closer to the way of the sky than to its own place.
    const CLEARLY: f64 = 2.0;
    let steps = (1..shifts.len()).filter_map(|frame| {
        let (before, now, sky) = (shifts[frame - 1]?, shifts[frame]?, sky_step(frame)?);
        let step = [0, 1].map(|side| now[side] - before[side]);
        let beside = [0, 1].map(|side| step[side] - sky[side]);
        Some([step, beside].map(|[right, down]| right.hypot(down)))
    });
    let steps: Vec<_> = steps.collect();
    let [step, beside] = [0, 1].map(|n| median(steps.iter().map(|step| step[n])));
    step.zip(beside)
        .is_some_and(|(step, beside)| CLEARLY * beside < step)
}
