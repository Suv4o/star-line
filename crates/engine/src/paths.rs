//! Draws the paths that the sky model predicts, to check it by eye.

use rayon::prelude::*;

use crate::lens::turned;
use crate::{Picture, SkyModel};

/// A green that no star has, in linear light.
const COLOUR: [f32; 3] = [0.0, 0.9, 0.15];

impl SkyModel {
    /// Draws where the model says that bright stars all over the sky went, over the stack that it belongs to: from
    /// the middle of the first frame to the middle of the last. The lines are dashed, so that the trails below
    /// can be seen between the dashes. If the model is right, each trail goes on where its line is open.
    pub fn draw_paths(&self, picture: &mut Picture) {
        let longer_side = f64::from(picture.width.max(picture.height));
        // About as wide as a faint trail.
        let line = (longer_side / 2500.0).max(1.0);
        let dash = 12.0 * line;

        let paths: Vec<_> = (self.bright_stars.par_iter())
            .map(|star| self.path(star))
            .collect();
        let (width, height) = (picture.width as usize, picture.height as usize);
        // How much of each point the lines cover.
        let mut covered = vec![0.0_f32; width * height];
        for path in paths {
            let mut length = 0.0;
            for pair in path.windows(2) {
                let [Some(from), Some(to)] = [pair[0], pair[1]] else {
                    continue; // the lens can't show it
                };
                let step = (to[0] - from[0]).hypot(to[1] - from[1]);
                let dots = (2.0 * step).ceil().max(1.0) as usize;
                for dot in 0..dots {
                    let share = dot as f64 / dots as f64;
                    if (((length + share * step) / dash) as usize).is_multiple_of(2) {
                        let place = [0, 1].map(|i| from[i] + share * (to[i] - from[i]));
                        cover(&mut covered, (width, height), place, line / 2.0);
                    }
                }
                length += step;
            }
        }
        (picture.light.par_iter_mut())
            .zip(&covered)
            .for_each(|(light, &covered)| {
                for (light, colour) in light.iter_mut().zip(COLOUR) {
                    *light += covered * (colour - *light);
                }
            });
    }

    /// Where a star was during the sequence, in steps of a few pixels. `None` where the lens can't show it.
    pub(crate) fn path(&self, star: &BrightStar) -> Vec<Option<[f64; 2]>> {
        const STEP: f64 = 4.0;
        let Some(direction) = self.lens.direction(star.place) else {
            return Vec::new();
        };
        let axis = self.north_pole.map(|part| -part);
        // After a full turn a star is back where it was, however long the camera waited for the next frame.
        let whole = self.turned_degrees.last().copied().unwrap_or(0.0);
        let whole = whole.min(360.0);
        let steps = (whole.to_radians() * self.lens.focal_length / STEP).ceil() as usize;
        (0..=steps)
            .map(|step| {
                let degrees = whole * step as f64 / steps as f64 - star.turned_degrees;
                (self.lens).place(turned(direction, axis, degrees.to_radians()))
            })
            .collect()
    }
}

/// A star that the model was checked with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BrightStar {
    pub place: [f64; 2],
    /// How far the sky had turned when it was there.
    pub turned_degrees: f64,
}

/// Draws a round dot with soft edges.
fn cover(covered: &mut [f32], (width, height): (usize, usize), place: [f64; 2], radius: f64) {
    let reach = radius + 0.5;
    let points = |middle: f64, size: usize| {
        let first = (middle - reach).ceil().max(0.0) as usize;
        let last = (middle + reach).floor().min(size as f64 - 1.0);
        first..(last + 1.0).max(0.0) as usize
    };
    for y in points(place[1], height) {
        for x in points(place[0], width) {
            let distance = (x as f64 - place[0]).hypot(y as f64 - place[1]);
            let share = (reach - distance).clamp(0.0, 1.0) as f32;
            let point = &mut covered[y * width + x];
            *point = point.max(share);
        }
    }
}
