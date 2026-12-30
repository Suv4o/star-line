//! Measures how much light of the trails in a plain stack is missing from another stack of the same photos.
//!
//! A plain stack also has headlights, torches, lit clouds and a bright dusk, and those are meant to go. So only light
//! that runs along the path of a star counts, as the report's sky model has it. A meteor or a satellite can look like a
//! trail, but it hardly ever goes the same way for long.
//!
//! The light also has to be in the sky. That is where the other stack has trails all around. If it lost a whole part of the
//! sky, nothing there looks like sky any more, but trails break off at the edge of that part: the other stack has them for
//! a part of their way, and in the plain stack they go on.
//!
//! Leaves and twigs move in the wind, and bright stars shine through them now and then. A plain stack shows all of
//! that. Where they hide the sky most of the time, they are foreground, and no trail is laid over them. That light is
//! counted on its own: if it is a lot, the skyline is wrong.

use std::array::from_fn;
use std::fmt::{self, Display, Formatter};

use serde_json::Value;

use super::srgb::to_light;
use super::{Off, Picture};

/// The light of a picture, one value for each pixel.
struct Light {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

/// How much light of bright trails there is, as a sum over pixels, and how much of it is missing.
pub struct TrailLight {
    pub all: f64,
    /// Missing from the sky.
    pub missing: f64,
    /// Missing because there is foreground.
    pub hidden: f64,
    /// Which part of the picture is sky with trails.
    pub sky: f64,
    /// Where the most of it is missing, for whoever has to look for the reason.
    pub worst: Option<(usize, usize)>,
}

/// The most light of bright trails that may be missing from the sky.
const MOST: f64 = 0.0005;
/// And the most that the foreground may hide. With less, moving leaves would fail, because bright stars shine through them
/// now and then.
const MOST_HIDDEN: f64 = 0.003;

impl TrailLight {
    /// How far each value is from a perfect one, and how far it may be.
    pub fn off(&self) -> [Off; 2] {
        let missing = Off {
            what: "light of trails missing from the sky",
            by: self.missing / self.all,
            most: MOST,
        };
        let hidden = Off {
            what: "light of trails hidden by the foreground",
            by: self.hidden / self.all,
            most: MOST_HIDDEN,
        };
        [missing, hidden]
    }

    /// What is wrong with the stack, if anything is.
    pub fn trouble(&self) -> Option<String> {
        if self.sky < 0.05 || self.all < 1000.0 {
            return Some(format!("hardly any trails to compare: {self}"));
        }
        let [missing, hidden] = self.off();
        if missing.is_too_much() {
            Some(format!(
                "too much {missing}, most of all at {:?}: {self}",
                self.worst
            ))
        } else {
            (hidden.is_too_much()).then(|| format!("too much {hidden}: {self}"))
        }
    }
}

impl Display for TrailLight {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(
            f,
            "{:.4}% of the trails' light is missing, {:.4}% is behind the foreground, and {:.0}% of the picture is sky",
            100.0 * self.missing / self.all,
            100.0 * self.hidden / self.all,
            100.0 * self.sky
        )
    }
}

/// Stars draw their lines at most about this many pixels wide.
const WIDEST: usize = 25;

