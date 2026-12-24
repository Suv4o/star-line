//! Finds the stars in one frame and measures where they are.
//!
//! This is done while the frame is being read, on the processor and before it is developed, so that it needs
//! neither the graphics card nor a second look at the photo. Much of what is found isn't a star: lamps, hot
//! pixels, waves, edges of clouds. What moves like the sky is only known once several frames are compared.

use libraw::{Layout, Turn};

use crate::photo::{FinishedFrame, Frame};
use crate::raw::{RawFrame, colour_at};
use crate::srgb;

/// A spot of light that may be a star.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Star {
    /// Where it is in the upright picture, in pixels from the centre of the top left one: how far to the right
    /// and how far down. For a star that moved during the exposure, this is the middle of the piece of trail it drew.
    pub place: [f64; 2],
    /// All of its light, to tell bright ones from faint ones.
    pub light: f32,
}

/// The most stars that are kept from one frame, the brightest ones. A dark sky shows many more than are needed.
const MOST: usize = 1500;

/// How many times stronger than the noise a spot has to be.
const LEAST_STRENGTH: f32 = 6.0;

/// The least noise that is assumed, as light. Pictures without any would otherwise be full of spots.
const LEAST_NOISE: f32 = 2e-5;

/// Finished photos at least this wide or high are looked at in cells of two by two points, like RAW files.
const LARGE: usize = 3000;

/// A piece of trail at least this long, in cells, is placed by its two ends.
const LONG: f64 = 8.0;

/// The green light of a frame, which most photosites record, in cells of one point or two by two.
struct Cells {
    width: usize,
    height: usize,
    /// How many points wide a cell is.
    points: usize,
    light: Vec<f32>,
}

/// The most memory this takes for each value or point of a frame, in bytes.
pub(crate) const MEMORY_PER_POINT: usize = 2;

/// Finds the brightest stars of a frame, the brightest first. `turn` is how the picture is turned upright.
pub(crate) fn find(frame: &Frame, turn: Turn) -> Vec<Star> {
    let (width, height) = frame.size();
    let mut cells = match frame {
        Frame::Raw(frame) => Cells::from_raw(frame),
        Frame::Finished(frame) => Cells::from_finished(frame),
    };
    if cells.width < 2 * BLOCK || cells.height < 2 * BLOCK {
        return Vec::new();
    }
    cells.take_away_the_sky();
    cells.smooth();
    let noise = cells.noise();
    let mut stars = cells.spots(&noise);
    stars.sort_by(|a, b| {
        let by_place = a.place[1].total_cmp(&b.place[1]);
        b.light.total_cmp(&a.light).then(by_place)
    });
    stars.truncate(MOST);
    for star in &mut stars {
        star.place = upright(star.place, (width as f64, height as f64), turn);
    }
    stars
}

/// Where a place in a picture is after the picture is turned upright.
fn upright([x, y]: [f64; 2], (width, height): (f64, f64), turn: Turn) -> [f64; 2] {
    match turn {
        Turn::None => [x, y],
        Turn::Half => [width - 1.0 - x, height - 1.0 - y],
        Turn::Left => [y, width - 1.0 - x],
        Turn::Right => [height - 1.0 - y, x],
    }
}

/// The sky's own light is measured in blocks of this many cells across and down.
const BLOCK: usize = 8;

/// The noise is measured in squares of this many cells across and down.
const SQUARE: usize = 64;

impl Cells {
    fn from_raw(frame: &RawFrame) -> Self {
        const POINTS: usize = 2;
        let crop = frame.crop;
        let (width, height) = (crop.width / POINTS, crop.height / POINTS);
        let per_point = frame.values_per_point;
        let has_all_colours = matches!(frame.layout, Layout::AllColours);
        // The green one of three.
        let (colours, green) = if has_all_colours { (3, 1) } else { (1, 0) };

        // For each point of a row, the black level and what makes light of a value, which is 0 where there is no
        // green. The rows of a mosaic repeat, so there are only a few kinds.
        let levels = &frame.levels;
        let kinds: Vec<(Vec<f32>, Vec<f32>)> = (0..levels.rows)
            .map(|row| {
                let level = |x: usize| {
                    let column = (crop.left + x) % levels.columns;
                    let [black, strength] = levels.black_and_strength
                        [(row * levels.columns + column) * colours + green];
                    let is_green = has_all_colours || colour_at(frame.layout, row, column) == 1;
                    (black, if is_green { strength } else { 0.0 })
                };
                (0..width * POINTS).map(level).unzip()
            })
            .collect();

        let mut light = vec![0.0; width * height];
        let mut greens = vec![0.0_f32; width];
        let mut only_green = Vec::new();
        for (y, cells) in light.chunks_exact_mut(width).enumerate() {
            greens.fill(0.0);
            for row in crop.top + y * POINTS..crop.top + (y + 1) * POINTS {
                let first = (row * frame.width + crop.left) * per_point;
                let mut values = &frame.values[first..][..width * POINTS * per_point];
                if per_point > 1 {
                    only_green.clear();
                    only_green.extend(values.chunks_exact(per_point).map(|point| point[green]));
                    values = &only_green;
                }
                let (blacks, strengths) = &kinds[row % levels.rows];
                let (values, _) = values.as_chunks::<POINTS>();
                let (blacks, _) = blacks.as_chunks::<POINTS>();
                let (strengths, _) = strengths.as_chunks::<POINTS>();
                let cells = cells.iter_mut().zip(&mut greens);
                for (((cell, greens), values), (blacks, strengths)) in
                    cells.zip(values).zip(blacks.iter().zip(strengths))
                {
                    for side in 0..POINTS {
                        let light = (f32::from(values[side]) - blacks[side]) * strengths[side];
                        *cell += light.min(1.0);
                        *greens += f32::from(u8::from(strengths[side] > 0.0));
                    }
                }
            }
            for (cell, greens) in cells.iter_mut().zip(&greens) {
                *cell /= greens.max(1.0);
            }
        }
        Self {
            width,
            height,
            points: POINTS,
            light,
        }
    }

