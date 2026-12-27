//! Finds the skyline: the line between the sky and the foreground. Three things tell where it is:
//!
//! 1. Stars move only in the sky. Over a night they pass nearly every place in it, and none on land.
//! 2. Where the light, its colour or how much it changes from frame to frame is different all of a sudden, there may be
//!    an edge. Smooth light, such as the glow of a town or the Milky Way, has none. Waves make the sea less steady than
//!    the sky, even where both are as bright as each other.
//! 3. A large part of the picture that no star ever passes is hardly sky.
//!
//! First, the cheapest line through squares of 8 x 8 points is found, then a more exact one close to it through cells
//! of 2 x 2 points. Last come the details that such a line misses: masts and twigs, and small holes in the foreground.

use std::array::from_fn;
use std::ops::RangeInclusive;

use libraw::Turn;
use rayon::prelude::*;
use serde::Serialize;

use crate::balance::ForegroundShare;
use crate::coarse::Coarse;
use crate::cut::Costs;
use crate::photo::Frame;
use crate::picture::turned_size;
use crate::processor::brightness;
use crate::sky_model::median;
use crate::{Picture, glow, stars};

/// How many points wide and high a cell is, and how many cells a square.
const CELL: usize = 2;
const CELLS: usize = 4;
const SQUARE: usize = CELLS * CELL;

/// An edge has to be so many times as strong as what usually changes from one place to the next in the sky.
const STRONGER: f32 = 6.0;

/// The line between the sky and the foreground.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skyline {
    /// How much of the picture is sky, from 0 to 1.
    pub part_of_sky: f64,
    /// How much of each cell is sky, before the picture is turned upright.
    #[serde(skip)]
    pub(crate) sky: Coarse<1>,
    #[serde(skip)]
    turn: Turn,
}

impl Skyline {
    /// Tints the foreground of the stack that the skyline belongs to, to check it by eye.
    pub fn draw(&self, picture: &mut Picture) {
        const COLOUR: [f32; 3] = [0.35, 0.0, 0.08];
        const TINT: f32 = 0.5;
        let width = picture.width as usize;
        let size = [picture.width, picture.height].map(|side| side as usize);
        let size = turned_size((size[0], size[1]), self.turn); // turning twice gives the size from before
        (picture.light.par_iter_mut())
            .enumerate()
            .for_each(|(place, light)| {
                let place = [place % width, place / width].map(|side| side as f64);
                let [x, y] = stars::as_taken(place, (size.0 as f64, size.1 as f64), self.turn);
                let [sky] = self.sky.at(x as usize, y as usize);
                for (light, colour) in light.iter_mut().zip(COLOUR) {
                    *light += TINT * (1.0 - sky) * (colour - *light);
                }
            });
    }
}

/// What a frame shows of the sky and the foreground.
pub(crate) struct Glimpse {
    /// How much each square counts, its light, and how many times as bright it is as the glow there.
    squares: Coarse<5>,
    /// The cells that a star passes.
    starry: Vec<u32>,
}

/// What all frames show together.
pub(crate) struct Evidence {
    /// The sums of all that count: how much they do, their light, how many times as bright as the glow they are, and by
    /// how much that changes from one to the next, squared.
    squares: Coarse<6>,
    /// How many times as bright as the glow each square was the last time it counted.
    last: Vec<Option<f32>>,
    /// Whether a star passed each cell.
    starry: Vec<bool>,
}

impl Glimpse {
    /// `lines` are those that the frame's stars draw in the upright picture, and `turn` is how it is turned to get
    /// that.
    pub fn of(
        frame: &Frame,
        glow: &Coarse<3>,
        share: &ForegroundShare,
        lines: impl Iterator<Item = [[f64; 2]; 2]>,
        turn: Turn,
    ) -> Self {
        let light = glow::light_in_squares::<SQUARE>(frame);
        let grid = Grid::of_cells(&light);
        let (width, height) = frame.size();
        let as_taken = |place| stars::as_taken(place, (width as f64, height as f64), turn);
        let mut starry: Vec<_> = (lines.map(|line| line.map(as_taken)))
            .flat_map(|line| grid.along(line))
            .collect();
        starry.sort_unstable();
        starry.dedup();
        // The light of a star would hide what is behind it.
        let squares = Grid::of(&light);
        let mut has_star = vec![false; light.values.len()];
        for &cell in &starry {
            let (x, y) = grid.place(cell as usize);
            for place in squares.around(x / CELLS, y / CELLS, 1) {
                has_star[place] = true;
            }
        }
        Self {
            squares: light.map_places(|square, x, y| {
                let [red, green, blue] = light.values[square];
                let [weight, times, _] = share.at(x, y);
                let glow = brightness(glow.at(x, y));
                if has_star[square] || glow <= 0.0 {
                    return [0.0; 5];
                }
                let brighter = brightness(light.values[square]) / glow;
                [weight, times * red, times * green, times * blue, brighter]
            }),
            starry,
        }
    }
}

