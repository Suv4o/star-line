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
    pub shadows: Vec<Shadow>,
}

/// A shadow that turns about its foot, because the moon moves on. What casts it stands still.
#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub foot: (f64, f64),
    /// Where its tip is in the first frame, seen from the foot. The ground is seen from the side, so the tip goes along an
    /// ellipse that is a third as high as wide.
    pub degrees: f64,
    pub degrees_per_frame: f64,
    pub length: f64,
    pub width: f64,
    /// How much of the light is left in it.
    pub leaves: f64,
}

impl Shadow {
    /// How much of the light is left at a place.
    fn at(&self, x: f64, y: f64, frame: u32) -> f64 {
        let (right, down) = (x - self.foot.0, y - self.foot.1);
        if right.hypot(down) > self.length + self.width {
            return 1.0;
        }
        let degrees = self.degrees + self.degrees_per_frame * f64::from(frame);
        let (sine, cosine) = degrees.to_radians().sin_cos();
        let tip = (self.length * cosine, self.length * sine / 3.0);
        let (away, _) = away_from_line((right, down), tip);
        let part = (0.5 + self.width / 2.0 - away).clamp(0.0, 1.0);
        1.0 - part * (1.0 - self.leaves)
    }
}

/// How far a point is from the line between 0 and `to`, and at which part of the line it is the closest.
fn away_from_line(point: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let length = to.0.hypot(to.1).max(1e-9);
    let part = (point.0 * to.0 + point.1 * to.1) / (length * length);
    let part = part.clamp(0.0, 1.0);
    let away = (point.0 - part * to.0).hypot(point.1 - part * to.1);
    (away, part)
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
    fn at(&self, x: f64, y: f64) -> [f64; 3] {
        let away = (x - self.place.0).hypot(y - self.place.1) / self.reach;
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
            shadows: Vec::new(),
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
        self.paint(light, 1.0, |x, y| {
            let (away, part) = away_from_line((x - from.0, y - from.1), along);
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
            for (value, more) in self.light[place]
                .iter_mut()
                .zip(lamp.at(x as f64, y as f64))
            {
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

    fn left_by_shadows(&self, x: f64, y: f64, frame: u32) -> f64 {
        let left = self.shadows.iter().map(|shadow| shadow.at(x, y, frame));
        left.fold(1.0, f64::min)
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
                for (value, more) in own.iter_mut().zip(lamp.at(x as f64, y as f64)) {
                    *value += more;
                }
            }
            own = own.map(|own| own * self.left_by_shadows(x as f64, y as f64, frame));
            for (value, own) in light[place].iter_mut().zip(own) {
                *value = (1.0 - hides) * *value + hides * own;
            }
        }
    }

    /// Draws the land after the camera was turned: `from` says where in the painting each point of the picture is. Beyond
    /// the painting, the land goes on as at its edge.
    pub(crate) fn draw_from(
        &self,
        light: &mut [[f64; 3]],
        frame: u32,
        from: impl Fn((f64, f64)) -> (f64, f64),
    ) {
        let last = [self.width - 1, self.hides.len() / self.width - 1];
        let lights = self.lights.iter();
        let lights: Vec<_> = lights.filter(|lamp| lamp.frames.contains(&frame)).collect();
        for (place, x, y) in self.points() {
            let (x, y) = from((x as f64, y as f64));
            let place_of = |at: f64, last: usize| {
                let at = at.clamp(0.0, last as f64);
                let first = (at as usize).min(last - 1);
                (first, at - first as f64)
            };
            let ((left, right), (top, down)) = (place_of(x, last[0]), place_of(y, last[1]));
            let (mut hides, mut own) = (0.0, [0.0; 3]);
            for (row, part_down) in [(top, 1.0 - down), (top + 1, down)] {
                for (column, part_right) in [(left, 1.0 - right), (left + 1, right)] {
                    let at = row * self.width + column;
                    let part = part_down * part_right * f64::from(self.hides[at]);
                    hides += part;
                    (0..3).for_each(|n| own[n] += part * f64::from(self.light[at][n]));
                }
            }
            for lamp in &lights {
                for (value, more) in own.iter_mut().zip(lamp.at(x, y)) {
                    *value += hides * more;
                }
            }
            own = own.map(|own| own * self.left_by_shadows(x, y, frame));
            for (value, own) in light[place].iter_mut().zip(own) {
                *value = (1.0 - hides) * *value + own;
            }
        }
    }
}
