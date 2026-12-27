//! Values that change slowly over a picture, such as the light of the empty sky.

/// By what part of its brightness the sky never changes from one square to the next. So its glow is known to about that
/// part.
pub(crate) const EDGE: f32 = 0.2;

/// `N` values for each square of a picture. In between, they are blended evenly from the middle of a square to
/// the middle of the next. `stacking.wgsl` does the same.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Coarse<const N: usize> {
    pub across: usize,
    pub down: usize,
    /// How many points wide and high each square is.
    pub size: usize,
    /// Row by row from the top left.
    pub values: Vec<[f32; N]>,
}

impl<const N: usize> Coarse<N> {
    /// The values for one row of points.
    pub fn row(&self, y: usize, row: &mut [[f32; N]]) {
        let share = |points: usize| (points as f32 + 0.5) / self.size as f32;
        let at = (share(y) - 0.5).clamp(0.0, (self.down - 1) as f32);
        let square =
            |down: usize| &self.values[down.min(self.down - 1) * self.across..][..self.across];
        let (above, below) = (square(at as usize), square(at as usize + 1));
        let blended: Vec<_> = (above.iter().zip(below))
            .map(|(above, below)| blend(above, below, at.fract()))
            .collect();
        let (first, others) = row.split_at_mut((self.size / 2).min(row.len()));
        first.fill(blended[0]);
        for (left, points) in others.chunks_mut(self.size).enumerate() {
            let [left, right] = [left, left + 1].map(|square| blended[square.min(self.across - 1)]);
            for (point, value) in points.iter_mut().enumerate() {
                *value = blend(&left, &right, share(point));
            }
        }
    }

    /// The same, but where something ends all of a sudden, as the sky does at the land, the brightest value of the
    /// squares around counts. Blended, it would be too dark next to the land, and in squares that are half land too.
    pub fn row_with_edges(&self, y: usize, row: &mut [[f32; N]]) {
        self.row(y, row);
        let below = (y + self.size / 2) / self.size;
        for right in 0..=self.across {
            let from = (right * self.size).saturating_sub(self.size / 2);
            let to = if right == self.across {
                row.len()
            } else {
                (right * self.size + self.size / 2).min(row.len())
            };
            for n in 0..N {
                let light = |square: usize| self.values[square][n];
                if self.is_edge([right, below], light) {
                    let around = self.around_corner([right, below], 2).map(light);
                    let brightest = around.fold(f32::MIN, f32::max);
                    row[from..to]
                        .iter_mut()
                        .for_each(|value| value[n] = brightest);
                }
            }
        }
    }

    /// If something ends all of a sudden in a square or next to it, the squares around that. Some can come up twice.
    pub fn around_an_edge(
        &self,
        square: usize,
        brightness: impl Fn([f32; N]) -> f32,
    ) -> impl Iterator<Item = usize> {
        let (column, row) = (square % self.across, square / self.across);
        [[0, 0], [1, 0], [0, 1], [1, 1]]
            .into_iter()
            .map(move |[right, below]| [column + right, row + below])
            .filter(move |&corner| self.is_edge(corner, |square| brightness(self.values[square])))
            .flat_map(|corner| self.around_corner(corner, 2))
    }

    /// Whether something ends all of a sudden between the four squares around a corner.
    fn is_edge(&self, corner: [usize; 2], light: impl Fn(usize) -> f32) -> bool {
        let (darkest, brightest) = (self.around_corner(corner, 1).map(light))
            .fold((f32::MAX, f32::MIN), |(darkest, brightest), light| {
                (darkest.min(light), brightest.max(light))
            });
        brightest - darkest > EDGE * brightest.abs()
    }

    /// A square and those that touch it.
    pub fn around(&self, square: usize) -> impl Iterator<Item = usize> + use<N> {
        let across = self.across;
        let near = |place: usize, squares: usize| place.saturating_sub(1)..(place + 2).min(squares);
        let columns = near(square % across, across);
        near(square / across, self.down)
            .flat_map(move |row| columns.clone().map(move |column| row * across + column))
    }

    /// The squares that are at most so many away from a corner, which is given by the square to its right and below.
    fn around_corner(
        &self,
        [right, below]: [usize; 2],
        away: usize,
    ) -> impl Iterator<Item = usize> + use<N> {
        let around = |place: usize, squares: usize| {
            place.saturating_sub(away).min(squares - 1)..(place + away).min(squares)
        };
        let across = self.across;
        let columns = around(right, across);
        around(below, self.down)
            .flat_map(move |row| columns.clone().map(move |column| row * across + column))
    }