impl Evidence {
    /// Nothing yet, for the squares of a glimpse.
    pub fn new(first: &Glimpse) -> Self {
        let squares = first.squares.map(|_| [0.0; 6]);
        Self {
            starry: vec![false; squares.values.len() * CELLS * CELLS],
            last: vec![None; squares.values.len()],
            squares,
        }
    }

    pub fn add(&mut self, glimpse: &Glimpse) {
        let squares = self.squares.values.iter_mut().zip(&mut self.last);
        for ((sums, last), values) in squares.zip(&glimpse.squares.values) {
            let &[weight, red, green, blue, brighter] = values;
            if weight <= 0.0 {
                continue;
            }
            let change = brighter - last.replace(brighter).unwrap_or(brighter);
            let more = [1.0, red, green, blue, brighter, change * change];
            for (sum, more) in sums.iter_mut().zip(more) {
                *sum += weight * more;
            }
        }
        for &cell in &glimpse.starry {
            self.starry[cell as usize] = true;
        }
    }

    /// Finds the skyline. `foreground` is the average of all dark frames. `None` if hardly any star shows where the sky
    /// is.
    pub fn skyline(&self, foreground: &Picture, turn: Turn) -> Option<Skyline> {
        let squares = Grid::of(&self.squares);
        let is_sky = self.coarse_line(&squares)?;
        let cells = Grid::of_cells(&self.squares);
        let light = cells_of(foreground, &cells);
        let open_sky = OpenSky::new(&light, &cells, &is_sky, &squares);
        let is_sky = fine_line(&light, &cells, &is_sky, &squares, &self.starry);
        let calm = calm(&light, &cells);
        let is_sky = without_thin_things(is_sky, &light, &calm, &cells, &open_sky);
        // One after the other: a wall that a lamp shines on can look like one of the skies. With both at once, it would
        // be a part of the window beside it, and with something so bright around it, that is no hole.
        let is_sky = with_small_holes(is_sky, &light, &calm, &cells, |x, y| {
            open_sky.closest[squares.of_cell(x, y)].as_slice()
        });
        let is_sky = with_small_holes(is_sky, &light, &calm, &cells, |x, y| {
            &open_sky.far_beyond[squares.of_cell(x, y)]
        });
        let is_sky = without_specks(is_sky, &cells);
        let count = is_sky.iter().filter(|is_sky| **is_sky).count();
        let sky = (0..cells.places()).into_par_iter().map(|cell| {
            let (x, y) = cells.place(cell);
            if !is_sky[cell] {
                return [0.0];
            }
            // A little soft, so that no step is seen. Only towards the sky: a mast can be a single cell wide.
            let (mut sky, mut all) = (0.0, 0.0);
            for near in cells.around(x, y, 1) {
                let (column, row) = cells.place(near);
                let share = [4.0, 2.0, 1.0][column.abs_diff(x) + row.abs_diff(y)];
                sky += share * f32::from(u8::from(is_sky[near]));
                all += share;
            }
            [sky / all]
        });
        Some(Skyline {
            part_of_sky: count as f64 / cells.places() as f64,
            sky: Coarse {
                across: cells.across,
                down: cells.down,
                size: CELL,
                values: sky.collect(),
            },
            turn,
        })
    }

