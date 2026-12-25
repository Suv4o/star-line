//! Values that change slowly over a picture, such as the light of the empty sky.

/// `N` values for each square of a picture. In between, they are blended evenly from the middle of a square to
/// the middle of the next. `stacking.wgsl` does the same.
#[derive(Clone, Debug)]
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
                    *near.select_nth_unstable_by(12, f32::total_cmp).1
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
        let mut values = vec![0.0; several.len()];
        several[0].map_places(|square, _, _| {
            std::array::from_fn(|n| {
                let one = several.iter().map(|one| one.values[square][n]);
                values
                    .iter_mut()
                    .zip(one)
                    .for_each(|(value, one)| *value = one);
                let middle = values.len() / 2;
                *values.select_nth_unstable_by(middle, f32::total_cmp).1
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
