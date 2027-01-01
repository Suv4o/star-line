//! Turns a frame back if the camera had moved when it was taken, so that everything in it is where it is in most frames.

use std::ops::Range;

use libraw::{Crop, Turn};

use crate::picture::turned_size;
use crate::stars;

/// Where the light of a straightened frame is in the frame as it was taken, for some points of the picture before it is
/// turned upright. In between, the numbers are blended evenly. `straighten.wgsl` does the same.
pub(crate) struct Shifts {
    /// How many of these points are in each row.
    pub across: usize,
    /// How far to the right and down, row by row from the top left point of the picture. The last ones are at its edge or
    /// outside.
    pub values: Vec<[f32; 2]>,
}

impl Shifts {
    /// How many points are from one of them to the next. The lens bends so little in between that nobody can see the
    /// difference.
    pub const APART: usize = 32;

    /// `from` says where something that belongs at a place of the upright picture is in this frame, if the lens can show
    /// it. `size` is that of the upright picture, and `turn` how a frame is turned to get it.
    pub fn new(
        size: (usize, usize),
        turn: Turn,
        from: impl Fn([f64; 2]) -> Option<[f64; 2]>,
    ) -> Self {
        let taken = turned_size(size, turn); // turning twice gives the frame's own size
        let [across, down] = [taken.0, taken.1].map(|side| (side - 1) / Self::APART + 2);
        let size = (taken.0 as f64, taken.1 as f64);
        let middle = [size.0 / 2.0, size.1 / 2.0];
        let shift = |place: usize| {
            let place = [place % across, place / across].map(|at| (at * Self::APART) as f64);
            // Outside the round picture of a fisheye there is nothing to see. What is next to it goes on there.
            let mut near = place;
            // So many steps almost reach the middle, which every lens can show.
            for _ in 0..40 {
                if let Some(there) = from(stars::upright(near, size, turn)) {
                    let there = stars::as_taken(there, size, turn);
                    return [0, 1].map(|side| (there[side] - near[side]) as f32);
                }
                near = [0, 1].map(|side| middle[side] + 0.95 * (near[side] - middle[side]));
            }
            [0.0; 2]
        };
        Self {
            across,
            values: (0..across * down).map(shift).collect(),
        }
    }

    /// The shifts for one row of points.
    pub fn row(&self, y: usize, row: &mut [[f32; 2]]) {
        let blend = |a: [f32; 2], b: [f32; 2], share: usize| -> [f32; 2] {
            let share = share as f32 / Self::APART as f32;
            std::array::from_fn(|n| a[n] + (b[n] - a[n]) * share)
        };
        let of_row = |row: usize| &self.values[row * self.across..][..self.across];
        let (above, below) = (of_row(y / Self::APART), of_row(y / Self::APART + 1));
        let blended: Vec<_> = (above.iter().zip(below))
            .map(|(&above, &below)| blend(above, below, y % Self::APART))
            .collect();
        for (points, ends) in row.chunks_mut(Self::APART).zip(blended.windows(2)) {
            for (point, shift) in points.iter_mut().enumerate() {
                *shift = blend(ends[0], ends[1], point);
            }
        }
    }

    /// The rows of the frame that have the light for some rows of the picture, which is so many points high.
    pub fn rows_for(&self, rows: Range<usize>, height: usize) -> Range<usize> {
        let of_shifts = rows.start / Self::APART..(rows.end - 1) / Self::APART + 2;
        let shifts = &self.values[of_shifts.start * self.across..of_shifts.end * self.across];
        let (up, down) = (shifts.iter()).fold((0.0_f32, 0.0_f32), |(up, down), [_, shift]| {
            (up.min(*shift), down.max(*shift))
        });
        // Around each place, the light of two rows on both sides counts.
        let first = (rows.start as i64 + up.floor() as i64 - 1).clamp(0, height as i64 - 1);
        let end = (rows.end as i64 + down.floor() as i64 + 2).clamp(first + 1, height as i64);
        first as usize..end as usize
    }

    /// The values of a frame, each from the closest place it belongs to. They can only be moved by a multiple of `apart`
    /// to the right and down, after which the colours of the sensor start again. The frame is `size` points wide and
    /// high, and its picture is the part of it in `crop`.
    pub fn rearrange(
        &self,
        values: &[u16],
        size: (usize, usize),
        crop: Crop,
        apart: usize,
    ) -> Vec<u16> {
        let (width, height) = size;
        let per_point = values.len() / (width * height);
        let mut rearranged = Vec::with_capacity(values.len());
        let mut shifts = vec![[0.0; 2]; crop.width];
        // The closest place to one that is so far away.
        let moved = |place: usize, shift: f32, size: usize| {
            let steps = (shift / apart as f32).round() as isize * apart as isize;
            let last = size - 1 - (size - 1 - place % apart) % apart;
            (place as isize + steps).clamp((place % apart) as isize, last as isize) as usize
        };
        for y in 0..height {
            let in_picture =
                |at: usize, first: usize, size: usize| at.saturating_sub(first).min(size - 1);
            self.row(in_picture(y, crop.top, crop.height), &mut shifts);
            for x in 0..width {
                let [right, down] = shifts[in_picture(x, crop.left, crop.width)];
                let from_row = moved(y, down, height);
                let from_column = moved(x, right, width);
                let from = (from_row * width + from_column) * per_point;
                rearranged.extend_from_slice(&values[from..from + per_point]);
            }
        }
        rearranged
    }
}
