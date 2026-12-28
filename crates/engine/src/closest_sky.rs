//! Finds the squares that show nothing but sky, before the skyline is known. In all others, land can hide it: beside a
//! window, in a notch between two rocks, or right above a hill. The light that is measured there isn't the sky's, so for
//! each of them, the closest square of sky says what the sky does.

use std::collections::VecDeque;

use rayon::prelude::*;

use crate::coarse::{Coarse, EDGE};
use crate::grid::Grid;
use crate::known_stars::PieceOfTrail;
use crate::processor::{brightness, logarithm};
use crate::sky_model::median;

/// For each square of the glow, the closest one that shows nothing but sky, and how many steps away it is. That can be
/// the square itself.
pub(crate) struct ClosestSky(Vec<(usize, usize)>);

impl ClosestSky {
    /// `None` if no star shows where the sky is. `pieces` are those of the trails in each frame.
    pub fn find(night_glow: &Coarse<3>, pieces: &[Vec<PieceOfTrail>]) -> Option<Self> {
        let grid = Grid::of(night_glow);
        let starry = starry(&grid, pieces);
        let is_sky = only_sky(&grid, night_glow, &starry);

        let mut closest: Vec<_> = (0..grid.places())
            .map(|square| is_sky[square].then_some((square, 0)))
            .collect();
        // From the sky outwards, one step after the other. With steps to the corners too, many squares of sky would be
        // equally close, and one that is far to the side could win.
        let sky = closest.iter().flatten().map(|&(square, _)| square);
        let mut reached: VecDeque<_> = sky.collect();
        while let Some(from) = reached.pop_front() {
            for (right, down) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                let Some(to) = grid.step(from, right, down) else {
                    continue;
                };
                if closest[to].is_none() {
                    closest[to] = closest[from].map(|(sky, steps)| (sky, steps + 1));
                    reached.push_back(to);
                }
            }
        }
        closest.into_iter().collect::<Option<_>>().map(Self)
    }

    /// The closest square of sky and how many steps away it is, if this one isn't sky itself.
    pub fn of(&self, square: usize) -> Option<(usize, usize)> {
        Some(self.0[square]).filter(|&(_, steps)| steps > 0)
    }
}

/// Which squares a star passes in any of the frames.
fn starry(grid: &Grid, pieces: &[Vec<PieceOfTrail>]) -> Vec<bool> {
    let passed: Vec<_> = (pieces.par_iter())
        .flat_map_iter(|pieces| grid.passed_by(pieces))
        .collect();
    let mut starry = vec![false; grid.places()];
    for square in passed {
        starry[square as usize] = true;
    }
    starry
}

/// Which squares show only sky: those in areas where the light changes smoothly, and that have about as many stars as the
/// whole picture. An area of land can have some too, where the sky shows through its windows, but far fewer.
fn only_sky(grid: &Grid, night_glow: &Coarse<3>, starry: &[bool]) -> Vec<bool> {
    /// By what part of its brightness the light may change from one square to the next, apart from what goes on changing.
    /// With more, the sky would go on into pale land. With less, noise would cut it into pieces.
    const SMOOTH: f32 = 0.05;
    /// What part of the usual number of stars is enough. Around a pole and in the haze there are fewer, so with more,
    /// that sky would be left out. With less, a pale wall with windows would count.
    const ENOUGH: f32 = 0.5;
    let light = |square: usize| brightness(night_glow.values[square]);
    let with_stars = || (0..grid.places()).filter(|&square| starry[square]);
    let usual = median(with_stars().map(|square| f64::from(light(square)))).unwrap_or(0.0);
    let logarithm = logarithm(usual as f32);
    let light: Vec<_> = (0..grid.places())
        .map(|square| logarithm(light(square)))
        .collect();
    let is_beside_an_edge = |square: usize| {
        let (x, y) = grid.place(square);
        let mut near = grid.around(x, y, 1).filter(|&near| near != square);
        near.any(|near| grid.sudden_change(&light, square, near) > EDGE)
    };
    let least = ENOUGH * with_stars().count() as f32 / grid.places() as f32;
    let has_stars = |area: &[usize]| {
        let stars = area.iter().filter(|&&square| starry[square]).count();
        stars as f32 > least * area.len() as f32
    };
    let mut is_sky = vec![false; grid.places()];
    let goes_on = |from, to| grid.sudden_change(&light, from, to) <= SMOOTH;
    for square in grid.in_areas(|square| !is_beside_an_edge(square), goes_on, has_stars) {
        is_sky[square] = true;
    }
    is_sky
}