    /// Which squares are sky.
    fn coarse_line(&self, grid: &Grid) -> Option<Vec<bool>> {
        /// What it costs to call the whole picture sky although no star passed most of it, if stars passed at least a
        /// tenth. That is as much as a line that crosses it so many times where there is no edge.
        const NO_STARS: f32 = 4.0;
        const MANY: f32 = 0.1;
        /// At least so many of the 49 squares around have to have stars too, or half as many as usual if stars are
        /// rare. A single one can be a mistake.
        const STARS_AROUND: f32 = 5.0;
        /// The light of a square is known if so many frames show it without a star.
        const SEEN: f32 = 1.0;
        /// What light, colour and steadiness may change by at least from one square to the next.
        const LIGHT: f32 = 0.01;
        const COLOUR: f32 = 0.015;
        const STEADINESS: f32 = 0.1;
        /// Changes from frame to frame that are a smaller part of the light than this are none.
        const STEADY: f32 = 0.02;

        let starry: Vec<_> = (0..grid.places())
            .map(|square| {
                let (x, y) = grid.place(square);
                let row = |down: usize| (y * CELLS + down) * grid.across * CELLS + x * CELLS;
                (0..CELLS).any(|down| self.starry[row(down)..][..CELLS].contains(&true))
            })
            .collect();
        let count = starry.iter().filter(|starry| **starry).count();
        if count == 0 {
            return None;
        }
        let part = count as f32 / grid.places() as f32;
        let stars = Sums::new(grid, |square| f32::from(u8::from(starry[square])));
        let least = STARS_AROUND.min(49.0 * part / 2.0);
        let is_starry = |square: usize| {
            let (stars, squares) = stars.around(grid, square, 3);
            starry[square] && 49.0 * stars / squares >= least
        };
        let starry: Vec<_> = (0..grid.places()).map(is_starry).collect();

        let sums = &self.squares.values;
        let is_seen = |square: usize| sums[square][0] >= SEEN;
        let average = |n: usize| {
            nearest(grid, is_seen, |square| {
                sums[square][n] / sums[square][0].max(1e-9)
            })
        };
        let colours = [average(1), average(2), average(3)];
        let light = |square: usize| brightness([0, 1, 2].map(|n| colours[n][square]));
        let of_sky = (0..grid.places()).filter(|&square| starry[square]);
        let usual = median(of_sky.map(|square| f64::from(light(square))))? as f32;
        let logarithm = logarithm(usual);
        // Waves change from one frame to the next. The Milky Way and the light of the moon move too, but slowly.
        let [brighter, squared] = [average(4), average(5)];
        let steadiness = |square: usize| {
            // What two frames differ by has twice the variance of a single one.
            let change = (squared[square] / 2.0).sqrt();
            (change / brighter[square].abs().max(1e-3) + STEADY).ln()
        };
        let plane = |value: &(dyn Fn(usize) -> f32 + Sync)| -> Vec<f32> {
            (0..grid.places()).into_par_iter().map(value).collect()
        };
        let against_green = |n: usize| {
            let [colour, green] = [&colours[n], &colours[1]];
            plane(&|square| logarithm(colour[square]) - logarithm(green[square]))
        };
        let [red, blue] = [0, 2].map(against_green);
        let planes = [
            (
                smooth::<9>(grid, &plane(&|square| logarithm(light(square)))),
                LIGHT,
            ),
            (smooth::<25>(grid, &red), COLOUR),
            (smooth::<25>(grid, &blue), COLOUR),
            (smooth::<25>(grid, &plane(&steadiness)), STEADINESS),
        ];
        let edges = Edges::new(
            planes,
            grid,
            |square| starry[square],
            |plane, a, b| grid.sudden_change(plane, a, b),
        );
        let no_star = NO_STARS / (grid.places() as f32).sqrt() * (part / MANY).min(1.0);
        let is_sky = Costs {
            across: grid.across,
            down: grid.down,
            is_sky: |square: usize| starry[square].then_some(true),
            as_sky: |_| no_star,
            between: |a, b| edges.cost(a, b),
        }
        .cheapest();
        Some(without_bright_islands(is_sky, grid, light))
    }
}

/// Turns everything into sky that isn't much darker than the sky all around it: the light around the moon, or what a
/// bright star leaves beside its trail. What really stands in front of the sky is darker, or it reaches the border of
/// the picture.
fn without_bright_islands(
    mut is_sky: Vec<bool>,
    grid: &Grid,
    light: impl Fn(usize) -> f32,
) -> Vec<bool> {
    const AS_BRIGHT: f64 = 0.8;
    /// Something at the border of the picture that is larger than this part of it is land.
    const LARGEST: f64 = 0.001;
    let is_at_border = |square: usize| {
        let (x, y) = grid.place(square);
        x == 0 || y == 0 || x + 1 == grid.across || y + 1 == grid.down
    };
    let islands = grid.in_groups(
        |square| !is_sky[square],
        |group| {
            let is_large = group.len() as f64 > LARGEST * grid.places() as f64;
            if is_large && group.iter().any(|&square| is_at_border(square)) {
                return false;
            }
            let of = |square: usize| f64::from(light(square));
            let around = grid.beside(group);
            let around = median(around.filter(|&square| is_sky[square]).map(of));
            let own = median(group.iter().copied().map(of));
            own.zip(around)
                .is_some_and(|(own, around)| own > AS_BRIGHT * around)
        },
    );
    for square in islands {
        is_sky[square] = true;
    }
    is_sky
}

/// How light is compared: by how many times brighter one place is than another. In nearly black places, noise alone
/// changes it many times over, so a small part of what is `usual` in the sky is added.
fn logarithm(usual: f32) -> impl Fn(f32) -> f32 {
    let faint = 0.02 * usual.max(1e-6);
    move |light| (light.max(0.0) + faint).ln()
}

/// The light of the picture in each cell.
fn cells_of(picture: &Picture, cells: &Grid) -> Vec<[f32; 3]> {
    let width = picture.width as usize;
    (0..cells.places())
        .into_par_iter()
        .map(|cell| {
            let (x, y) = cells.place(cell);
            let mut sum = [0.0; 3];
            for row in y * CELL..(y + 1) * CELL {
                for point in &picture.light[row * width + x * CELL..][..CELL] {
                    (0..3).for_each(|n| sum[n] += point[n]);
                }
            }
            sum.map(|sum| sum / (CELL * CELL) as f32)
        })
        .collect()
}

