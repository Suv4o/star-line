//! Finds the stars in one frame and measures where they are.
//!
//! This is done on the processor right after a frame was read, before it is developed, so that it doesn't need the
//! graphics card. Much of what is found isn't a star: lamps, hot pixels, waves, edges of clouds. What moves like the
//! sky is only known once several frames are compared, so when a frame is stacked, its stars are found again.

use std::ops::Range;

use libraw::{Layout, Turn};

use crate::coarse::{Coarse, EDGE};
use crate::known_stars::Spots;
use crate::photo::{FinishedFrame, Frame};
use crate::picture::turned_size;
use crate::raw::RawFrame;

/// A spot of light that may be a star.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Star {
    /// Where it is in the upright picture, in pixels from the centre of the top left one: how far to the right
    /// and how far down. For a star that moved during the exposure, this is the middle of the piece of trail it drew.
    pub place: [f64; 2],
    /// All of its light that stands out from the noise, to tell bright ones from faint ones.
    pub light: f32,
    /// All of its light, for comparing it with the same star in another frame. `None` if the camera couldn't
    /// record all of it, or if it is one of the fainter ones.
    pub whole_light: Option<f32>,
    /// Whether it can also be a bump of the dusk: it is close to the land, and weak or not quite as sharp as a star.
    pub can_be_a_bump: bool,
}

/// What the stars of a frame are measured with, and the noise they stand out from.
pub(crate) struct Found {
    /// The brightest first.
    pub stars: Vec<Star>,
    /// All the spots that could be stars, also fainter ones and those close to the land.
    pub spots: Spots,
    /// The sigma of the noise in the smoothed green light, for squares of the picture before it is turned upright.
    pub noise: Coarse<1>,
    /// How far the light of a star typically spreads to the sides of its way: the sigma of a Gaussian, in pixels.
    /// `None` without bright stars.
    pub spread: Option<f64>,
}

/// The most stars that are kept from one frame, the brightest ones. A dark sky shows many more than are needed.
const MOST: usize = 1500;

/// How many stars of a frame are compared with the same ones in other frames, the brightest ones.
const COMPARED: usize = 400;

/// How many times stronger than the noise a spot has to be.
const LEAST_STRENGTH: f32 = 6.0;

/// The sigma of noise that nobody can see, as light. Whatever has less is treated as if it had this much. Pictures
/// without any noise would otherwise be full of spots.
pub(crate) const UNSEEN_NOISE: f32 = 2e-5;

/// Photos that are less wide or high than this many points show no sky worth looking at.
const SMALLEST: usize = 4 * BLOCK;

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

/// How carefully stars are looked for.
#[derive(Clone, Copy)]
enum Search<'a> {
    /// The sky model needs only some of the stars, and copes with other spots.
    Simple,
    /// For the picture, every star counts, and nothing else does. This needs the glow that was taken away.
    Thorough(&'a Coarse<1>),
}

/// A star and the piece of trail that it drew, in cells.
struct Spot {
    star: Star,
    middle: [f64; 2],
    /// From the middle to one of its ends.
    half: [f64; 2],
    /// The variance of its light to the sides.
    variance: f64,
    /// All the cells that stand out from the noise.
    cells: Vec<usize>,
}

/// Where a frame's stars are. Everything else in it can be noise, land or cloud.
pub(crate) struct StarPlaces {
    /// How many cells are in each row.
    pub across: usize,
    /// How many points wide and high a cell is.
    pub points: usize,
    /// For each cell, how much of its light belongs to a star, from 0 to 255.
    pub shares: Vec<u8>,
}

/// About how many bytes it takes to find the stars of a photo with so many points.
pub(crate) fn memory_for(points: usize, is_raw: bool) -> usize {
    // Two copies of the light, and a mark for what stands out.
    const PER_CELL: usize = 9;
    let is_large = is_raw || points >= LARGE * LARGE;
    let cells = if is_large { points / 4 } else { points };
    cells.saturating_mul(PER_CELL)
}

/// Whether a picture is large enough to show stars.
pub(crate) fn is_large_enough((width, height): (usize, usize)) -> bool {
    width.min(height) >= SMALLEST
}

