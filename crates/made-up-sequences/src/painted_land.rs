//! Land that is painted point by point, for shapes that a [`Foreground`](crate::Foreground) can't have: leaning
//! masts, trees, round windows, pale stones.

use crate::Random;

/// Painted land. Where nothing is painted, the sky shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintedLand {
    width: usize,
    /// How much of the sky each point hides, from 0 to 1.
    hides: Vec<f32>,
    /// The linear light of what is painted there.
    light: Vec<[f32; 3]>,
    /// What lights it up in some of the frames.
    pub lights: Vec<LightOnLand>,
}

/// Light that falls on the land, such as that of a torch, a car or a street lamp. The sky stays as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct LightOnLand {
    pub frames: Vec<u32>,
    pub place: (f64, f64),
    /// How far it reaches (the sigma of a Gaussian), in pixels.
    pub reach: f64,
    /// What the land sends back in the middle.
    pub light: [f64; 3],
}

impl LightOnLand {
    fn at(&self, x: usize, y: usize) -> [f64; 3] {
        let away = (x as f64 - self.place.0).hypot(y as f64 - self.place.1) / self.reach;
        let left = (-0.5 * away * away).exp();
        self.light.map(|light| left * light)
    }
}

impl PaintedLand {
    pub fn new(width: u32, height: u32) -> Self {
        let points = width as usize * height as usize;
        Self {
            width: width as usize,
            hides: vec![0.0; points],
            light: vec![[0.0; 3]; points],
            lights: Vec::new(),
        }
    }

    fn points(&self) -> impl Iterator<Item = (usize, usize, usize)> + use<> {
        let width = self.width;
        (0..self.hides.len()).map(move |place| (place, place % width, place / width))
    }

    /// Paints a shape over what is there. `outside` says how far a point is outside of it, in pixels, and is below
    /// zero inside. Its border is `soft` pixels wide.
    pub fn paint(&mut self, light: [f64; 3], soft: f64, outside: impl Fn(f64, f64) -> f64) {
        for (place, x, y) in self.points() {
            let part = (0.5 - outside(x as f64, y as f64) / soft.max(1.0)).clamp(0.0, 1.0) as f32;
            if part > 0.0 {
                let below = self.hides[place] * (1.0 - part);
                let all = part + below;
                for (value, new) in self.light[place].iter_mut().zip(light) {
                    *value = (part * new as f32 + below * *value) / all;
                }
                self.hides[place] = all;
            }
        }
    }

    /// Cuts a shape out, so that the sky shows through it.
    pub fn cut(&mut self, outside: impl Fn(f64, f64) -> f64) {
        for (place, x, y) in self.points() {
            let part = (0.5 - outside(x as f64, y as f64)).clamp(0.0, 1.0) as f32;
            self.hides[place] *= 1.0 - part;
        }
    }

    /// Paints a mast, a branch or a wire, as wide as `widths` says at its two ends.
    pub fn stick(&mut self, light: [f64; 3], from: (f64, f64), to: (f64, f64), widths: (f64, f64)) {
        let along = (to.0 - from.0, to.1 - from.1);
        let length = along.0.hypot(along.1).max(1e-9);
        self.paint(light, 1.0, |x, y| {
            let (right, down) = (x - from.0, y - from.1);
            let part = (right * along.0 + down * along.1) / (length * length);
            let part = part.clamp(0.0, 1.0);
            let away = (right - part * along.0).hypot(down - part * along.1);
            away - (widths.0 + part * (widths.1 - widths.0)) / 2.0
        });
    }

    /// Lights up what is painted, in all frames.
    pub fn light_up(&mut self, place: (f64, f64), reach: f64, light: [f64; 3]) {
        let lamp = LightOnLand {
            frames: Vec::new(),
            place,
            reach,
            light,
        };
        for (place, x, y) in self.points() {
            for (value, more) in self.light[place].iter_mut().zip(lamp.at(x, y)) {
                *value += more as f32;
            }
        }
    }

    /// Gives what is painted patches of `size` pixels, `by` so much brighter or darker (a sigma: 0.1 is a tenth).
    pub fn roughen(&mut self, by: f64, size: f64, random: &mut Random) {
        let across = (self.width as f64 / size) as usize + 2;
        let down = ((self.hides.len() / self.width) as f64 / size) as usize + 2;
        let patches: Vec<_> = (0..across * down)
            .map(|_| (by * random.gaussian()).exp())
            .collect();
        for (place, x, y) in self.points() {
            let (x, y) = (x as f64 / size, y as f64 / size);
            let first = y as usize * across + x as usize;
            let between = |row: usize| {
                patches[row] + x.fract() * (patches[row + 1] - patches[row]) // smooth, not in steps
            };
            let (above, below) = (between(first), between(first + across));
            let times = above + y.fract() * (below - above);
            self.light[place] = self.light[place].map(|light| light * times as f32);
        }
    }

    /// The first row of a column where more than half of the sky is hidden, or the lowest row.
    pub fn top_at(&self, x: f64) -> f64 {
        let column = (x.max(0.0) as usize).min(self.width - 1);
        let rows = self.hides.iter().skip(column).step_by(self.width);
        let last = self.hides.len() / self.width - 1;
        rows.clone().position(|hides| *hides > 0.5).unwrap_or(last) as f64
    }

    /// How much of the sky each point hides, from 0 to 1, row by row.
    pub fn hides(&self) -> &[f32] {
        &self.hides
    }

    pub(crate) fn draw_over(&self, light: &mut [[f64; 3]], frame: u32) {
        assert_eq!(
            light.len(),
            self.hides.len(),
            "the painted land isn't as large as the photo"
        );
        let lights = self.lights.iter();
        let lights: Vec<_> = lights.filter(|lamp| lamp.frames.contains(&frame)).collect();
        for (place, x, y) in self.points() {
            let hides = f64::from(self.hides[place]);
            if hides == 0.0 {
                continue;
            }
            let mut own = self.light[place].map(f64::from);
            for lamp in &lights {
                for (value, more) in own.iter_mut().zip(lamp.at(x, y)) {
                    *value += more;
                }
            }
            for (value, own) in light[place].iter_mut().zip(own) {
                *value = (1.0 - hides) * *value + hides * own;
            }
        }
    }
}