    fn from_finished(frame: &FinishedFrame) -> Self {
        let is_large = frame.width.max(frame.height) >= LARGE;
        let points = if is_large { 2 } else { 1 };
        let (width, height) = (frame.width / points, frame.height / points);
        let green = |x: usize, y: usize| {
            srgb::decode(frame.values[(y * frame.width + x) * frame.values_per_point + 1])
        };
        let mut light = Vec::with_capacity(width * height);
        for y in 0..height {
            light.extend((0..width).map(|x| {
                let (left, top) = (x * points, y * points);
                let sum: f32 = (0..points * points)
                    .map(|place| green(left + place % points, top + place / points))
                    .sum();
                sum / (points * points) as f32
            }));
        }
        Self {
            width,
            height,
            points,
            light,
        }
    }

    /// Takes away the light of the empty sky, and whatever else changes slowly from place to place.
    fn take_away_the_sky(&mut self) {
        let (across, down) = (self.width / BLOCK, self.height / BLOCK);
        let mut blocks = vec![0.0_f32; across * down];
        for (y, row) in self.light.chunks_exact(self.width).enumerate() {
            let Some(blocks) = blocks.get_mut(y / BLOCK * across..(y / BLOCK + 1) * across) else {
                break;
            };
            for (block, cells) in blocks.iter_mut().zip(row.as_chunks::<BLOCK>().0) {
                *block += cells.iter().sum::<f32>() / (BLOCK * BLOCK) as f32;
            }
        }
        // The one in the middle of 25 isn't moved by a star in some of them.
        let mut sky = Vec::with_capacity(blocks.len());
        for y in 0..down {
            for x in 0..across {
                let mut near = [0.0; 25];
                for (place, near) in near.iter_mut().enumerate() {
                    let column = (x + place % 5).saturating_sub(2).min(across - 1);
                    let row = (y + place / 5).saturating_sub(2).min(down - 1);
                    *near = blocks[row * across + column];
                }
                sky.push(*near.select_nth_unstable_by(12, f32::total_cmp).1);
            }
        }
        let sky = Coarse {
            across,
            down,
            size: BLOCK,
            values: sky,
        };
        let mut row_of_sky = vec![0.0; self.width];
        for (y, row) in self.light.chunks_exact_mut(self.width).enumerate() {
            sky.row(y, &mut row_of_sky);
            for (light, sky) in row.iter_mut().zip(&row_of_sky) {
                *light -= sky;
            }
        }
    }