/// Finds the brightest stars of a frame that is large enough. `turn` is how the picture is turned upright.
pub(crate) fn find(frame: &Frame, turn: Turn) -> Found {
    /// So many bright stars tell how far their light spreads.
    const FOR_SPREAD: usize = 50;
    /// The variance that smoothing adds.
    const SMOOTHED: f64 = 1.0;
    let (width, height) = frame.size();
    let (mut cells, glow) = Cells::with_stars_only(frame);
    let noise = cells.noise();
    let least_noise = at_least_unseen(&noise);
    let mut spots = cells.spots(&least_noise, Search::Simple);
    spots.sort_by(|a, b| {
        let by_place = a.star.place[1].total_cmp(&b.star.place[1]);
        b.star.light.total_cmp(&a.star.light).then(by_place)
    });
    let upright = |place| upright(place, (width as f64, height as f64), turn);
    spots.truncate(MOST);
    for spot in spots.iter_mut().take(COMPARED) {
        spot.star.whole_light = cells.whole_light(spot, &glow);
    }
    let mut variances: Vec<_> = (spots.iter())
        .filter(|spot| spot.star.whole_light.is_some())
        .take(FOR_SPREAD)
        .map(|spot| spot.variance - SMOOTHED)
        .collect();
    variances.sort_unstable_by(f64::total_cmp);
    let spread = variances.get(variances.len() / 2);
    // A star next to the land counts in the picture if others confirm it, so none of those may be hidden.
    cells.correct_edges(&glow);
    let all = cells.spots(&least_noise, Search::Simple).into_iter();
    let all = all.map(|Spot { star, .. }| (upright(star.place), star.light));
    let all = Spots::new(all);
    let stars = spots.into_iter().map(|Spot { star, .. }| Star {
        place: upright(star.place),
        ..star
    });
    Found {
        stars: stars.collect(),
        spots: all,
        noise: Coarse {
            size: noise.size * cells.points,
            ..noise
        },
        spread: spread.map(|variance| variance.max(0.1).sqrt() * cells.points as f64),
    }
}

/// Finds the places where a frame that is large enough shows stars, before its picture is turned upright. A spot of
/// light is only a star if `is_star` says so for its place in the upright picture.
pub(crate) fn places(frame: &Frame, turn: Turn, is_star: impl Fn(&Star) -> bool) -> StarPlaces {
    /// So many cells around what stands out from the noise can still belong to the star.
    const AROUND: usize = 3;
    /// How many times as strong as the noise light has to be there: from the first on it counts a little, and from the
    /// second on completely. That is for the faintest stars, and `BRIGHT` for bright ones. There is more noise in a
    /// single point than in the smoothed light, and most in red and blue. A faint star has it all over, but a bright
    /// one would get a rim of coloured points.
    const FAINT: [f32; 2] = [2.0, 6.0];
    const BRIGHT: [f32; 2] = [6.0, 16.0];
    /// How strong the first of these are, as parts of the strongest light of the star.
    const PARTS: [f32; 2] = [0.25, 0.75];
    let (width, height) = frame.size();
    let (mut cells, glow) = Cells::with_stars_only(frame);
    let noise = at_least_unseen(&cells.noise());
    cells.correct_edges(&glow);
    let mut shares = vec![0; cells.light.len()];
    let spots = cells.spots(&noise, Search::Thorough(&glow));
    let spots = spots.into_iter().filter(|spot| {
        let place = upright(spot.star.place, (width as f64, height as f64), turn);
        is_star(&Star { place, ..spot.star })
    });
    let strength = |place: usize| {
        let [noise] = noise.at(place % cells.width, place / cells.width);
        cells.light[place] / noise
    };
    for spot in spots {
        let strongest = spot.cells.iter().map(|&cell| strength(cell));
        let strongest = strongest.fold(0.0, f32::max);
        let [from, to] = [0, 1].map(|end| (PARTS[end] * strongest).clamp(FAINT[end], BRIGHT[end]));
        for cell in spot.cells {
            // No spot touches the edge, but what is around it can.
            let (x, y) = (cell % cells.width, cell / cells.width);
            for row in y.saturating_sub(AROUND)..=(y + AROUND).min(cells.height - 1) {
                for column in x.saturating_sub(AROUND)..=(x + AROUND).min(cells.width - 1) {
                    let place = row * cells.width + column;
                    if shares[place] == 0 {
                        let share = (strength(place) - from) / (to - from);
                        shares[place] = (255.0 * share.clamp(0.0, 1.0)) as u8;
                    }
                }
            }
        }
    }
    StarPlaces {
        across: cells.width,
        points: cells.points,
        shares,
    }
}