/// What the sky should look like in each square if land hides it, from the picture's own light.
struct OpenSky {
    /// How bright it is at least. The squares are measured in cells.
    at_least: Coarse<1>,
    /// Its light as close as possible. `None` far away from any sky.
    closest: Vec<Option<[f32; 3]>>,
    /// Its light beyond something large that stands there, such as a ruin: one for each two opposite sides that have
    /// enough sky. Empty in the sky itself.
    far_beyond: Vec<Vec<[f32; 3]>>,
}

impl OpenSky {
    fn new(light: &[[f32; 3]], cells: &Grid, is_sky: &[bool], squares: &Grid) -> Self {
        /// Haze makes the sky darker towards the horizon, so only this much of the closest sky's light is sure to be
        /// behind a place.
        const CLOSE: f32 = 0.9;
        let of_square = |square: usize| {
            let (x, y) = squares.place(square);
            let rows = (0..CELLS).map(|down| (y * CELLS + down) * cells.across + x * CELLS);
            let mut all: Vec<_> = rows
                .flat_map(|row| light[row..][..CELLS].to_vec())
                .collect();
            // What stars left in the average makes the other cells brighter.
            nth_darkest(&mut all, CELLS * CELLS / 4)
        };
        let places = || (0..squares.places()).into_par_iter();
        let sky = SkySquares {
            squares,
            light: places()
                .map(|square| is_sky[square].then(|| of_square(square)))
                .collect(),
        };
        let closest: Vec<_> = places().map(|square| sky.closest_to(square)).collect();
        let on_both_sides: Vec<_> = places()
            .map(|square| sky.on_both_sides_of(square))
            .collect();
        let at_least = places().map(|square| {
            let (x, y) = squares.place(square);
            // Where a mast stands on the land, there is no sky beside it any more, but right above there is.
            let near = squares.around(x, y, 1).map(|near| on_both_sides[near]);
            [near.fold(CLOSE * closest[square].map_or(0.0, brightness), f32::max)]
        });
        let far_beyond = places().map(|square| {
            if is_sky[square] {
                return Vec::new();
            }
            sky.far_beyond(square).collect()
        });
        Self {
            at_least: Coarse {
                across: squares.across,
                down: squares.down,
                size: CELLS,
                values: at_least.collect(),
            },
            closest,
            far_beyond: far_beyond.collect(),
        }
    }
}

/// One of each two opposite sides of a square.
const SIDES: [[isize; 2]; 4] = [[1, 0], [0, 1], [1, 1], [1, -1]];

/// The light of all squares that are sky. The others have `None`.
struct SkySquares<'a> {
    squares: &'a Grid,
    light: Vec<Option<[f32; 3]>>,
}

impl SkySquares<'_> {
    /// The light of the sky closest to a square.
    fn closest_to(&self, square: usize) -> Option<[f32; 3]> {
        /// The sky right at the line is partly land. So many rows of it aren't.
        const ROWS: usize = 3;
        let (x, y) = self.squares.place(square);
        [2, 5, 10, 20].into_iter().find_map(|away| {
            let near = self.squares.around(x, y, away);
            let mut some: Vec<_> = near.filter_map(|near| self.light[near]).collect();
            (some.len() >= ROWS * (2 * away + 1)).then(|| of_the_brighter(&mut some))
        })
    }

    /// How bright the sky is on two opposite sides of a square: that of the darker side. The two sides that give the
    /// most count.
    ///
    /// Whatever stands in front of the sky is darker than both. The sky itself can be much darker than on one side of
    /// it, such as beside the Milky Way or right above the horizon, but not than on both.
    fn on_both_sides_of(&self, square: usize) -> f32 {
        /// Stars shine through trees too, so many squares close by are full of leaves.
        const AWAY: isize = 20;
        let bright = |side| {
            let mut some: Vec<_> = self.to_one_side(square, side, AWAY).collect();
            (!some.is_empty()).then(|| brightness(of_the_brighter(&mut some)))
        };
        let of_sides = |side: [isize; 2]| Some(bright(side)?.min(bright(side.map(|step| -step))?));
        SIDES.into_iter().filter_map(of_sides).fold(0.0, f32::max)
    }

    /// The light of the sky beyond something large around a square, such as a ruin: halfway between two opposite sides,
    /// for each two that have enough sky. A puddle on the land has sky on no two of them.
    fn far_beyond(&self, square: usize) -> impl Iterator<Item = [f32; 3]> {
        /// With 120, one of the windows of a real shipwreck is too far away from the sky beside it.
        const AWAY: isize = 150;
        /// So many squares of sky are enough. With 5, all of them can be partly land, along a slope.
        const MANY: usize = 10;
        let light = move |side| {
            let sky = self.to_one_side(square, side, AWAY);
            let mut some: Vec<_> = sky.take(MANY).collect();
            (some.len() == MANY).then(|| of_the_brighter(&mut some))
        };
        SIDES.into_iter().filter_map(move |side| {
            let (one, other) = (light(side)?, light(side.map(|step| -step))?);
            Some(from_fn(|colour| 0.5 * (one[colour] + other[colour])))
        })
    }

    /// The light of the sky on one side of a square, the closest first. It is looked for so many squares away.
    fn to_one_side(
        &self,
        square: usize,
        [right, down]: [isize; 2],
        away: isize,
    ) -> impl Iterator<Item = [f32; 3]> {
        (1..=away)
            .map_while(move |steps| self.squares.step(square, steps * right, steps * down))
            .filter_map(|near| self.light[near])
    }
}

