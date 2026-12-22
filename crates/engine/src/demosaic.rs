//! Demosaicing: each photosite sees one colour, and the other two are worked out from its neighbours.
//! `graphics_card.wgsl` does the same, step by step, on the graphics card.

use std::array;

use rayon::prelude::*;

/// How far a strip reaches beyond the rows and columns it is for. Each step below needs the results of
/// the one before a point further out, so it starts a point further in.
pub(crate) const MARGIN: usize = 8;

/// The rows in one strip.
const ROWS: usize = 64;

/// Changes much smaller than this are mostly noise, so they don't decide where a colour is taken from.
/// That matters in the dark: values that happen to be alike would otherwise count more than others, and
/// shift the average.
pub(crate) const NOISE: f32 = 0.01;

/// Light much weaker than this says little about how strong a colour is: see [`strength`].
pub(crate) const DARK: f32 = 0.02;

/// Works out all three colours for a pattern of two by two photosites. It looks where the picture
/// changes least and takes the missing colours from there, so a trail isn't mixed with the sky beside
/// it. In the dark every step is a weighted average, so noise doesn't change how bright or how coloured
/// an area is, and values below zero are fine.
///
/// The steps follow RCD (Luis Sanz Rodríguez's Ratio Corrected Demosaicing), with differences in place
/// of its ratios, because ratios fail in the dark.
pub(crate) fn bayer(values: &[f32], width: usize, pattern: [[u8; 2]; 2]) -> Vec<[f32; 3]> {
    let height = values.len() / width;
    let mut light = vec![[0.0; 3]; values.len()];
    light
        .par_chunks_mut(width * ROWS)
        .enumerate()
        .for_each_init(Strip::default, |strip, (number, light)| {
            strip.fill(values, width, height, number * ROWS, light.len() / width);
            strip.find_directions();
            strip.add_green(pattern);
            strip.add_red_and_blue(pattern);
            strip.copy_to(light, width);
        });
    light
}

/// Works out all three colours for Fujifilm's pattern of six by six photosites: green from the nearest
/// green photosites, then red and blue from how much the nearest ones differ from green. That is simple,
/// and softer than what [`bayer`] does.
pub(crate) fn x_trans(values: &[f32], width: usize, pattern: [[u8; 6]; 6]) -> Vec<[f32; 3]> {
    const REACH: usize = 2; // far enough to find every colour from anywhere
    let height = values.len() / width;
    let colour_at = |row: usize, column: usize| pattern[row % 6][column % 6];
    // The average of the photosites of one colour around a place, without the place itself. Each counts
    // less the further away it is.
    let near = |at: usize, colour: u8, light_at: &dyn Fn(usize) -> f32| {
        let (row, column) = (at / width, at % width);
        let (mut sum, mut weights) = (0.0, 0.0);
        for other_row in row.saturating_sub(REACH)..(row + REACH + 1).min(height) {
            for other_column in column.saturating_sub(REACH)..(column + REACH + 1).min(width) {
                let other = other_row * width + other_column;
                if other != at && colour_at(other_row, other_column) == colour {
                    let away =
                        other_row.abs_diff(row).pow(2) + other_column.abs_diff(column).pow(2);
                    let weight = 1.0 / (away * away) as f32;
                    sum += weight * light_at(other);
                    weights += weight;
                }
            }
        }
        sum / weights
    };
    let green: Vec<f32> = (0..values.len())
        .into_par_iter()
        .map(|at| match colour_at(at / width, at % width) {
            1 => values[at],
            recorded => {
                // A star shows in the recorded colour too: where that is brighter than around it, so is
                // green.
                let peak = values[at] - near(at, recorded, &|other| values[other]);
                near(at, 1, &|other| values[other]) + peak / 2.0
            }
        })
        .collect();
    (0..values.len())
        .into_par_iter()
        .map(|at| {
            let recorded = colour_at(at / width, at % width);
            [0, 1, 2].map(|colour| {
                if colour == recorded {
                    values[at]
                } else if colour == 1 {
                    green[at]
                } else {
                    let difference = near(at, colour, &|other| values[other] - green[other]);
                    let around = near(at, colour, &|other| green[other]);
                    green[at] + difference * strength(green[at], around)
                }
            })
        })
        .collect()
}

/// Some rows of the picture with everything known about them, plus a margin on all four sides.
#[derive(Default)]
struct Strip {
    width: usize,
    height: usize,
    /// What the photosites recorded.
    values: Vec<f32>,
    /// How much of the change around a point is up and down rather than sideways, from 0 to 1.
    upright: Vec<f32>,
    colours: [Vec<f32>; 3],
}

impl Strip {
    fn fill(&mut self, values: &[f32], width: usize, height: usize, top: usize, rows: usize) {
        self.width = width + 2 * MARGIN;
        self.height = rows + 2 * MARGIN;
        let size = self.width * self.height;
        self.values.clear();
        for row in 0..self.height {
            let row = mirror(top + row, height) * width;
            let row = &values[row..row + width];
            self.values
                .extend((0..self.width).map(|column| row[mirror(column, width)]));
        }
        self.upright.resize(size, 0.0);
        for colour in &mut self.colours {
            colour.resize(size, 0.0);
        }
    }