    /// Spreads the light a little (a Gaussian with a sigma of one cell), which weakens the noise more than the
    /// stars.
    fn smooth(&mut self) {
        const WEIGHTS: [f32; 4] = [0.399_05, 0.242_04, 0.054_01, 0.004_43]; // the middle, then each side
        let width = self.width;
        let mut longer = vec![0.0; width + 6];
        let mut along_rows = |from: &[f32], to: &mut [f32]| {
            // Beyond the ends, the light goes on as it is there.
            longer[..3].fill(from[0]);
            longer[3..width + 3].copy_from_slice(from);
            longer[width + 3..].fill(from[width - 1]);
            for (to, from) in to.iter_mut().zip(from) {
                *to = WEIGHTS[0] * from;
            }
            for (away, weight) in WEIGHTS.into_iter().enumerate().skip(1) {
                let sides = longer[3 - away..].iter().zip(&longer[3 + away..]);
                for (to, (left, right)) in to.iter_mut().zip(sides) {
                    *to += weight * (left + right);
                }
            }
        };
        // The rows around the one that is being worked out, before it is replaced.
        let mut smoothed = vec![0.0; self.light.len()];
        for (from, to) in (self.light.chunks_exact(width)).zip(smoothed.chunks_exact_mut(width)) {
            along_rows(from, to);
        }
        let last = self.height - 1;
        for (y, to) in self.light.chunks_exact_mut(width).enumerate() {
            let row = |y: usize| &smoothed[y.min(last) * width..][..width];
            for (to, from) in to.iter_mut().zip(row(y)) {
                *to = WEIGHTS[0] * from;
            }
            for (away, weight) in WEIGHTS.into_iter().enumerate().skip(1) {
                let (above, below) = (row(y.saturating_sub(away)), row(y + away));
                for ((to, above), below) in to.iter_mut().zip(above).zip(below) {
                    *to += weight * (above + below);
                }
            }
        }
    }

    /// The sigma of the noise around each place.
    fn noise(&self) -> Coarse {
        let (across, down) = (self.width.div_ceil(SQUARE), self.height.div_ceil(SQUARE));
        let mut values = Vec::with_capacity(across * down);
        let mut sizes = Vec::with_capacity(SQUARE * SQUARE / 2);
        for y in 0..down {
            for x in 0..across {
                sizes.clear();
                // Every second cell is enough to know.
                for row in (y * SQUARE..((y + 1) * SQUARE).min(self.height)).step_by(2) {
                    let (from, to) = (x * SQUARE, ((x + 1) * SQUARE).min(self.width));
                    let row = &self.light[row * self.width..][from..to];
                    sizes.extend(row.iter().map(|light| light.abs()));
                }
                let middle = sizes.len() / 2;
                let (_, middle, _) = sizes.select_nth_unstable_by(middle, f32::total_cmp);
                // Half of all Gaussian noise is within 0.67 sigma.
                values.push((1.4826 * *middle).max(LEAST_NOISE));
            }
        }
        Coarse {
            across,
            down,
            size: SQUARE,
            values,
        }
    }

    /// Finds the spots that stand out from the noise.
    fn spots(&self, noise: &Coarse) -> Vec<Star> {
        let mut stands_out = vec![false; self.light.len()];
        let mut row_of_noise = vec![0.0; self.width];
        let rows = self.light.chunks_exact(self.width);
        for (y, (light, stands_out)) in rows
            .zip(stands_out.chunks_exact_mut(self.width))
            .enumerate()
        {
            noise.row(y, &mut row_of_noise);
            for ((stands_out, light), noise) in stands_out.iter_mut().zip(light).zip(&row_of_noise)
            {
                *stands_out = *light > LEAST_STRENGTH * noise;
            }
        }
        let mut stars = Vec::new();
        let (mut open, mut spot) = (Vec::new(), Vec::new());
        for start in 0..stands_out.len() {
            if !stands_out[start] {
                continue;
            }
            // Collect the cells that touch each other.
            stands_out[start] = false;
            spot.clear();
            open.push(start);
            let mut is_cut_off = false;
            while let Some(cell) = open.pop() {
                spot.push(cell);
                let (x, y) = (cell % self.width, cell / self.width);
                if x == 0 || y == 0 || x == self.width - 1 || y == self.height - 1 {
                    is_cut_off = true;
                    continue;
                }
                for row in y - 1..=y + 1 {
                    let first = row * self.width + x - 1;
                    for (next, stands_out) in (first..).zip(&mut stands_out[first..first + 3]) {
                        if *stands_out {
                            *stands_out = false;
                            open.push(next);
                        }
                    }
                }
            }
            if !is_cut_off {
                stars.extend(self.star(&spot));
            }
        }
        stars
    }

