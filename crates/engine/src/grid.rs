//! The squares or cells of a picture, and what is near each.

use crate::coarse::Coarse;
use crate::known_stars::PieceOfTrail;

/// Places in rows and columns.
pub(crate) struct Grid {
    pub across: usize,
    pub down: usize,
    /// How many points wide and high each is.
    pub size: usize,
}

impl Grid {
    pub fn of<const N: usize>(squares: &Coarse<N>) -> Self {
        Self {
            across: squares.across,
            down: squares.down,
            size: squares.size,
        }
    }

    pub fn places(&self) -> usize {
        self.across * self.down
    }

    pub fn place(&self, number: usize) -> (usize, usize) {
        (number % self.across, number / self.across)
    }

    /// Those at most so many columns and rows away.
    pub fn around(&self, x: usize, y: usize, away: usize) -> impl Iterator<Item = usize> + use<> {
        let across = self.across;
        let columns = x.saturating_sub(away)..(x + away + 1).min(across);
        let rows = y.saturating_sub(away)..(y + away + 1).min(self.down);
        rows.flat_map(move |row| columns.clone().map(move |column| row * across + column))
    }

    /// The place so many columns to the right and so many rows down, if it is inside the picture.
    pub fn step(&self, place: usize, right: isize, down: isize) -> Option<usize> {
        let (x, y) = self.place(place);
        let [x, y] = [x.checked_add_signed(right)?, y.checked_add_signed(down)?];
        (x < self.across && y < self.down).then(|| y * self.across + x)
    }

    /// How much a value changes between two neighbours, apart from what it changes by on both sides of them too. Smooth
    /// light, such as the glow of a town, goes on changing there. Beside an edge, nothing does.
    pub fn sudden_change(&self, plane: &[f32], a: usize, b: usize) -> f32 {
        /// Over how many steps the change on each side is measured.
        const STEPS: isize = 3;
        let [from, to] = [a, b].map(|place| self.place(place));
        let right = to.0 as isize - from.0 as isize;
        let down = to.1 as isize - from.1 as isize;
        let at = |steps: isize| Some(plane[self.step(a, steps * right, steps * down)?]);
        let change = plane[b] - plane[a];
        // From the first number of steps on, in the direction of the second. Nobody knows what is outside the picture.
        let beside = |first: isize, way: isize| {
            let far = |steps: isize| Some((steps, at(first + way * steps)?));
            let (steps, far) = (1..=STEPS).rev().find_map(far)?;
            Some((far - at(first)?) * way as f32 * change.signum() / steps as f32)
        };
        let goes_on = match (beside(-1, -1), beside(2, 1)) {
            (Some(before), Some(after)) => before.min(after),
            (before, after) => before.or(after).unwrap_or(0.0),
        };
        (change.abs() - goes_on.max(0.0)).max(0.0)
    }

    /// Those at most two columns and rows away from any of a group. Many come up more than once.
    pub fn beside(&self, group: &[usize]) -> impl Iterator<Item = usize> {
        group.iter().flat_map(|&place| {
            let (x, y) = self.place(place);
            self.around(x, y, 2)
        })
    }

    /// Those that some pieces of trails pass, each only once.
    pub fn passed_by(&self, pieces: &[PieceOfTrail]) -> Vec<u32> {
        let mut passed: Vec<_> = pieces.iter().flat_map(|&piece| self.along(piece)).collect();
        passed.sort_unstable();
        passed.dedup();
        passed
    }

    /// Those that a line between two points passes. Some can come up twice.
    fn along(&self, [from, to]: PieceOfTrail) -> impl Iterator<Item = u32> + use<> {
        let length = (to[0] - from[0]).hypot(to[1] - from[1]);
        let steps = length.ceil().max(1.0) as usize;
        let (across, down, size) = (self.across, self.down, self.size as f64);
        (0..steps).filter_map(move |step| {
            let share = (step as f64 + 0.5) / steps as f64;
            let place = [0, 1].map(|side| from[side] + share * (to[side] - from[side]) + 0.5);
            let [column, row] = place.map(|side| (side / size).floor());
            let is_inside =
                column >= 0.0 && row >= 0.0 && column < across as f64 && row < down as f64;
            is_inside.then(|| row as u32 * across as u32 + column as u32)
        })
    }

    /// All places in those groups that `fits` chooses. Places in a group touch each other, at a corner too.
    pub fn in_groups(
        &self,
        is_in: impl Fn(usize) -> bool,
        fits: impl Fn(&[usize]) -> bool,
    ) -> Vec<usize> {
        self.in_areas(is_in, |_, _| true, fits)
    }

    /// The same for groups that only go on from one place to another where `goes_on` says so.
    pub fn in_areas(
        &self,
        is_in: impl Fn(usize) -> bool,
        goes_on: impl Fn(usize, usize) -> bool,
        fits: impl Fn(&[usize]) -> bool,
    ) -> Vec<usize> {
        let mut chosen = Vec::new();
        let mut open: Vec<_> = (0..self.places()).map(is_in).collect();
        let mut group = Vec::new();
        for first in 0..self.places() {
            if !std::mem::take(&mut open[first]) {
                continue;
            }
            group.clear();
            group.push(first);
            let mut done = 0;
            while done < group.len() {
                let from = group[done];
                let (x, y) = self.place(from);
                done += 1;
                for near in self.around(x, y, 1) {
                    if open[near] && goes_on(from, near) {
                        open[near] = false;
                        group.push(near);
                    }
                }
            }
            if fits(&group) {
                chosen.extend_from_slice(&group);
            }
        }
        chosen
    }
}
