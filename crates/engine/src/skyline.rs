//! Finds the skyline: the line between the sky and the foreground. Three things tell where it is:
//!
//! 1. Stars move only in the sky. Over a night they pass nearly every place in it, and none on land.
//! 2. Where the light, its colour or how much it changes from frame to frame is different all of a sudden, there may be
//!    an edge. Waves make the sea less steady than the sky, even where both are as bright as each other.
//! 3. A large part of the picture that no star ever passes is hardly sky.
//!
//! First, the cheapest line through squares of 8 x 8 points is found, then a more exact one close to it through cells
//! of 2 x 2 points. Last come the details: thin masts and twigs, and small holes.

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
const STRONGER: f32 = 5.0;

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
    /// The sums of all that count: how much they do, their light, and how many times as bright as the glow they
    /// are, as it is and squared.
    squares: Coarse<6>,
    /// Whether a star passed each cell.
    starry: Vec<bool>,
}

impl Glimpse {
    /// `lines` are those that the frame's stars draw in the upright picture, and `turn` is how it is turned to get that.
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
            squares,
        }
    }

    pub fn add(&mut self, glimpse: &Glimpse) {
        let squares = self.squares.values.iter_mut().zip(&glimpse.squares.values);
        for (sums, &[weight, red, green, blue, brighter]) in squares {
            let more = [1.0, red, green, blue, brighter, brighter * brighter];
            for (sum, more) in sums.iter_mut().zip(more) {
                *sum += weight * more;
            }
        }
        for &cell in &glimpse.starry {
            self.starry[cell as usize] = true;
        }
    }

    /// Finds the skyline. `foreground` is the average of all dark frames. `None` if hardly any star shows where the sky is.
    pub fn skyline(&self, foreground: &Picture, turn: Turn) -> Option<Skyline> {
        let squares = Grid::of(&self.squares);
        let is_sky = self.coarse_line(&squares)?;
        let cells = Grid::of_cells(&self.squares);
        let light = cells_of(foreground, &cells);
        let sky_light = sky_light(&light, &cells, &is_sky, &squares);
        let is_sky = fine_line(&light, &cells, &is_sky, &squares, &self.starry);
        let is_sky = with_details(is_sky, &light, &cells, &sky_light, &squares, &self.starry);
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
        const NO_STARS: f32 = 3.0;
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
        let [brighter, squared] = [average(4), average(5)];
        let steadiness = |square: usize| {
            let change = (squared[square] - brighter[square].powi(2)).max(0.0).sqrt();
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
        let edges = Edges::new(planes, grid, |square| starry[square]);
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

/// A bright star leaves some light beside its trail, which looks like something in the sky. What really stands in front
/// of the sky is darker.
fn without_bright_islands(
    mut is_sky: Vec<bool>,
    grid: &Grid,
    light: impl Fn(usize) -> f32,
) -> Vec<bool> {
    /// Something that covers a larger part of the picture is no star.
    const LARGEST: f64 = 0.001;
    const AS_BRIGHT: f64 = 0.8;
    let mut islands = Vec::new();
    grid.groups(
        |square| !is_sky[square],
        |group| {
            if group.len() as f64 > LARGEST * grid.places() as f64 {
                return;
            }
            let of = |square: usize| f64::from(light(square));
            let around = group.iter().flat_map(|&square| {
                let (x, y) = grid.place(square);
                grid.around(x, y, 2)
            });
            let around = median(around.filter(|&square| is_sky[square]).map(of));
            let own = median(group.iter().copied().map(of));
            if own
                .zip(around)
                .is_some_and(|(own, around)| own > AS_BRIGHT * around)
            {
                islands.extend_from_slice(group);
            }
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

/// How bright the open sky is around each square.
///
/// Stars shine through trees too, so many of the squares in the sky are full of leaves. The brighter ones aren't. The
/// sky can also be darker here than there, such as right above the horizon, but only little by little.
fn sky_light(light: &[[f32; 3]], cells: &Grid, is_sky: &[bool], squares: &Grid) -> Vec<f32> {
    /// The open sky is looked for so many squares away, further if there aren't enough in the sky.
    const AWAY: usize = 20;
    const ENOUGH: usize = 8;
    /// So many of the squares on each side show it well enough.
    const SOME: usize = 7;
    /// The part of its light that the sky loses at most from one square to the next.
    const FADES: f32 = 0.015;
    let of_square = |square: usize| {
        let (x, y) = squares.place(square);
        let rows = (0..CELLS).map(|down| (y * CELLS + down) * cells.across + x * CELLS);
        let cells = rows.flat_map(|row| &light[row..][..CELLS]);
        let mut all: Vec<_> = cells.map(|light| brightness(*light)).collect();
        // What stars left in the average makes the other cells brighter.
        let (_, dark, _) = all.select_nth_unstable_by(CELLS * CELLS / 4, f32::total_cmp);
        *dark
    };
    let of_squares: Vec<_> = (0..squares.places())
        .into_par_iter()
        .map(|square| is_sky[square].then(|| of_square(square)))
        .collect();
    let around = |square: usize| {
        let (x, y) = squares.place(square);
        let mut away = AWAY;
        loop {
            let step = away.div_ceil(SOME);
            let near = |place: usize, places: usize| {
                let first = place - place.min(away) / step * step;
                (first..places.min(place + away + 1)).step_by(step)
            };
            let mut some: Vec<_> = near(y, squares.down)
                .flat_map(|row| near(x, squares.across).map(move |column| (column, row)))
                .filter_map(|(column, row)| {
                    let far = (column.abs_diff(x) as f32).hypot(row.abs_diff(y) as f32);
                    Some(of_squares[row * squares.across + column]? * (-FADES * far).exp())
                })
                .collect();
            if some.len() >= ENOUGH || away > squares.across + squares.down {
                let bright = 3 * some.len() / 4;
                return match some.is_empty() {
                    true => 0.0,
                    false => *some.select_nth_unstable_by(bright, f32::total_cmp).1,
                };
            }
            away *= 2;
        }
    };
    (0..squares.places()).into_par_iter().map(around).collect()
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
        let average = |cell: usize| {
            let (x, y) = cells.place(cell);
            let (mut sum, mut all) = ([0.0; 3], 0.0);
            for near in cells.around(x, y, 1) {
                let (column, row) = cells.place(near);
                let share = 1.0 / (1 + column.abs_diff(x) + row.abs_diff(y)) as f32;
                (0..3).for_each(|n| sum[n] += share * light[near][n]);
                all += share;
            }
            value(sum.map(|sum| sum / all))
        };
        (0..cells.places()).into_par_iter().map(average).collect()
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
    let edges = Edges::new(planes, cells, |cell| is_sky[cell]);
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

/// Corrects what is too small for the line to follow. Masts and twigs are much darker than the sky, so they are taken out
/// of it. Holes aren't, and stars pass them as often as the sky, so they are added to it.
fn with_details(
    mut is_sky: Vec<bool>,
    light: &[[f32; 3]],
    cells: &Grid,
    sky_light: &[f32],
    squares: &Grid,
    starry: &[bool],
) -> Vec<bool> {
    /// How much darker than the sky something has to be, as a part of its light, and at least so many times the noise.
    const DARKER: f64 = 0.25;
    const NOISE: f64 = 5.0;
    /// How much darker it is than the sky right around it, as a part of the sky's light.
    const EDGE: f32 = 0.05;
    /// Fewer cells are a speck of noise.
    const SPECK: usize = 16;
    /// Stars pass a hole at least so many times as often as other places in the sky.
    const AS_OFTEN: f64 = 0.25;
    let compared = |cell: usize| {
        let (x, y) = cells.place(cell);
        let (mut sum, mut all) = (0.0, 0.0);
        for near in cells.around(x, y, 1) {
            let (column, row) = cells.place(near);
            let share = 1.0 / (1 + 2 * (column.abs_diff(x) + row.abs_diff(y))) as f32;
            sum += share * brightness(light[near]);
            all += share;
        }
        let of_sky = sky_light[squares.of_cell(x, y)];
        sum / all / of_sky.max(1e-9)
    };
    let compared: Vec<_> = (0..cells.places()).into_par_iter().map(compared).collect();
    let some = (0..cells.places()).step_by(7).filter(|&cell| is_sky[cell]);
    let some: Vec<_> = some.map(|cell| f64::from(compared[cell])).collect();
    let usual = median(some.iter().copied()).unwrap_or(1.0);
    let noise = 1.48 * median(some.iter().map(|value| (value - usual).abs())).unwrap_or(0.0);
    let darkest = (usual - (DARKER * usual).max(NOISE * noise)) as f32;
    let is_dark = |cell: usize| {
        let (x, y) = cells.place(cell);
        let of_sky = sky_light[squares.of_cell(x, y)];
        // A cell beside something dark is brighter than what is around it.
        let is_darker = || brightness(light[cell]) <= compared[cell] * of_sky.max(1e-9);
        is_sky[cell] && compared[cell] < darkest && is_darker()
    };
    let dark: Vec<_> = (0..cells.places()).into_par_iter().map(is_dark).collect();
    let mut changed = Vec::new();
    cells.groups(
        |cell| dark[cell],
        |group| {
            let around = group.iter().flat_map(|&cell| {
                let (x, y) = cells.place(cell);
                cells.around(x, y, 2)
            });
            let around = around.filter(|&near| is_sky[near] && !dark[near]);
            let average = |(sum, count): (f32, f32)| sum / count.max(1.0);
            let add = |(sum, count): (f32, f32), cell: usize| (sum + compared[cell], count + 1.0);
            let inside = average(group.iter().copied().fold((0.0, 0.0), add));
            let (sum, count) = around.fold((0.0, 0.0), add);
            // Where the sky only fades, such as right above the horizon, there is no edge.
            if count == 0.0 || average((sum, count)) - inside >= EDGE {
                changed.extend_from_slice(group);
            }
        },
    );
    for cell in changed.drain(..) {
        is_sky[cell] = false;
    }
    cells.groups(
        |cell| !is_sky[cell],
        |group| {
            if group.len() < SPECK {
                changed.extend_from_slice(group);
            }
        },
    );
    for cell in changed.drain(..) {
        is_sky[cell] = true;
    }

    let part_starry = |cells: &mut dyn Iterator<Item = usize>| {
        let (mut starry_ones, mut all) = (0, 0);
        for cell in cells {
            starry_ones += usize::from(starry[cell]);
            all += 1;
        }
        starry_ones as f64 / (all as f64).max(1.0)
    };
    let usual = part_starry(&mut (0..cells.places()).filter(|&cell| is_sky[cell]));
    cells.groups(
        |cell| !is_sky[cell] && (starry[cell] || compared[cell] >= darkest),
        |group| {
            let part = part_starry(&mut group.iter().copied());
            if group.len() >= SPECK && part > 0.0 && part >= AS_OFTEN * usual {
                changed.extend_from_slice(group);
            }
        },
    );
    for cell in changed {
        is_sky[cell] = true;
    }
    is_sky
}

/// What changes from place to place, and by how much it has to change for an edge.
struct Edges<const N: usize> {
    planes: [Vec<f32>; N],
}

impl<const N: usize> Edges<N> {
    /// `planes` come with the least change that counts. What the sky itself usually changes by doesn't.
    fn new(planes: [(Vec<f32>, f32); N], grid: &Grid, is_sky: impl Fn(usize) -> bool) -> Self {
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
                    .map(|&place| f64::from((plane[place + 1] - plane[place]).abs()));
                let usual = 1.48 * median(changes).unwrap_or(0.0) as f32;
                let strong = (STRONGER * usual).max(least);
                plane.iter_mut().for_each(|value| *value /= strong);
                plane
            }),
        }
    }

    /// What it costs if the skyline runs between two places. Along a strong edge that is nearly nothing.
    fn cost(&self, a: usize, b: usize) -> f32 {
        const NEARLY_NOTHING: f32 = 1e-4;
        let change: f32 = (self.planes.iter())
            .map(|plane| (plane[a] - plane[b]).powi(2))
            .sum();
        (-change / 2.0).exp() + NEARLY_NOTHING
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

    /// Finds all groups of places that touch each other, at a corner too.
    fn groups(&self, is_in: impl Fn(usize) -> bool, mut found: impl FnMut(&[usize])) {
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
            found(&group);
        }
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