    /// Measures a spot. `None` if it is too small, or too wide for a star.
    fn star(&self, spot: &[usize]) -> Option<Star> {
        const FEWEST_CELLS: usize = 4;
        const WIDEST: f64 = 14.0;
        if spot.len() < FEWEST_CELLS {
            return None; // a hot pixel, or noise
        }
        let cells = || {
            spot.iter().map(|&cell| {
                let (x, y) = (cell % self.width, cell / self.width);
                (f64::from(self.light[cell]), x as f64, y as f64)
            })
        };
        let light: f64 = cells().map(|(light, ..)| light).sum();
        let average = |value: &dyn Fn(f64, f64) -> f64| {
            let sum: f64 = cells().map(|(light, x, y)| light * value(x, y)).sum();
            sum / light
        };
        let mut centre = [average(&|x, _| x), average(&|_, y| y)];
        // How its light is spread tells how long and wide it is, and which way it points.
        let xx = average(&|x, _| (x - centre[0]).powi(2));
        let yy = average(&|_, y| (y - centre[1]).powi(2));
        let xy = average(&|x, y| (x - centre[0]) * (y - centre[1]));
        let (middle, half) = ((xx + yy) / 2.0, ((xx - yy) / 2.0).hypot(xy));
        // An even line of a length l has a variance of l² / 12.
        let length = (12.0 * (middle + half)).sqrt();
        let width = (12.0 * (middle - half).max(0.0)).sqrt();
        if width > WIDEST || length > self.width.max(self.height) as f64 / 10.0 {
            return None;
        }
        if length > LONG && length > 2.5 * width {
            let angle = (2.0 * xy).atan2(xx - yy) / 2.0;
            let direction = [angle.cos(), angle.sin()];
            if let Some(middle) = self.middle_of_piece(centre, direction, length) {
                centre = [0, 1].map(|i| centre[i] + middle * direction[i]);
            }
        }
        let points = self.points as f64;
        Some(Star {
            place: centre.map(|cells| cells * points + (points - 1.0) / 2.0),
            light: light as f32,
        })
    }

    /// Looks for the two ends of a long piece of trail, and returns how far its middle is from `centre`.
    ///
    /// A star twinkles while it draws the piece, and a faint one is partly lost in the noise. Both move the
    /// centre of its light by more than half a point with a long lens, but not its ends.
    fn middle_of_piece(&self, centre: [f64; 2], direction: [f64; 2], length: f64) -> Option<f64> {
        const STEP: f64 = 0.5;
        // The light along the piece, averaged over three cells across it.
        let along = |place: i32| {
            let along = f64::from(place) * STEP;
            let sum: Option<f32> = [-1.0, 0.0, 1.0]
                .into_iter()
                .map(|across| {
                    self.light_at(
                        centre[0] + along * direction[0] - across * direction[1],
                        centre[1] + along * direction[1] + across * direction[0],
                    )
                })
                .sum();
            sum.map(|sum| sum / 3.0)
        };
        let inner = (0.3 * length / STEP) as i32;
        let mut typical: Vec<_> = (-inner..=inner).map(along).collect::<Option<_>>()?;
        typical.sort_unstable_by(f32::total_cmp);
        let half = typical[typical.len() / 2] / 2.0;
        // It may go on for a while beyond what stood out from the noise.
        let furthest = (length / STEP) as i32 + 20;
        let end = |side: i32| {
            let mut before = along(side * inner)?;
            for place in inner + 1..furthest {
                let here = along(side * place)?;
                if here < half && along(side * (place + 1))? < half && before > here {
                    let share = f64::from((before - half) / (before - here)).clamp(0.0, 1.0);
                    return Some(f64::from(side) * (f64::from(place - 1) + share) * STEP);
                }
                before = here;
            }
            None
        };
        Some((end(-1)? + end(1)?) / 2.0)
    }

    /// The light at a place between cells. `None` outside the picture.
    fn light_at(&self, x: f64, y: f64) -> Option<f32> {
        let is_inside =
            x >= 0.0 && y >= 0.0 && x < (self.width - 1) as f64 && y < (self.height - 1) as f64;
        if !is_inside {
            return None;
        }
        let (right, down) = (x.fract() as f32, y.fract() as f32);
        let at = y as usize * self.width + x as usize;
        let row = |at: usize| self.light[at] * (1.0 - right) + self.light[at + 1] * right;
        Some(row(at) * (1.0 - down) + row(at + self.width) * down)
    }
}

/// Values that change slowly over a picture: one for each square of cells.
struct Coarse {
    across: usize,
    down: usize,
    /// How many cells wide and high each square is.
    size: usize,
    values: Vec<f32>,
}

impl Coarse {
    /// The values for one row of cells, evenly blended from the middle of a square to the middle of the next.
    fn row(&self, y: usize, row: &mut [f32]) {
        let share = |cells: usize| (cells as f32 + 0.5) / self.size as f32;
        let at = (share(y) - 0.5).clamp(0.0, (self.down - 1) as f32);
        let square =
            |down: usize| &self.values[down.min(self.down - 1) * self.across..][..self.across];
        let (above, below) = (square(at as usize), square(at as usize + 1));
        let blended: Vec<_> = (above.iter().zip(below))
            .map(|(above, below)| above + (below - above) * at.fract())
            .collect();
        let (first, others) = row.split_at_mut((self.size / 2).min(row.len()));
        first.fill(blended[0]);
        for (left, cells) in others.chunks_mut(self.size).enumerate() {
            let [left, right] = [left, left + 1].map(|square| blended[square.min(self.across - 1)]);
            for (cell, value) in cells.iter_mut().enumerate() {
                *value = left + (right - left) * share(cell);
            }
        }
    }
}