    fn find_directions(&mut self) {
        let (values, down) = (&self.values, self.width);
        let change = |at: usize, step: usize| {
            let pair =
                |distance: usize| values[at - distance * step] + values[at + distance * step];
            let change = pair(3) - pair(1) - 3.0 * pair(2) + 6.0 * values[at];
            change * change
        };
        let along = |at: usize, step: usize| {
            change(at - step, step) + change(at, step) + change(at + step, step)
        };
        let calm = 50.0 * NOISE * NOISE; // what `along` gives for changes of about that size
        for (at, ..) in points(self.width, self.height, 4) {
            let (upright, sideways) = (along(at, down), along(at, 1));
            self.upright[at] = (upright + calm) / (upright + sideways + 2.0 * calm);
        }
    }

    /// Green where red or blue was recorded: from the neighbours along the direction that changes
    /// least, corrected by how the recorded colour changes on the way.
    fn add_green(&mut self, pattern: [[u8; 2]; 2]) {
        let (values, down) = (&self.values, self.width);
        for (at, row, column) in points(self.width, self.height, 5) {
            if pattern[row % 2][column % 2] == 1 {
                self.colours[1][at] = values[at];
                continue;
            }
            let along = |step: usize| {
                let here = values[at];
                let [b4, b3, b2, b1] = [4, 3, 2, 1].map(|distance| values[at - distance * step]);
                let [a1, a2, a3, a4] = [1, 2, 3, 4].map(|distance| values[at + distance * step]);
                let across = (b1 - a1).abs() + NOISE;
                let before = across + (here - b2).abs() + (b1 - b3).abs() + (b2 - b4).abs();
                let after = across + (here - a2).abs() + (a1 - a3).abs() + (a2 - a4).abs();
                let from_before = b1 + (here - b2) / 2.0 * strength(b1, (here + b2) / 2.0);
                let from_after = a1 + (here - a2) / 2.0 * strength(a1, (here + a2) / 2.0);
                (after * from_before + before * from_after) / (before + after)
            };
            // A single point can mislead, so ask its neighbours too and believe the clearer answer.
            let here = self.upright[at];
            let around = (self.upright[at - down - 1]
                + self.upright[at - down + 1]
                + self.upright[at + down - 1]
                + self.upright[at + down + 1])
                / 4.0;
            let upright = if (here - 0.5).abs() < (around - 0.5).abs() {
                around
            } else {
                here
            };
            self.colours[1][at] = upright * along(1) + (1.0 - upright) * along(down);
        }
    }

    /// Red and blue differ from green slowly, so it is that difference that is filled in.
    fn add_red_and_blue(&mut self, pattern: [[u8; 2]; 2]) {
        let (values, down) = (&self.values, self.width);
        let [red, green, blue] = &mut self.colours;

        // First red at blue points and blue at red points, from the four corners.
        for (at, row, column) in points(self.width, self.height, 6) {
            let (own, other) = match pattern[row % 2][column % 2] {
                0 => (&mut *red, &mut *blue),
                2 => (&mut *blue, &mut *red),
                _ => continue,
            };
            own[at] = values[at];
            let corners = [at - down - 1, at - down + 1, at + down - 1, at + down + 1];
            other[at] = from_neighbours(at, corners, values, green);
        }
        // Then both at green points, from the four sides.
        for (at, row, column) in points(self.width, self.height, 7) {
            if pattern[row % 2][column % 2] == 1 {
                let sides = [at - down, at - 1, at + 1, at + down];
                red[at] = from_neighbours(at, sides, red, green);
                blue[at] = from_neighbours(at, sides, blue, green);
            }
        }
    }

    fn copy_to(&self, light: &mut [[f32; 3]], width: usize) {
        for (row, light) in light.chunks_exact_mut(width).enumerate() {
            let first = (row + MARGIN) * self.width + MARGIN;
            for (column, light) in light.iter_mut().enumerate() {
                *light = array::from_fn(|colour| self.colours[colour][first + column]);
            }
        }
    }
}

/// The points of a strip at least `margin` away from its edge: their place, row and column.
fn points(
    width: usize,
    height: usize,
    margin: usize,
) -> impl Iterator<Item = (usize, usize, usize)> {
    (margin..height - margin).flat_map(move |row| {
        (margin..width - margin).map(move |column| (row * width + column, row, column))
    })
}

/// How much stronger light is in one place than in another. Colours differ more where there is more
/// light: a yellow star is yellower in its middle than at its edge. In the dark, where noise decides
/// which place is brighter, the answer stays close to 1.
fn strength(here: f32, there: f32) -> f32 {
    ((here.max(0.0) + DARK) / (there.max(0.0) + DARK)).clamp(0.25, 4.0)
}

/// Red or blue at a point: green there, plus how much that colour differs from green around it. All four
/// neighbours count the same. Preferring those that look most alike makes red stars too pale.
fn from_neighbours(at: usize, neighbours: [usize; 4], colour: &[f32], green: &[f32]) -> f32 {
    let average = |light: &[f32]| neighbours.iter().map(|&place| light[place]).sum::<f32>() / 4.0;
    let around = average(green);
    green[at] + (average(colour) - around) * strength(green[at], around)
}

/// The row or column of the picture for one of a strip. Beyond the edge the picture is mirrored, which
/// keeps every colour of the pattern in its place.
fn mirror(place: usize, size: usize) -> usize {
    let period = 2 * (size - 1);
    let place = (place + period * MARGIN - MARGIN) % period;
    place.min(period - place)
}