/// The light of the sky among some of its squares. Many of them can be full of leaves, or partly land. The brighter
/// ones aren't.
fn of_the_brighter(some: &mut [[f32; 3]]) -> [f32; 3] {
    nth_darkest(some, 3 * some.len() / 4)
}

/// The light that so many of all are darker than.
fn nth_darkest(all: &mut [[f32; 3]], number: usize) -> [f32; 3] {
    let darker = |a: &[f32; 3], b: &[f32; 3]| brightness(*a).total_cmp(&brightness(*b));
    *all.select_nth_unstable_by(number, darker).1
}

/// Finds which cells are sky, close to the line between the squares.
fn fine_line(
    light: &[[f32; 3]],
    cells: &Grid,
    is_sky: &[bool],
    squares: &Grid,
    starry: &[bool],
) -> Vec<bool> {
    /// The new line is at most so many cells away from the old one.
    const CLOSE: usize = 10;
    /// What it costs to move a cell to the other side, so that the line stays where it is if it finds no edge.
    const MOVED: f32 = 0.01;
    const LEAST: f32 = 0.01;
    let is_sky: Vec<_> = (0..cells.places())
        .map(|cell| {
            let (x, y) = cells.place(cell);
            is_sky[squares.of_cell(x, y)]
        })
        .collect();
    let sky = Sums::new(cells, |cell| f32::from(u8::from(is_sky[cell])));
    let is_close: Vec<_> = (0..cells.places())
        .into_par_iter()
        .map(|cell| {
            let (sky, all) = sky.around(cells, cell, CLOSE);
            sky > 0.5 && sky < all - 0.5
        })
        .collect();
    let of_sky = (0..cells.places())
        .step_by(7)
        .filter(|&cell| is_sky[cell])
        .map(|cell| f64::from(brightness(light[cell])));
    let logarithm = logarithm(median(of_sky).unwrap_or(0.0) as f32);
    let plane = |value: &(dyn Fn([f32; 3]) -> f32 + Sync)| -> Vec<f32> {
        // Next to each other, two cells differ by their noise alone.
        (0..cells.places())
            .into_par_iter()
            .map(|cell| value(light_around(light, cells, cell, 1)))
            .collect()
    };
    let planes = [
        (plane(&|light| logarithm(brightness(light))), LEAST),
        (
            plane(&|light| logarithm(light[0]) - logarithm(light[1])),
            LEAST,
        ),
        (
            plane(&|light| logarithm(light[2]) - logarithm(light[1])),
            LEAST,
        ),
    ];
    // This close to the line, soft edges count too, such as those of a rock out of focus.
    let change = |plane: &[f32], a: usize, b: usize| (plane[b] - plane[a]).abs();
    let edges = Edges::new(planes, cells, |cell| is_sky[cell], change);
    Costs {
        across: cells.across,
        down: cells.down,
        is_sky: |cell: usize| {
            if is_close[cell] {
                (is_sky[cell] && starry[cell]).then_some(true)
            } else {
                Some(is_sky[cell])
            }
        },
        as_sky: |cell: usize| if is_sky[cell] { -MOVED } else { MOVED },
        between: |a, b| edges.cost(a, b),
    }
    .cheapest()
}

/// The average light of a cell and those next to it. The larger `fade` is, the less they count.
fn light_around(light: &[[f32; 3]], cells: &Grid, cell: usize, fade: usize) -> [f32; 3] {
    let (x, y) = cells.place(cell);
    let (mut sums, mut all) = ([0.0; 3], 0.0);
    for near in cells.around(x, y, 1) {
        let (column, row) = cells.place(near);
        let share = 1.0 / (1 + fade * (column.abs_diff(x) + row.abs_diff(y))) as f32;
        (0..3).for_each(|n| sums[n] += share * light[near][n]);
        all += share;
    }
    sums.map(|sum| sum / all)
}