/// Compares a stack with the plain one. Both are of the same photos. What is missing where there is foreground is
/// counted on its own.
pub fn compare(
    plain: &Picture,
    stack: &Picture,
    sky_model: &Value,
    is_foreground: impl Fn(u32, u32) -> bool,
) -> TrailLight {
    /// Light has to be this bright to count, where 1 is as bright as the picture gets.
    const BRIGHT: f32 = 0.1;
    /// Trails as faint as this show where the sky is.
    const FAINT: f32 = 0.01;
    /// It is missing if the other stack has less than this anywhere around.
    const LEAST: f32 = 0.02;
    /// The sky is looked for in squares of this many pixels, and this part of each has to be trails.
    const SQUARE: usize = 128;
    const TRAILS: f32 = 0.01;
    /// For finding the sky, one pixel in so many each way is enough.
    const EVERY: usize = 2;

    let paths = Paths::from(sky_model);
    let plain = Light::of(plain).narrow();
    let stack = Light::of(stack).narrow();
    let (width, height) = (plain.width, plain.height);

    let (across, down) = (width.div_ceil(SQUARE), height.div_ceil(SQUARE));
    let mut trails = vec![0.0; across * down];
    stack.for_each_trail(&paths, FAINT, EVERY, |x, y, _| {
        trails[y / SQUARE * across + x / SQUARE] +=
            (EVERY * EVERY) as f32 / (SQUARE * SQUARE) as f32;
    });
    let has_trails: Vec<_> = trails.into_iter().map(|part| part > TRAILS).collect();
    // The land can begin within a square, so its neighbours have to be sky too.
    let is_sky: Vec<_> = (0..across * down)
        .map(|square| {
            let near = |place: usize, squares: usize| {
                place.saturating_sub(1)..=(place + 1).min(squares - 1)
            };
            let mut rows = near(square / across, down);
            rows.all(|y| near(square % across, across).all(|x| has_trails[y * across + x]))
        })
        .collect();

    let mut found = TrailLight {
        all: 0.0,
        missing: 0.0,
        hidden: 0.0,
        sky: is_sky.iter().filter(|&&is_sky| is_sky).count() as f64 / is_sky.len() as f64,
        worst: None,
    };
    let mut brightest = 0.0;
    plain.for_each_trail(&paths, BRIGHT, 1, |x, y, light| {
        if !plain.goes_along(&paths, x, y) {
            return;
        }
        let is_sky = is_sky[y / SQUARE * across + x / SQUARE];
        if is_sky {
            found.all += f64::from(light);
        }
        if stack.brightest_around(x, y) < LEAST
            && plain.goes_far_along(&paths, x, y)
            && (is_sky || plain.leads_to_a_trail_of(&stack, &paths, x, y))
        {
            if is_foreground(x as u32, y as u32) {
                found.hidden += f64::from(light);
                return;
            }
            found.missing += f64::from(light);
            if light > brightest {
                (brightest, found.worst) = (light, Some((x, y)));
            }
        }
    });
    found
}