/// How much the light of the brightest spots is spread, from the light and the variance of each. `None` if there are none.
fn usual_variance(mut brightest: Vec<(f32, f64)>) -> Option<f64> {
    const BRIGHTEST: usize = 50;
    brightest.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    brightest.truncate(BRIGHTEST);
    brightest.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
    brightest
        .get(brightest.len() / 2)
        .map(|(_, variance)| *variance)
}

/// Which part of the variance of a star's light is seen, if its strongest light is so many `times` as strong as the
/// weakest that counts. Of a faint one, only the tip stands out.
fn part_that_shows(times: f32) -> f64 {
    // For a Gaussian that is cut off there.
    let times = f64::from(times).max(1.001);
    1.0 - times.ln() / (times - 1.0)
}

fn at_least_unseen(noise: &Coarse<1>) -> Coarse<1> {
    noise.map(|[noise]| [noise.max(UNSEEN_NOISE)])
}

/// Where a place in a picture is after the picture is turned upright.
pub(crate) fn upright([x, y]: [f64; 2], (width, height): (f64, f64), turn: Turn) -> [f64; 2] {
    match turn {
        Turn::None => [x, y],
        Turn::Half => [width - 1.0 - x, height - 1.0 - y],
        Turn::Left => [y, width - 1.0 - x],
        Turn::Right => [height - 1.0 - y, x],
    }
}

/// Finds the place in a photo as it was taken from the one in the upright picture, which is so many points wide and high.
pub(crate) fn undo_turn(upright: (usize, usize), turn: Turn) -> impl Fn([f64; 2]) -> [f64; 2] {
    let (width, height) = turned_size(upright, turn); // turning twice gives the size from before
    move |place| as_taken(place, (width as f64, height as f64), turn)
}

/// Where a place in the upright picture was before that was turned. The size is that from before too.
pub(crate) fn as_taken([x, y]: [f64; 2], (width, height): (f64, f64), turn: Turn) -> [f64; 2] {
    match turn {
        Turn::None => [x, y],
        Turn::Half => [width - 1.0 - x, height - 1.0 - y],
        Turn::Left => [width - 1.0 - y, x],
        Turn::Right => [y, height - 1.0 - x],
    }
}

/// The sky's own light is measured in blocks of this many cells across and down.
const BLOCK: usize = 8;

/// The noise is measured in squares of this many cells across and down.
const SQUARE: usize = 64;

impl Cells {
    fn from(frame: &Frame) -> Self {
        match frame {
            Frame::Raw(frame) => Self::from_raw(frame),
            Frame::Finished(frame) => Self::from_finished(frame),
        }
    }

