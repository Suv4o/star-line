//! What makes a night harder: dusk, clouds and glows.

use std::ops::Range;

use crate::Random;

/// Daylight that is left when the sequence starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Dusk {
    /// The linear light it adds to the bottom of the first frame, where the horizon is. At the top it is a
    /// quarter of that. The sky is white where it reaches 1.
    pub light: [f64; 3],
    /// It halves over and over, each time after this many frames.
    pub halves_after: f64,
}

/// How far clouds drift to the left from one frame to the next, in pixels.
const DRIFT: f64 = 45.0;

/// Clouds that drift over the picture. They hide the stars behind them and glow a little themselves.
#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    /// The frames that they are in.
    pub frames: Range<u32>,
    /// How much of the sky they cover, from 0 to 1.
    pub cover: f64,
    /// Their linear light where they are thick.
    pub light: [f64; 3],
}

/// A bank of fog in front of the land. It creeps to the right, and what can be seen of it are its wisps.
#[derive(Clone, Debug, PartialEq)]
pub struct Fog {
    /// The rows that it is in. It fades at both ends.
    pub rows: Range<f64>,
    /// How far it creeps from one frame to the next, in pixels.
    pub step: f64,
    /// Its linear light, which is up to 40 percent more or less from wisp to wisp.
    pub light: [f64; 3],
    /// How far it is from one wisp to the next, in pixels.
    pub wisps: f64,
    /// After so many frames, there are other wisps where the old ones have crept to.
    pub lives: f64,
}

/// A part of the sky's glow that fades slowly on all sides, such as that of a town or a piece of the Milky Way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// Its middle when the first frame starts.
    pub place: (f64, f64),
    /// How far it reaches to both sides, and up and down (the sigmas of a Gaussian), in pixels.
    pub reach: (f64, f64),
    /// Its linear light in the middle.
    pub light: [f64; 3],
    /// Whether it turns with the stars. Only for a sequence without a [`View`](crate::View).
    pub turns: bool,
}

/// A glow that moves or changes from frame to frame, such as that of the moon, or of a town below thin clouds.
#[derive(Clone, Debug, PartialEq)]
pub struct MovingGlow {
    /// How it is in the first frame, at full strength.
    pub glow: Glow,
    /// How far it moves from one frame to the next, in pixels to the right and down.
    pub step: (f64, f64),
    /// How strong it is in each frame. After the last one it is gone.
    pub strengths: Vec<f64>,
}

impl MovingGlow {
    /// A light that comes in a frame and stays, such as that of a moon that is stronger in one part of the sky than in
    /// others. For one that is the same everywhere, see [`MadeUpSequence::moon`](crate::MadeUpSequence::moon).
    pub fn that_stays(glow: Glow, first: u32, frames: u32) -> Self {
        let strengths = (0..frames).map(|frame| if frame < first { 0.0 } else { 1.0 });
        Self {
            glow,
            step: (0.0, 0.0),
            strengths: strengths.collect(),
        }
    }
}

impl Dusk {
    pub(crate) fn add_to(&self, light: &mut [[f64; 3]], width: u32, frame: u32) {
        let left = 0.5_f64.powf(f64::from(frame) / self.halves_after);
        let rows = light.chunks_exact_mut(width as usize);
        let height = rows.len() as f64;
        for (y, row) in rows.enumerate() {
            let left = left * 0.25_f64.powf(1.0 - (y as f64 + 1.0) / height);
            for (value, dusk) in row
                .iter_mut()
                .flat_map(|pixel| pixel.iter_mut().zip(self.light))
            {
                *value += left * dusk;
            }
        }
    }
}

impl Glow {
    /// Adds its light, with its middle at `place`.
    pub(crate) fn add_to(&self, light: &mut [[f64; 3]], width: u32, place: (f64, f64)) {
        for (number, pixel) in light.iter_mut().enumerate() {
            let (x, y) = (number % width as usize, number / width as usize);
            let right = (x as f64 - place.0) / self.reach.0;
            let down = (y as f64 - place.1) / self.reach.1;
            let left = (-0.5 * (right * right + down * down)).exp();
            for (value, glow) in pixel.iter_mut().zip(self.light) {
                *value += left * glow;
            }
        }
    }
}