/// The light of all cells with less noise, but still sharp enough for thin things.
fn calm(light: &[[f32; 3]], cells: &Grid) -> Vec<[f32; 3]> {
    (0..cells.places())
        .into_par_iter()
        .map(|cell| light_around(light, cells, cell, 2))
        .collect()
}

/// Takes masts and twigs out of the sky that are too thin for the line to follow. They are much darker than the sky
/// behind them, and suddenly so: most of their border is sharp.
fn without_thin_things(
    mut is_sky: Vec<bool>,
    light: &[[f32; 3]],
    calm: &[[f32; 3]],
    cells: &Grid,
    open_sky: &OpenSky,
) -> Vec<bool> {
    /// How much darker than the sky something has to be, as a part of its light. A mast can stand in a part of the sky
    /// that is so dark itself, such as between the glows of two towns. That has no sharp border, so then something still
    /// darker is looked for.
    const DARKER: [f32; 4] = [0.15, 0.25, 0.4, 0.6];
    /// Where there is more noise, the first step is this many times the noise, up to the second step.
    /// With 4, leaves that move in the wind hid nearly twice as much light of the trails.
    const NOISE: f32 = 7.0;
    /// A border is sharp where it is so much darker than the sky right beside it, as a part of the sky's light. Clouds
    /// are softer.
    const EDGE: f32 = 0.1;
    /// How much of the border has to be sharp at least. With 0.6, twice as many clouds became land.
    const SHARP: f32 = 0.7;
    let of_sky = |cell: usize| {
        let (x, y) = cells.place(cell);
        // Where the sky fades towards the land, its light would jump from one square to the next.
        open_sky.at_least.at(x, y)[0].max(1e-9)
    };
    let compared: Vec<_> = (0..cells.places())
        .map(|cell| brightness(calm[cell]) / of_sky(cell))
        .collect();
    let some = (0..cells.places()).step_by(7).filter(|&cell| is_sky[cell]);
    let some: Vec<_> = some.map(|cell| f64::from(compared[cell])).collect();
    let usual = median(some.iter().copied()).unwrap_or(1.0);
    // 1.48 times the median deviation is the sigma of a Gaussian.
    let noise = 1.48 * median(some.iter().map(|value| (value - usual).abs())).unwrap_or(0.0);
    let (usual, noise) = (usual as f32, (noise / usual) as f32);
    for darker in DARKER {
        let darkest = (1.0 - darker.max((NOISE * noise).min(DARKER[1]))) * usual;
        let is_dark = |cell: usize| {
            let (x, y) = cells.place(cell);
            // At the border of something dark, a cell can be brighter than what is around it: then most of it is sky.
            let is_border = || cells.around(x, y, 1).any(|near| compared[near] >= darkest);
            let is_brighter = || brightness(light[cell]) > brightness(calm[cell]);
            is_sky[cell] && compared[cell] < darkest && !(is_brighter() && is_border())
        };
        let dark: Vec<_> = (0..cells.places()).into_par_iter().map(is_dark).collect();
        let is_open = |near: &usize| is_sky[*near] && !dark[*near];
        // Where the sky fades between two rocks, the border to the rocks doesn't count.
        let is_border = |cell: &&usize| {
            let (x, y) = cells.place(**cell);
            cells.around(x, y, 1).any(|near| is_open(&near))
        };
        let is_sharp = |cell: &usize| {
            let (x, y) = cells.place(*cell);
            let beside = cells.around(x, y, 2).filter(is_open);
            average(beside.map(|near| brightness(calm[near])))
                .is_some_and(|beside| beside - brightness(calm[*cell]) >= EDGE * of_sky(*cell))
        };
        let thin = cells.in_groups(
            |cell| dark[cell],
            |group| {
                let sharp = |cell: &usize| f32::from(u8::from(is_sharp(cell)));
                average(group.iter().filter(is_border).map(sharp))
                    .is_none_or(|sharp| sharp >= SHARP)
            },
        );
        for cell in thin {
            is_sky[cell] = false;
        }
    }
    is_sky
}

