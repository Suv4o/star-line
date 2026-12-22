//! Undoes the cut-off at black. Noise makes a dark photosite read a little too high or a little too
//! low. Some cameras, many Nikons among them, save everything below black as 0, so only the highs are
//! left and dark places come out too bright. White balance makes that worse for red and blue, and the
//! dark turns purple.
//!
//! The lost values can't be brought back one by one, but their average can be worked out: how many
//! zeros there are tells how far below black the noise reached. Each 0 is replaced by that average,
//! which can be below zero. Any later average, from demosaicing on, then comes out right.
//!
//! Checked on frames of a camera that keeps values below black, cut off by us: this took away about
//! four fifths of the false light. The rest is because real noise isn't quite Gaussian.

use std::sync::LazyLock;

use rayon::prelude::*;

/// Zeros are counted in blocks of this many rows and columns of photosites of the same colour.
const BLOCK: usize = 16;

/// Replaces the zeros in `values`, which hold one row of `width` photosites after another, in a
/// pattern of two by two. The black level must be 0.
pub(crate) fn undo(values: &mut [f32], width: usize) {
    let height = values.len() / width;
    let planes = [(0, 0), (0, 1), (1, 0), (1, 1)].map(|(row, column)| {
        let plane = Plane {
            row,
            column,
            rows: (height - row).div_ceil(2),
            columns: (width - column).div_ceil(2),
        };
        plane.count(values, width)
    });
    values
        .par_chunks_exact_mut(width)
        .enumerate()
        .for_each(|(row, values)| {
            for (column, value) in values.iter_mut().enumerate() {
                let zeros = &planes[row % 2 * 2 + column % 2];
                if let (true, Some(noise)) = (*value == 0.0, zeros.noise) {
                    *value = -noise * depth(zeros.share_at(row / 2, column / 2));
                }
            }
        });
}

/// One photosite in four: those of one colour, or one of the two greens.
struct Plane {
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

/// How many zeros there are around each place in a plane, and how strong the noise is.
struct Zeros {
    blocks_across: usize,
    blocks_down: usize,
    shares: Vec<f32>,
    /// The sigma of the noise in the dark. `None` if the frame has no dark places.
    noise: Option<f32>,
}

impl Plane {
    fn count(&self, values: &[f32], width: usize) -> Zeros {
        // The last block takes what is left over.
        let blocks_across = (self.columns / BLOCK).max(1);
        let blocks_down = (self.rows / BLOCK).max(1);
        let place = |block: usize, blocks: usize, size: usize| {
            let end = if block + 1 == blocks {
                size
            } else {
                (block + 1) * BLOCK
            };
            block * BLOCK..end
        };
        let (shares, noise): (Vec<f32>, Vec<Option<f32>>) = (0..blocks_across * blocks_down)
            .into_par_iter()
            .map(|block| {
                let mut found = Vec::with_capacity(4 * BLOCK * BLOCK);
                for row in place(block / blocks_across, blocks_down, self.rows) {
                    let first = (row * 2 + self.row) * width + self.column;
                    found.extend(
                        place(block % blocks_across, blocks_across, self.columns)
                            .map(|column| values[first + column * 2]),
                    );
                }
                let zeros = found.iter().filter(|&&value| value == 0.0).count();
                let share = zeros as f32 / found.len() as f32;
                (share, noise(&mut found, share))
            })
            .unzip();
        let mut noise: Vec<f32> = noise.into_iter().flatten().collect();
        noise.sort_by(f32::total_cmp);
        Zeros {
            blocks_across,
            blocks_down,
            shares,
            noise: noise.get(noise.len() / 2).copied(),
        }
    }
}

impl Zeros {
    /// The share of zeros around a place, blended from the four nearest blocks.
    fn share_at(&self, row: usize, column: usize) -> f32 {
        let between = |place: usize, blocks: usize| {
            let place = (place as f32 + 0.5) / BLOCK as f32 - 0.5;
            let place = place.clamp(0.0, blocks as f32 - 1.0);
            let first = place as usize;
            (first, (first + 1).min(blocks - 1), place.fract())
        };
        let (above, below, down) = between(row, self.blocks_down);
        let (left, right, across) = between(column, self.blocks_across);
        let share = |row: usize, column: usize| self.shares[row * self.blocks_across + column];
        let blend = |a: f32, b: f32, share: f32| a + (b - a) * share;
        blend(
            blend(share(above, left), share(above, right), across),
            blend(share(below, left), share(below, right), across),
            down,
        )
    }
}

/// The sigma of the noise in one block, if it is dark enough to have zeros and bright enough to have
/// something else. Of the values that are left, the middle one is compared with where it would be if
/// the sigma were 1.
fn noise(values: &mut [f32], zeros: f32) -> Option<f32> {
    if !(0.1..0.7).contains(&zeros) {
        return None;
    }
    let middle = (1.0 + zeros) / 2.0;
    let place = (middle * (values.len() - 1) as f32) as usize;
    let (_, &mut value, _) = values.select_nth_unstable_by(place, f32::total_cmp);
    Some(value / (GAUSSIAN.place_of(middle) - GAUSSIAN.place_of(zeros)))
}

/// How far below black the cut-off values were on average, for a noise with a sigma of 1 of which this
/// share was cut off.
fn depth(share: f32) -> f32 {
    // Light can't be negative, so more zeros than this come from a camera that sets black too high.
    let share = share.clamp(0.001, 0.84);
    let place = GAUSSIAN.place_of(share);
    let height = (-place * place / 2.0).exp() / std::f32::consts::TAU.sqrt();
    height / share + place
}

static GAUSSIAN: LazyLock<Gaussian> = LazyLock::new(Gaussian::new);

/// The share of a Gaussian below each of many places, from `-REACH` to `REACH`.
struct Gaussian(Vec<f64>);

impl Gaussian {
    const REACH: f64 = 5.0;
    const STEP: f64 = 0.001;

    fn new() -> Self {
        let mut below = 0.0;
        let steps = (2.0 * Self::REACH / Self::STEP) as usize;
        let shares = (0..steps).map(|step| {
            let place = (step as f64 + 0.5) * Self::STEP - Self::REACH;
            below += (-place * place / 2.0).exp() / std::f64::consts::TAU.sqrt() * Self::STEP;
            below
        });
        Self(shares.collect())
    }

    /// The place below which this share lies.
    fn place_of(&self, share: f32) -> f32 {
        let step = self.0.partition_point(|&below| below < f64::from(share));
        (step as f64 * Self::STEP - Self::REACH) as f32
    }
}