    fn from_raw(frame: &RawFrame) -> Self {
        const POINTS: usize = 2;
        let crop = frame.crop;
        let (width, height) = (crop.width / POINTS, crop.height / POINTS);
        let per_point = frame.values_per_point;
        // The green one of three.
        let green = if let Layout::AllColours = frame.layout {
            1
        } else {
            0
        };
        // The rows start again after a while, in most cameras after 8. A damaged file can say that they hardly
        // ever do, so only a few are kept.
        const KEPT: usize = 64;
        let columns = crop.left..crop.left + width * POINTS;
        let levels_of = |row| (frame.levels).of_green(frame.layout, row, columns.clone());
        let kept: Vec<_> = (0..frame.levels.rows.min(KEPT)).map(levels_of).collect();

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
                let others;
                let (blacks, strengths) = match kept.get(row % frame.levels.rows) {
                    Some(levels) => levels,
                    None => {
                        others = levels_of(row);
                        &others
                    }
                };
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
        let mut light = Vec::with_capacity(width * height);
        for y in 0..height {
            light.extend((0..width).map(|x| {
                let (left, top) = (x * points, y * points);
                let sum: f32 = (0..points * points)
                    .map(|place| frame.green_light(left + place % points, top + place / points))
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

    /// What is left of a frame once its glow is taken away and the rest is smoothed, and that glow.
    fn with_stars_only(frame: &Frame) -> (Self, Coarse<1>) {
        let mut cells = Self::from(frame);
        let glow = cells.take_away_the_glow();
        cells.smooth();
        (cells, glow)
    }

    /// Next to where the glow ends all of a sudden, too little of it was taken away, and that hides stars. The noise has
    /// to be measured before this: next to a bright place, a dark one would look like noise.
    fn correct_edges(&mut self, glow: &Coarse<1>) {
        let (mut taken, mut right) = (vec![[0.0]; self.width], vec![[0.0]; self.width]);
        for (y, row) in self.light.chunks_exact_mut(self.width).enumerate() {
            glow.row(y, &mut taken);
            glow.row_with_edges(y, &mut right);
            for ((light, [taken]), [right]) in row.iter_mut().zip(&taken).zip(&right) {
                *light += taken - right;
            }
        }
    }

    /// Takes away the light of the empty sky, and whatever else changes slowly from place to place.
    fn take_away_the_glow(&mut self) -> Coarse<1> {
        let (across, down) = (self.width / BLOCK, self.height / BLOCK);
        let mut blocks = vec![[0.0_f32]; across * down];
        for (y, row) in self.light.chunks_exact(self.width).enumerate() {
            let Some(blocks) = blocks.get_mut(y / BLOCK * across..(y / BLOCK + 1) * across) else {
                break;
            };
            for ([block], cells) in blocks.iter_mut().zip(row.as_chunks::<BLOCK>().0) {
                *block += cells.iter().sum::<f32>() / (BLOCK * BLOCK) as f32;
            }
        }
        let sky = Coarse {
            across,
            down,
            size: BLOCK,
            values: blocks,
        };
        let sky = sky.without_stars();
        let mut row_of_sky = vec![[0.0]; self.width];
        for (y, row) in self.light.chunks_exact_mut(self.width).enumerate() {
            sky.row(y, &mut row_of_sky);
            for (light, [sky]) in row.iter_mut().zip(&row_of_sky) {
                *light -= sky;
            }
        }
        sky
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
    fn noise(&self) -> Coarse<1> {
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
                values.push([1.4826 * *middle]);
            }
        }
        Coarse {
            across,
            down,
            size: SQUARE,
            values,
        }
    }

    /// For each cell, whether its light stands out from the noise.
    fn what_stands_out(&self, noise: &Coarse<1>) -> Vec<bool> {
        let mut stands_out = Vec::with_capacity(self.light.len());
        let mut row_of_noise = vec![[0.0]; self.width];
        for (y, light) in self.light.chunks_exact(self.width).enumerate() {
            noise.row(y, &mut row_of_noise);
            let strong = light.iter().zip(&row_of_noise);
            stands_out.extend(strong.map(|(light, [noise])| *light > LEAST_STRENGTH * noise));
        }
        stands_out
    }

    /// Finds the spots that stand out from the noise.
    ///
    /// Light that is too wide for a star, such as the dusk right above the land, can have stars in front of it. A
    /// thorough search looks there again for what is much stronger. But the dusk and clouds also have bumps, most of all
    /// next to the dark land, and what is much weaker than the glow can be a part of it that wasn't taken away. They
    /// aren't as sharp as stars, or the light around them is almost as bright. A few of them look almost like a star, so
    /// next to the land, what is so weak or not quite as sharp is marked as a possible bump.
    fn spots(&self, noise: &Coarse<1>, search: Search) -> Vec<Spot> {
        /// How many times as strong the light has to be each time that something wide is searched again.
        const STRONGER: f32 = 4.0;
        /// How many times as much as usual the light of a star may be spread there. Above a real ridge, the dusk's bumps
        /// had 1.5 to 4 times as much, and stars beside rocks have up to 2 times. Weak bumps can also be as sharp as stars.
        const SHARP: f64 = 2.0;
        const SHARPER_THAN_BUMPS: f64 = 1.4;
        let mut stands_out = self.what_stands_out(noise);
        let (mut stars, mut doubtful) = (Vec::new(), Vec::new());
        // How bright the spots in the open sky are, and how much their light would be spread if all of it showed.
        let mut variances = Vec::new();
        let mut least = LEAST_STRENGTH;
        let mut searched: Vec<_> = (0..stands_out.len())
            .filter(|&cell| stands_out[cell])
            .collect();
        while !searched.is_empty() {
            let weakest = least;
            least *= STRONGER;
            let is_strong = |cell: &usize| {
                let [noise] = noise.at(cell % self.width, cell / self.width);
                self.light[*cell] > least * noise
            };
            let mut in_wide_ones = Vec::new();
            for start in searched {
                if !stands_out[start] {
                    continue; // it belongs to a spot that was found already
                }
                let (spot, is_cut_off) = self.around(start, &mut stands_out);
                if is_cut_off {
                    continue; // nobody knows what the rest of it looks like
                }
                match (search, self.star(&spot)) {
                    (Search::Simple, star) => stars.extend(star),
                    (Search::Thorough(_), None) => {
                        in_wide_ones.extend(spot.into_iter().filter(is_strong));
                    }
                    (Search::Thorough(glow), Some(star)) => {
                        let (x, y) = (start % self.width, start / self.width);
                        let ([noise], [glow]) = (noise.at(x, y), glow.at(x, y));
                        let strongest = self.strongest(&star);
                        let part = part_that_shows(strongest / (weakest * noise));
                        let is_next_to_an_edge = self.is_next_to_an_edge(&star);
                        if !is_next_to_an_edge {
                            variances.push((star.star.light, star.variance / part));
                        }
                        // The glow is only known to about this part.
                        let is_weak = strongest < EDGE * glow;
                        // How much its light may be spread before it can be a bump.
                        let sure = match (is_next_to_an_edge, is_weak) {
                            (true, true) => 0.0,
                            (true, false) => SHARPER_THAN_BUMPS,
                            (false, true) => SHARP,
                            (false, false) => {
                                stars.push(star);
                                continue;
                            }
                        };
                        doubtful.push((star, part, sure));
                    }
                }
            }
            in_wide_ones
                .iter()
                .for_each(|&cell| stands_out[cell] = true);
            searched = in_wide_ones;
        }
        let usual = usual_variance(variances).unwrap_or(0.0);
        for (mut star, part, sure) in doubtful {
            let spread = star.variance / part;
            if spread < SHARP * usual && self.is_dark_around(&star) {
                star.star.can_be_a_bump = spread >= sure * usual;
                stars.push(star);
            }
        }
        stars
    }

    /// Whether a place close to a spot is darker than the sky by more than the spot is brighter.
    fn is_next_to_an_edge(&self, spot: &Spot) -> bool {
        const CLOSE: usize = 4;
        let strongest = self.strongest(spot);
        spot.cells.iter().any(|cell| {
            let (x, y) = (cell % self.width, cell / self.width);
            let columns = x.saturating_sub(CLOSE)..(x + CLOSE + 1).min(self.width);
            let mut rows = y.saturating_sub(CLOSE)..(y + CLOSE + 1).min(self.height);
            rows.any(|y| {
                let around = &self.light[y * self.width..][columns.clone()];
                around.iter().any(|&light| light < -strongest)
            })
        })
    }

    /// Whether most of the light a few cells away from a spot is much weaker than the spot, as it is around a star.
    fn is_dark_around(&self, spot: &Spot) -> bool {
        const AWAY: Range<f64> = 3.0..6.0;
        /// As a part of the spot's strongest light. It was 0.25 to 0.43 around bumps, and below 0.2 around most stars.
        const MOST: f32 = 0.25;
        let most = MOST * self.strongest(spot);
        let ([x, y], [right, down]) = (spot.middle, spot.half);
        let near = |middle: f64, half: f64, size: usize| {
            let reach = half.abs() + AWAY.end;
            (middle - reach).max(0.0) as usize..((middle + reach) as usize + 1).min(size)
        };
        let half_length = right.hypot(down).max(f64::EPSILON);
        let (mut weak, mut strong) = (0, 0);
        for row in near(y, down, self.height) {
            for column in near(x, right, self.width) {
                // How far it is from the nearest point of the piece of trail.
                let away = [column as f64 - x, row as f64 - y];
                let along = (away[0] * right + away[1] * down) / half_length.powi(2);
                let along = along.clamp(-1.0, 1.0);
                let away = (away[0] - along * right).hypot(away[1] - along * down);
                let light = self.light[row * self.width + column];
                let is_land = light < -most;
                if AWAY.contains(&away) && !is_land {
                    *(if light < most { &mut weak } else { &mut strong }) += 1;
                }
            }
        }
        weak >= strong
    }

    fn strongest(&self, spot: &Spot) -> f32 {
        let light = spot.cells.iter().map(|&cell| self.light[cell]);
        light.fold(0.0, f32::max)
    }

    /// All the cells that stand out and touch each other, from one of them on, and whether they reach the edge of the
    /// picture. None of them stands out any more after that.
    fn around(&self, start: usize, stands_out: &mut [bool]) -> (Vec<usize>, bool) {
        let mut spot = Vec::new();
        let mut is_cut_off = false;
        let mut open = vec![start];
        stands_out[start] = false;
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
        (spot, is_cut_off)
    }

    /// Measures a spot. `None` if it is too small, or too wide for a star.
    fn star(&self, spot: &[usize]) -> Option<Spot> {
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
        // Its width adds the same to the variance along it as across it.
        let half_length = (24.0 * half).sqrt() / 2.0;
        let angle = (2.0 * xy).atan2(xx - yy) / 2.0;
        Some(Spot {
            star: Star {
                place: centre.map(|cells| cells * points + (points - 1.0) / 2.0),
                light: light as f32,
                whole_light: None,
                can_be_a_bump: false,
            },
            middle: centre,
            half: [half_length * angle.cos(), half_length * angle.sin()],
            variance: middle - half,
            cells: spot.to_vec(),
        })
    }

    /// All the light of a spot, also what the noise hides at its edges. `None` if the camera couldn't record all of
    /// it, or if it is too close to the edge.
    fn whole_light(&self, spot: &Spot, glow: &Coarse<1>) -> Option<f32> {
        /// Smoothing spreads the light that one cell is full of, and it is full before all of its photosites are.
        const FULL: f32 = 0.35;
        /// Up to how many cells away from the piece its light goes, and where only sky is.
        const ITS_LIGHT: f64 = 3.5;
        const ONLY_SKY: std::ops::Range<f64> = 4.5..7.0;
        let brightest = spot.cells.iter().map(|&cell| self.light[cell]);
        let [glow_there] = glow.at(spot.middle[0] as usize, spot.middle[1] as usize);
        if brightest.fold(0.0, f32::max) + glow_there > FULL {
            return None;
        }
        let ([x, y], [right, down]) = (spot.middle, spot.half);
        let rows = |middle: f64, half: f64, size: usize| {
            let reach = half.abs() + ONLY_SKY.end;
            let is_inside = middle - reach >= 0.0 && middle + reach < size as f64;
            is_inside.then(|| (middle - reach).ceil() as usize..=(middle + reach) as usize)
        };
        let columns = rows(x, right, self.width)?;
        let (mut light, mut cells, mut beside) = (0.0, 0, Vec::new());
        for row in rows(y, down, self.height)? {
            for column in columns.clone() {
                let away = [column as f64 - x, row as f64 - y];
                let length = right * right + down * down;
                let along = if length > 0.0 {
                    ((away[0] * right + away[1] * down) / length).clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                let distance = (away[0] - along * right).hypot(away[1] - along * down);
                let here = self.light[row * self.width + column];
                if distance <= ITS_LIGHT {
                    light += here;
                    cells += 1;
                } else if ONLY_SKY.contains(&distance) {
                    beside.push(here);
                }
            }
        }
        let middle = beside.len() / 2;
        let (_, sky, _) = beside.select_nth_unstable_by(middle, f32::total_cmp);
        Some(light - cells as f32 * *sky).filter(|light| *light > 0.0)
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