/// Adds the small holes in the foreground to the sky: between twigs, or in a tower. They have about the light and the
/// colours that the sky has around there, and there is something darker around them, but hardly anything brighter.
/// Stars are hardly ever recognised in them. `skies` gives the light that the sky may have at a cell's place. It can be one of several.
fn with_small_holes<'a>(
    mut is_sky: Vec<bool>,
    light: &[[f32; 3]],
    calm: &[[f32; 3]],
    cells: &Grid,
    skies: impl Fn(usize, usize) -> &'a [[f32; 3]] + Sync,
) -> Vec<bool> {
    /// How many times the sky's light each colour of a hole has. Stars can leave a lot of light in it.
    const ALIKE: RangeInclusive<f32> = 0.88..=3.0;
    /// How many times as bright as the hole the darker quarter of its surroundings is at most.
    const SURROUNDINGS: f32 = 0.75;
    /// How many times as bright as the hole the brighter quarter is at least if the hole is none. The light of a lamp
    /// on the land fades outwards, and somewhere a ring of it is as bright as the sky.
    const BRIGHTER: f32 = 1.15;
    /// How many cells a hole has at most. In larger ones, stars are recognised.
    const LARGEST: usize = 4096;
    let is_alike = |cell: usize| {
        let (x, y) = cells.place(cell);
        let is_like = |light: [f32; 3], sky: &[f32; 3]| {
            let mut colours = light.iter().zip(sky);
            colours.all(|(light, sky)| ALIKE.contains(&(light / sky.max(1e-9))))
        };
        // Noise makes single cells look different. At the border of a hole, the light around a cell does.
        !is_sky[cell]
            && skies(x, y)
                .iter()
                .any(|sky| is_like(light[cell], sky) || is_like(calm[cell], sky))
    };
    let alike: Vec<_> = (0..cells.places()).into_par_iter().map(is_alike).collect();
    let holes = cells.in_groups(
        |cell| alike[cell],
        |group| {
            let own = average(group.iter().map(|&cell| brightness(calm[cell]))).unwrap_or(0.0);
            let beside = cells.beside(group).filter(|&near| !alike[near]);
            let mut beside: Vec<_> = beside.map(|near| calm[near]).collect();
            if beside.is_empty() || group.len() > LARGEST {
                return false;
            }
            // Where thin branches are around it, most cells show some sky too, and are never as dark as the branches.
            let [dark, bright] = [beside.len() / 4, 3 * beside.len() / 4]
                .map(|number| brightness(nth_darkest(&mut beside, number)));
            dark <= SURROUNDINGS * own && bright < BRIGHTER * own
        },
    );
    for cell in holes {
        is_sky[cell] = true;
    }
    is_sky
}

/// Nothing that stands in front of the sky is as small as a speck of noise.
fn without_specks(mut is_sky: Vec<bool>, cells: &Grid) -> Vec<bool> {
    /// In cells.
    const LARGEST: usize = 15;
    let specks = cells.in_groups(|cell| !is_sky[cell], |group| group.len() <= LARGEST);
    for cell in specks {
        is_sky[cell] = true;
    }
    is_sky
}

/// `None` if there are no values.
fn average(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, count) = values.fold((0.0, 0.0), |(sum, count), value| (sum + value, count + 1.0));
    (count > 0.0).then(|| sum / count)
}

/// What changes from place to place, and by how much it has to change for an edge.
struct Edges<const N: usize, C> {
    planes: [Vec<f32>; N],
    change: C,
}

impl<const N: usize, C: Fn(&[f32], usize, usize) -> f32> Edges<N, C> {
    /// `planes` come with the least change that counts. What the sky itself usually changes by doesn't. `change` tells
    /// how much a plane changes between two neighbours.
    fn new(
        planes: [(Vec<f32>, f32); N],
        grid: &Grid,
        is_sky: impl Fn(usize) -> bool,
        change: C,
    ) -> Self {
        let pairs = (0..grid.places() - 1)
            .filter(|place| (place + 1) % grid.across != 0)
            .filter(|&place| is_sky(place) && is_sky(place + 1));
        // So many are enough to know what is usual.
        let count = pairs.clone().count();
        let pairs: Vec<_> = pairs.step_by((count / 100_000).max(1)).collect();
        Self {
            planes: planes.map(|(mut plane, least)| {
                let changes = pairs
                    .iter()
                    .map(|&place| f64::from(change(&plane, place, place + 1)));
                let usual = 1.48 * median(changes).unwrap_or(0.0) as f32;
                let strong = (STRONGER * usual).max(least);
                plane.iter_mut().for_each(|value| *value /= strong);
                plane
            }),
            change,
        }
    }

    /// What it costs if the skyline runs between two neighbours. Along a strong edge, that is nearly nothing.
    fn cost(&self, a: usize, b: usize) -> f32 {
        const NEARLY_NOTHING: f32 = 1e-4;
        let changes = self
            .planes
            .iter()
            .map(|plane| (self.change)(plane, a, b).powi(2));
        (-changes.sum::<f32>() / 2.0).exp() + NEARLY_NOTHING
    }
}

/// The middle one of the values around each place. `COUNT` says how many that are: 9, or 25.
fn smooth<const COUNT: usize>(grid: &Grid, plane: &[f32]) -> Vec<f32> {
    let away = COUNT.isqrt() / 2;
    let middle = |place: usize| {
        let (x, y) = grid.place(place);
        let mut near = [0.0; COUNT];
        let mut count = 0;
        for other in grid.around(x, y, away) {
            near[count] = plane[other];
            count += 1;
        }
        *(near[..count].select_nth_unstable_by(count / 2, f32::total_cmp)).1
    };
    (0..grid.places()).into_par_iter().map(middle).collect()
}