impl Light {
    fn of(picture: &Picture) -> Self {
        let of_value: Vec<_> = (0..=u16::MAX).map(|value| to_light(value) as f32).collect();
        let light = |value: u16| of_value[usize::from(value)];
        let (width, height) = picture.dimensions();
        let pixels = picture.pixels();
        Self {
            width: width as usize,
            height: height as usize,
            values: pixels
                .map(|pixel| {
                    let [red, green, blue] = pixel.0.map(light);
                    0.2 * red + 0.6 * green + 0.2 * blue
                })
                .collect(),
        }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.width + x]
    }

    /// Only the light that is narrower than the widest trails: what is as bright over a larger place is taken away.
    fn narrow(mut self) -> Self {
        // The darkest within the reach, and then the brightest of those, first along the rows and then along the
        // columns.
        let turned = |light: Vec<f32>, width: usize| -> Vec<f32> {
            let height = light.len() / width;
            (0..width)
                .flat_map(|x| (0..height).map(move |y| y * width + x))
                .map(|place| light[place])
                .collect()
        };
        let pass = |light: &mut [f32], width: usize, pick: fn(f32, f32) -> f32| {
            for row in light.chunks_exact_mut(width) {
                pick_within(row, pick);
            }
        };
        let mut wide = self.values.clone();
        // The noise of single pixels would make the sky look darker than it is.
        for row in wide.chunks_exact_mut(self.width) {
            smooth(row);
        }
        pass(&mut wide, self.width, f32::min);
        let mut wide = turned(wide, self.width);
        for row in wide.chunks_exact_mut(self.height) {
            smooth(row);
        }
        pass(&mut wide, self.height, f32::min);
        pass(&mut wide, self.height, f32::max);
        let mut wide = turned(wide, self.height);
        pass(&mut wide, self.width, f32::max);
        for (light, wide) in self.values.iter_mut().zip(wide) {
            *light -= wide;
        }
        self
    }

    /// Whether the light around a point is drawn in the direction in which the stars go there.
    fn goes_along(&self, paths: &Paths, x: usize, y: usize) -> bool {
        /// Meteors were off by 6 degrees and more, and almost all trails by less than 3.
        const MOST_DEGREES: f64 = 4.0;
        const AROUND: usize = 12;
        // Light changes the most across a line. How much it does to the right and down, and both together:
        let mut changes = [0.0; 3];
        for y in (y - AROUND..=y + AROUND).step_by(2) {
            for x in (x - AROUND..=x + AROUND).step_by(2) {
                let light = |x: usize, y: usize| f64::from(self.at(x, y).min(1.0));
                let right = light(x + 1, y) - light(x - 1, y);
                let down = light(x, y + 1) - light(x, y - 1);
                changes[0] += right * right;
                changes[1] += down * down;
                changes[2] += right * down;
            }
        }
        let across = 0.5 * (2.0 * changes[2]).atan2(changes[0] - changes[1]);
        let [right, down] = paths.direction(x as f64, y as f64);
        (across.cos() * right + across.sin() * down).abs() < MOST_DEGREES.to_radians().sin()
    }

    /// Whether the light at a point goes on along the path of a star, which is curved, in one of its two directions.
    fn goes_far_along(&self, paths: &Paths, x: usize, y: usize) -> bool {
        const FAR: usize = 100;
        /// There may be gaps between the frames, and stars that are behind a cloud for a while.
        const MOST_OF_IT: usize = 70;
        const GOES_ON: f32 = 0.3;
        let least = GOES_ON * self.at(x, y).min(1.0);
        [1.0, -1.0].into_iter().any(|way| {
            let (mut x, mut y) = (x as f64, y as f64);
            let mut shown = 0;
            for _ in 0..FAR {
                let [right, down] = paths.direction(x, y);
                (x, y) = (x + way * right, y + way * down);
                let is_inside =
                    |place: f64, size: usize| place >= 0.0 && place.round() < size as f64;
                if !is_inside(x, self.width) || !is_inside(y, self.height) {
                    break;
                }
                shown += usize::from(self.at(x.round() as usize, y.round() as usize) > least);
            }
            shown >= MOST_OF_IT
        })
    }

    /// Whether the light at a point leads along the path of a star to a place where another stack has it too.
    fn leads_to_a_trail_of(&self, other: &Self, paths: &Paths, x: usize, y: usize) -> bool {
        const FAR: usize = 400;
        const GOES_ON: f32 = 0.3;
        /// So many pixels in a row may be dark, as between two frames.
        const GAP: usize = 6;
        let least = GOES_ON * self.at(x, y).min(1.0);
        [1.0, -1.0].into_iter().any(|way| {
            let (mut x, mut y) = (x as f64, y as f64);
            let mut dark = 0;
            for _ in 0..FAR {
                let [right, down] = paths.direction(x, y);
                (x, y) = (x + way * right, y + way * down);
                let is_inside =
                    |place: f64, size: usize| place >= 2.0 && place.round() + 2.0 < size as f64;
                if !is_inside(x, self.width) || !is_inside(y, self.height) {
                    break;
                }
                let place = (x.round() as usize, y.round() as usize);
                let light = self.brightest_around(place.0, place.1);
                dark = if light > least { 0 } else { dark + 1 };
                if dark > GAP {
                    break;
                }
                if dark == 0 && other.brightest_around(place.0, place.1) > 0.5 * light {
                    return true;
                }
            }
            false
        })
    }

    /// The brightest light at most two pixels away.
    fn brightest_around(&self, x: usize, y: usize) -> f32 {
        let around = |place: usize| place - 2..=place + 2;
        let lights = around(y).flat_map(|y| around(x).map(move |x| self.at(x, y)));
        lights.fold(f32::MIN, f32::max)
    }

    /// Calls `found` with the place and the light of each pixel, one in `every` each way, that is brighter than
    /// `least` and on a line that goes the way of a star there.
    fn for_each_trail(
        &self,
        paths: &Paths,
        least: f32,
        every: usize,
        mut found: impl FnMut(usize, usize, f32),
    ) {
        /// How far along the path the line goes on, in pixels, with at least a part of its light.
        const LONG: isize = 8;
        const GOES_ON: f32 = 0.5;
        /// How far to its sides at least it is dark, and what still is.
        const SIDES: [f64; 3] = [6.0, 8.0, 10.0];
        const DARK: f32 = 0.25;
        for y in (WIDEST..self.height - WIDEST).step_by(every) {
            for x in (WIDEST..self.width - WIDEST).step_by(every) {
                let here = self.at(x, y);
                if here <= least {
                    continue;
                }
                let [right, down] = paths.direction(x as f64, y as f64);
                let at = |along: f64, across: f64| {
                    let x = x as f64 + along * right - across * down;
                    let y = y as f64 + along * down + across * right;
                    self.at(x.round() as usize, y.round() as usize)
                };
                let is_dark = |&side: &f64| at(0.0, side).max(at(0.0, -side)) < DARK * here;
                let goes_on = |from: isize| {
                    (from..=from + LONG).all(|along| at(along as f64, 0.0) > GOES_ON * here)
                };
                if SIDES.iter().any(is_dark) && [0, -LONG / 2, -LONG].into_iter().any(goes_on) {
                    found(x, y, here);
                }
            }
        }
    }
}