    /// The value at a point.
    pub fn at(&self, x: usize, y: usize) -> [f32; N] {
        let between = |place: usize, squares: usize| {
            let place = (place as f32 + 0.5) / self.size as f32 - 0.5;
            let place = place.clamp(0.0, (squares - 1) as f32);
            let first = place as usize;
            (first, (first + 1).min(squares - 1), place.fract())
        };
        let (left, right, across) = between(x, self.across);
        let (above, below, down) = between(y, self.down);
        let row = |row: usize| {
            let square = |column: usize| &self.values[row * self.across + column];
            blend(square(left), square(right), across)
        };
        blend(&row(above), &row(below), down)
    }

    /// The middle one of the 25 squares around each, for each value on its own. A star in some of them doesn't
    /// move it.
    pub fn without_stars(&self) -> Self {
        self.middle_ones::<0>()
    }

    /// The average of the middle one of the 25 squares around each and of so many before and after it, for each value
    /// on its own.
    pub fn middle_ones<const BESIDE: usize>(&self) -> Self {
        let mut values = Vec::with_capacity(self.values.len());
        for y in 0..self.down {
            for x in 0..self.across {
                let mut near = [[0.0; N]; 25];
                for (place, near) in near.iter_mut().enumerate() {
                    let column = (x + place % 5).saturating_sub(2).min(self.across - 1);
                    let row = (y + place / 5).saturating_sub(2).min(self.down - 1);
                    *near = self.values[row * self.across + column];
                }
                values.push(std::array::from_fn(|n| {
                    let mut near = near.map(|values| values[n]);
                    let (lower, last, _) = near.select_nth_unstable_by(12 + BESIDE, f32::total_cmp);
                    let last = *last;
                    if BESIDE == 0 {
                        return last;
                    }
                    lower.select_nth_unstable_by(12 - BESIDE, f32::total_cmp);
                    let sum = lower[12 - BESIDE..].iter().sum::<f32>() + last;
                    sum / (2 * BESIDE + 1) as f32
                }));
            }
        }
        Self { values, ..*self }
    }

    /// The same with squares that are `times` as wide and high, for keeping it.
    pub fn smaller(&self, times: usize) -> Self {
        let squares = |old: usize| (old / times).max(1);
        let (across, down) = (squares(self.across), squares(self.down));
        let average = |place: usize| {
            let (left, top) = (place % across * times, place / across * times);
            let columns = left..(left + times).min(self.across);
            let rows = top..(top + times).min(self.down);
            let count = (columns.len() * rows.len()) as f32;
            let places = rows.flat_map(|row| columns.clone().map(move |x| row * self.across + x));
            let sum = places.fold([0.0; N], |sum: [f32; N], place| {
                std::array::from_fn(|n| sum[n] + self.values[place][n])
            });
            sum.map(|sum| sum / count)
        };
        Self {
            across,
            down,
            size: self.size * times,
            values: (0..across * down).map(average).collect(),
        }
    }

    /// Adds the values of the same squares.
    pub fn plus(&self, other: &Self) -> Self {
        self.map_places(|square, _, _| {
            std::array::from_fn(|n| self.values[square][n] + other.values[square][n])
        })
    }

    /// The middle one of several for each square, and for each value on its own. There is at least one.
    pub fn middle_of(several: &[Self]) -> Self {
        Self::nth_smallest(several, several.len() / 2)
    }

    /// For each square, and for each value on its own, the one that so many of the several are smaller than.
    pub fn nth_smallest(several: &[Self], number: usize) -> Self {
        let mut values = vec![0.0; several.len()];
        several[0].map_places(|square, _, _| {
            std::array::from_fn(|n| {
                let one = several.iter().map(|one| one.values[square][n]);
                values
                    .iter_mut()
                    .zip(one)
                    .for_each(|(value, one)| *value = one);
                *values.select_nth_unstable_by(number, f32::total_cmp).1
            })
        })
    }

    /// Other values for the same squares, from the number of each and the point in its middle.
    pub fn map_places<const M: usize>(
        &self,
        mut value: impl FnMut(usize, usize, usize) -> [f32; M],
    ) -> Coarse<M> {
        let middle = |square: usize| square * self.size + self.size / 2;
        let squares = 0..self.values.len();
        Coarse {
            across: self.across,
            down: self.down,
            size: self.size,
            values: squares
                .map(|square| {
                    value(
                        square,
                        middle(square % self.across),
                        middle(square / self.across),
                    )
                })
                .collect(),
        }
    }

    /// Other values for the same squares.
    pub fn map<const M: usize>(&self, change: impl Fn([f32; N]) -> [f32; M]) -> Coarse<M> {
        self.map_places(|square, _, _| change(self.values[square]))
    }
}

fn blend<const N: usize>(a: &[f32; N], b: &[f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * share)
}