/// For every place, its own value if it is good, or else the average of the nearest ones that are.
fn nearest(grid: &Grid, is_good: impl Fn(usize) -> bool, value: impl Fn(usize) -> f32) -> Vec<f32> {
    let good: Vec<_> = (0..grid.places()).map(is_good).collect();
    let count = Sums::new(grid, |place| f32::from(u8::from(good[place])));
    let sums = Sums::new(grid, |place| if good[place] { value(place) } else { 0.0 });
    let average = |place: usize| {
        let mut reach = 0;
        loop {
            let (good, _) = count.around(grid, place, reach);
            if good >= 1.0 || reach > grid.across + grid.down {
                return sums.around(grid, place, reach).0 / good.max(1.0);
            }
            reach = 2 * reach + 1;
        }
    };
    (0..grid.places()).into_par_iter().map(average).collect()
}

/// Places in rows and columns.
struct Grid {
    across: usize,
    down: usize,
    /// How many points wide and high each is.
    size: usize,
}

impl Grid {
    fn of<const N: usize>(squares: &Coarse<N>) -> Self {
        Self {
            across: squares.across,
            down: squares.down,
            size: squares.size,
        }
    }

    fn of_cells<const N: usize>(squares: &Coarse<N>) -> Self {
        Self {
            across: squares.across * CELLS,
            down: squares.down * CELLS,
            size: CELL,
        }
    }

    fn places(&self) -> usize {
        self.across * self.down
    }

    fn place(&self, number: usize) -> (usize, usize) {
        (number % self.across, number / self.across)
    }

    /// The square that a cell is in.
    fn of_cell(&self, x: usize, y: usize) -> usize {
        y / CELLS * self.across + x / CELLS
    }

    /// Those at most so many columns and rows away.
    fn around(&self, x: usize, y: usize, away: usize) -> impl Iterator<Item = usize> + use<> {
        let across = self.across;
        let columns = x.saturating_sub(away)..(x + away + 1).min(across);
        let rows = y.saturating_sub(away)..(y + away + 1).min(self.down);
        rows.flat_map(move |row| columns.clone().map(move |column| row * across + column))
    }

    /// The place so many columns to the right and so many rows down, if it is inside the picture.
    fn step(&self, place: usize, right: isize, down: isize) -> Option<usize> {
        let (x, y) = self.place(place);
        let [x, y] = [x.checked_add_signed(right)?, y.checked_add_signed(down)?];
        (x < self.across && y < self.down).then(|| y * self.across + x)
    }

    /// How much a value changes between two neighbours, apart from what it changes by on both sides of them too. Smooth
    /// light, such as the glow of a town, goes on changing there. Beside an edge, nothing does.
    fn sudden_change(&self, plane: &[f32], a: usize, b: usize) -> f32 {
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
    fn beside(&self, group: &[usize]) -> impl Iterator<Item = usize> {
        group.iter().flat_map(|&place| {
            let (x, y) = self.place(place);
            self.around(x, y, 2)
        })
    }

    /// Those that a line between two points passes. Some can come up twice.
    fn along(&self, [from, to]: [[f64; 2]; 2]) -> impl Iterator<Item = u32> + use<> {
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
    fn in_groups(
        &self,
        is_in: impl Fn(usize) -> bool,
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
                let (x, y) = self.place(group[done]);
                done += 1;
                for near in self.around(x, y, 1) {
                    if std::mem::take(&mut open[near]) {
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

/// Sums over whole rectangles, however large they are.
struct Sums {
    /// The sum of everything above and to the left of each corner.
    corners: Vec<f64>,
}

impl Sums {
    fn new(grid: &Grid, value: impl Fn(usize) -> f32) -> Self {
        let across = grid.across + 1;
        let mut corners = vec![0.0; across * (grid.down + 1)];
        for y in 0..grid.down {
            let mut row = 0.0;
            for x in 0..grid.across {
                row += f64::from(value(y * grid.across + x));
                corners[(y + 1) * across + x + 1] = corners[y * across + x + 1] + row;
            }
        }
        Self { corners }
    }

    /// The sum of all at most so many columns and rows away from a place, and how many those are.
    fn around(&self, grid: &Grid, place: usize, away: usize) -> (f32, f32) {
        let (x, y) = grid.place(place);
        let [left, top] = [x, y].map(|side| side.saturating_sub(away));
        let right = (x + away + 1).min(grid.across);
        let bottom = (y + away + 1).min(grid.down);
        let corner = |x: usize, y: usize| self.corners[y * (grid.across + 1) + x];
        let sum =
            corner(right, bottom) - corner(left, bottom) - corner(right, top) + corner(left, top);
        (sum as f32, ((right - left) * (bottom - top)) as f32)
    }
}