/// Replaces each value with the least or the most of those within the width of a trail around it.
fn pick_within(row: &mut [f32], pick: fn(f32, f32) -> f32) {
    // From each block of values, what is picked up to each place from its start and from its end. Any reach is the end
    // of one block and the start of the next.
    let mut from_start = row.to_vec();
    let mut from_end = row.to_vec();
    for block in from_start.chunks_mut(WIDEST) {
        (1..block.len()).for_each(|place| block[place] = pick(block[place], block[place - 1]));
    }
    for block in from_end.chunks_mut(WIDEST) {
        (1..block.len())
            .rev()
            .for_each(|place| block[place - 1] = pick(block[place], block[place - 1]));
    }
    let last = row.len() - 1;
    for (place, value) in row.iter_mut().enumerate() {
        let (first, last) = (
            place.saturating_sub(WIDEST / 2),
            (place + WIDEST / 2).min(last),
        );
        *value = pick(from_end[first], from_start[last]);
        if first / WIDEST == last / WIDEST {
            // At the edges the reach can be within one block. A part of it is enough there.
            *value = if first == 0 {
                from_start[last]
            } else {
                from_end[first]
            };
        }
    }
}

/// Blends each value with those next to it, about as a Gaussian with a sigma of one pixel does.
fn smooth(row: &mut [f32]) {
    const SHARES: [f32; 5] = [0.06, 0.24, 0.4, 0.24, 0.06];
    let last = row.len() - 1;
    let old = row.to_vec();
    for (place, value) in row.iter_mut().enumerate() {
        let near = (0..5).map(|step| old[(place + step).saturating_sub(2).min(last)]);
        *value = near.zip(SHARES).map(|(light, share)| light * share).sum();
    }
}

/// The ways of the stars across the picture. The lens's distortion is left out, because it hardly turns them.
pub struct Paths {
    projection: String,
    focal_length: f64,
    pub centre: [f64; 2],
    pole: [f64; 3],
}

impl Paths {
    pub fn from(sky_model: &Value) -> Self {
        let number = |value: &Value| value.as_f64().unwrap();
        let lens = &sky_model["lens"];
        Self {
            projection: lens["projection"].as_str().unwrap().to_owned(),
            focal_length: number(&lens["focal_length"]),
            centre: from_fn(|side| number(&lens["centre"][side])),
            pole: from_fn(|side| number(&sky_model["north_pole"][side])),
        }
    }

    /// Which way a star at a point moves or comes from, as a step of one pixel.
    fn direction(&self, x: f64, y: f64) -> [f64; 2] {
        const A_LITTLE: f64 = 1e-4;
        let later = self.place(self.turned(self.star(x, y), A_LITTLE));
        let step = [later[0] - x, later[1] - y];
        let length = step[0].hypot(step[1]).max(1e-12);
        step.map(|side| side / length)
    }

    /// Where in the sky a point is, as the camera sees it: to the right, down and ahead.
    pub fn star(&self, x: f64, y: f64) -> [f64; 3] {
        let from_centre =
            [x - self.centre[0], y - self.centre[1]].map(|side| side / self.focal_length);
        let distance = from_centre[0].hypot(from_centre[1]).max(1e-9);
        let angle = match self.projection.as_str() {
            "rectilinear" => distance.atan(),
            "equidistant" => distance,
            "equisolid" => 2.0 * (distance / 2.0).min(1.0).asin(),
            "stereographic" => 2.0 * (distance / 2.0).atan(),
            other => panic!("no such projection: {other}"),
        };
        let [right, down] = from_centre.map(|side| side / distance * angle.sin());
        [right, down, angle.cos()]
    }

    /// A star after the sky has turned by an angle.
    pub fn turned(&self, star: [f64; 3], angle: f64) -> [f64; 3] {
        let (a, b) = (&self.pole, &star);
        let along = (1.0 - angle.cos()) * (0..3).map(|i| a[i] * b[i]).sum::<f64>();
        from_fn(|i| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let aside = a[j] * b[k] - a[k] * b[j];
            b[i] * angle.cos() + aside * angle.sin() + a[i] * along
        })
    }

    pub fn place(&self, star: [f64; 3]) -> [f64; 2] {
        let sideways = star[0].hypot(star[1]).max(1e-9);
        let angle = sideways.atan2(star[2]);
        let distance = match self.projection.as_str() {
            "rectilinear" => angle.tan(),
            "equidistant" => angle,
            "equisolid" => 2.0 * (angle / 2.0).sin(),
            "stereographic" => 2.0 * (angle / 2.0).tan(),
            other => panic!("no such projection: {other}"),
        };
        from_fn(|side| self.centre[side] + star[side] / sideways * distance * self.focal_length)
    }
}