impl MovingGlow {
    pub(crate) fn add_to(&self, light: &mut [[f64; 3]], width: u32, frame: u32) {
        let Some(strength) = self.strengths.get(frame as usize) else {
            return;
        };
        let glow = Glow {
            light: self.glow.light.map(|light| strength * light),
            ..self.glow
        };
        let (right, down) = self.step;
        let moved = f64::from(frame);
        let place = (glow.place.0 + moved * right, glow.place.1 + moved * down);
        glow.add_to(light, width, place);
    }
}

impl Fog {
    pub(crate) fn draw_over(&self, light: &mut [[f64; 3]], width: u32, frame: u32) {
        /// Over so many rows it fades.
        const EDGE: f64 = 8.0;
        let crept = self.step * f64::from(frame);
        let age = f64::from(frame) / self.lives;
        // Each wisp keeps its light while it creeps, and turns into the next one little by little.
        let wisp = |[column, row]: [f64; 2]| {
            let born = |when: f64| {
                let number = 1_000_000 * when as i64 + 1_000 * row as i64 + column as i64;
                Random::new(number as u32).between(0.6, 1.4)
            };
            (1.0 - age.fract()) * born(age.floor()) + age.fract() * born(age.floor() + 1.0)
        };
        for (place, pixel) in light.iter_mut().enumerate() {
            let (x, y) = (place % width as usize, place / width as usize);
            let (x, y) = (x as f64, y as f64);
            let inside = (y - self.rows.start).min(self.rows.end - y);
            let part = (inside / EDGE).clamp(0.0, 1.0);
            if part == 0.0 {
                continue;
            }
            let place = [(x - crept) / self.wisps, y / self.wisps];
            let next = place.map(f64::floor);
            let [right, down] = [0, 1].map(|side| place[side] - next[side]);
            let along = |row: f64| {
                let [column, _] = next;
                (1.0 - right) * wisp([column, row]) + right * wisp([column + 1.0, row])
            };
            let wisp = (1.0 - down) * along(next[1]) + down * along(next[1] + 1.0);
            for (value, fog) in pixel.iter_mut().zip(self.light) {
                *value = (1.0 - part) * *value + part * wisp * fog;
            }
        }
    }
}

impl Clouds {
    pub(crate) fn draw_over(&self, light: &mut [[f64; 3]], width: u32, frame: u32) {
        for (place, pixel) in light.iter_mut().enumerate() {
            let (x, y) = (place % width as usize, place / width as usize);
            let thick = self.thickness(x as f64, y as f64, frame);
            for (value, cloud) in pixel.iter_mut().zip(self.light) {
                *value = (1.0 - thick) * *value + thick * cloud;
            }
        }
    }

    /// How much of the light behind it a cloud holds back, from 0 to 1. Waves of different lengths and directions
    /// give big shapes with ragged edges. The big shapes drift. Small ones don't live as long as an exposure,
    /// so every frame has new ones.
    fn thickness(&self, x: f64, y: f64, frame: u32) -> f64 {
        const BIG: [(f64, f64, f64); 3] = [
            (0.011, 0.007, 1.0),
            (-0.006, 0.016, 0.9),
            (0.031, -0.023, 0.5),
        ];
        const SMALL: [(f64, f64, f64); 3] =
            [(0.052, 0.061, 0.3), (-0.17, 0.12, 0.15), (0.29, 0.33, 0.1)];
        let frame = f64::from(frame);
        let wave = |(across, down, height): (f64, f64, f64), start: f64| {
            height * (across * x + down * y + start).sin()
        };
        let big = BIG.map(|one| wave(one, 40.0 * one.2 + one.0 * DRIFT * frame));
        // Any numbers do that don't follow each other evenly.
        let small = SMALL.map(|one| wave(one, 100.0 * one.2 * frame * frame));
        let sum: f64 = big.into_iter().chain(small).sum();
        // The sum is between -2.95 and 2.95. The edges are soft.
        (sum / 0.8 + 8.0 * (self.cover - 0.5) + 0.5).clamp(0.0, 1.0)
    }
}
