//! Measures how bright and how wide the trails of a stack are where one frame ends and the next one begins.
//!
//! In a plain stack, every trail has a darker place there. The report's sky model says how far each star moves from one
//! frame to the next, so a trail is followed for several frames, and these are laid on top of each other. Where it is
//! darkest in the plain stack is its join. Only the plain stack decides that: if the other one did, any noise in it would
//! look like a join.

use std::array::from_fn;
use std::fmt::{self, Display, Formatter};

use serde_json::Value;

use super::lost_light::Paths;
use super::srgb::to_light;
use super::{Off, Picture};

/// What was measured on many trails: how much light they have at their joins, as a part of what they have in the middle of
/// the frames. Each value is the middle one of all trails.
pub struct Joins {
    pub trails: usize,
    pub brightness: f64,
    /// In each colour, where that colour is darkest in the plain stack. A lens can show the colours in slightly different
    /// places, so that isn't always the same place.
    pub colours: [f64; 3],
    /// The brightness in the plain stack.
    pub plain: f64,
    /// How many pixels wider trails are at the joins than those of the plain stack in the middle of the frames.
    pub wider: f64,
}

/// The pass marks of the first version. Darker joins show at 100%, and wider ones look blurred.
const DARKEST: f64 = 0.9;
const WIDEST: f64 = 0.3;
/// Both stacks have the same noise, so the darkest place of a colour is a little too dark even where there is no join. A red
/// or blue that is really missing is far below this.
const FAINTEST_COLOUR: f64 = 0.8;

impl Joins {
    /// How far each value is from a perfect one, and how far it may be.
    pub fn off(&self) -> [Off; 5] {
        let colour = |what, light: f64| Off {
            what,
            by: 1.0 - light,
            most: 1.0 - FAINTEST_COLOUR,
        };
        let [red, green, blue] = self.colours;
        [
            Off {
                what: "light missing at the joins",
                by: 1.0 - self.brightness,
                most: 1.0 - DARKEST,
            },
            colour("red light missing at the joins", red),
            colour("green light missing at the joins", green),
            colour("blue light missing at the joins", blue),
            Off {
                what: "pixels that trails are wider at the joins",
                by: self.wider,
                most: WIDEST,
            },
        ]
    }

    /// What is wrong with the joins, if anything is.
    pub fn trouble(&self) -> Option<String> {
        const FEWEST_TRAILS: usize = 100;
        if self.trails < FEWEST_TRAILS {
            return Some(format!("hardly any trails to look at: {self}"));
        }
        let over = self.off().into_iter().find(Off::is_too_much);
        over.map(|off| format!("too much {off}: {self}"))
    }
}

impl Display for Joins {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(
            f,
            "at the joins of {} trails, {:.1}% of the light is left ({:.0?}% of each colour), {:.1}% in the plain stack, \
             and they are {:.3} pixels wider",
            self.trails,
            100.0 * self.brightness,
            self.colours.map(|light| 100.0 * light),
            100.0 * self.plain,
            self.wider
        )
    }
}

/// So many frames are laid on top of each other, and each is looked at in so many steps.
const FRAMES: usize = 8;
const STEPS: usize = 24;
/// How far to both sides of a trail its light is measured, in steps of a quarter of a pixel.
const SIDES: usize = 32;
const OFFSETS: usize = 2 * SIDES + 1;

/// The light across a trail in each step of a frame, without that of the sky beside it.
type Profile = [[f64; 3]; OFFSETS];

/// Compares a stack with the plain one. Both are of the same photos.
pub fn compare(plain: &Picture, stack: &Picture, sky_model: &Value) -> Joins {
    /// One pixel in so many each way can be the start of a trail.
    const EVERY: usize = 5;
    /// So many are followed, from all over the picture.
    const FOLLOWED: usize = 4000;
    let light: Vec<_> = (0..=u16::MAX).map(to_light).collect();
    let [plain, stack] = [plain, stack].map(|picture| Light {
        picture,
        of_value: &light,
    });
    let sky = Sky::of(sky_model, plain.picture.dimensions());
    let (width, height) = plain.picture.dimensions();
    let starts: Vec<_> = (10..height - 10)
        .step_by(EVERY)
        .flat_map(|y| (10..width - 10).step_by(EVERY).map(move |x| (x, y)))
        .filter(|&(x, y)| plain.is_on_a_line(x, y))
        .collect();
    let measured = |&(x, y): &(u32, u32)| {
        let way = sky.way_from(f64::from(x), f64::from(y))?;
        let in_plain = plain.follow(&way)?;
        let middles = middles(&in_plain);
        let joins = joins_of(&in_plain, middles)?;
        let in_stack = stack.follow(&way)?;
        // one colour: this is where brightness and width are measured. Each colour is measured at its own join too.
        let [_, join, _] = joins;
        let in_frames = &in_plain[(join + STEPS / 2) % STEPS];
        Some(Trail {
            brightness: [&in_stack, &in_plain].map(|folded| brightness_at(folded, middles, join)),
            colours: colours_at(&in_stack, middles, joins),
            wider: width_of(&in_stack[join], middles) - width_of(in_frames, middles),
        })
    };
    let every = starts.len() / FOLLOWED + 1;
    let found: Vec<_> = starts.iter().step_by(every).filter_map(measured).collect();
    let of_all = |value: &dyn Fn(&Trail) -> f64| middle(found.iter().map(value).collect());
    Joins {
        trails: found.len(),
        brightness: of_all(&|trail| trail.brightness[0]),
        colours: from_fn(|colour| of_all(&|trail| trail.colours[colour])),
        plain: of_all(&|trail| trail.brightness[1]),
        wider: of_all(&|trail| trail.wider),
    }
}

/// What was measured on one trail.
struct Trail {
    /// In the stack, and in the plain one.
    brightness: [f64; 2],
    colours: [f64; 3],
    wider: f64,
}

/// The light of a picture.
struct Light<'a> {
    picture: &'a Picture,
    /// The light of each value that a pixel can have.
    of_value: &'a [f64],
}

impl Light<'_> {
    fn at(&self, x: u32, y: u32) -> [f64; 3] {
        self.picture
            .get_pixel(x, y)
            .0
            .map(|value| self.of_value[usize::from(value)])
    }

    /// Whether a pixel can be on a trail: bright, but not cut off to white, and with a dark sky somewhere beside it.
    fn is_on_a_line(&self, x: u32, y: u32) -> bool {
        let green = |x: u32, y: u32| self.at(x, y)[1];
        let here = green(x, y);
        let around = [(x - 6, y), (x + 6, y), (x, y - 6), (x, y + 6)].map(|(x, y)| green(x, y));
        let darkest = around.into_iter().fold(f64::MAX, f64::min);
        (0.01..0.5).contains(&(here - darkest)) && darkest < 0.5 * here
    }

    /// The light across a trail in each step of a frame: the middle one of all frames. `None` if it leaves the picture or if
    /// it isn't alone.
    fn follow(&self, way: &Way) -> Option<Vec<Profile>> {
        let (width, height) = self.picture.dimensions();
        let at = |[x, y]: [f64; 2]| -> Option<[f64; 3]> {
            let (left, top) = (x.floor(), y.floor());
            if left < 0.0
                || top < 0.0
                || left + 1.0 >= f64::from(width)
                || top + 1.0 >= f64::from(height)
            {
                return None;
            }
            let (right, down) = (x - left, y - top);
            let light = |across: u32, below: u32| self.at(left as u32 + across, top as u32 + below);
            let (a, b, c, d) = (light(0, 0), light(1, 0), light(0, 1), light(1, 1));
            Some(from_fn(|n| {
                (1.0 - down) * ((1.0 - right) * a[n] + right * b[n])
                    + down * ((1.0 - right) * c[n] + right * d[n])
            }))
        };
        let mut lines = Vec::with_capacity(way.len());
        for (place, across) in way {
            let mut line: Profile = [[0.0; 3]; OFFSETS];
            for (offset, light) in line.iter_mut().enumerate() {
                let away = (offset as f64 - SIDES as f64) / 4.0;
                *light = at([place[0] + away * across[0], place[1] + away * across[1]])?;
            }
            lines.push(line);
        }
        let folded = (0..STEPS).map(|step| {
            let mut profile: Profile = from_fn(|offset| {
                from_fn(|colour| {
                    middle(
                        lines
                            .iter()
                            .skip(step)
                            .step_by(STEPS)
                            .map(|line| line[offset][colour])
                            .collect(),
                    )
                })
            });
            let beside = |colour: usize| {
                let sides = profile[..8].iter().chain(&profile[OFFSETS - 8..]);
                middle(sides.map(|light| light[colour]).collect())
            };
            let sky: [f64; 3] = from_fn(beside);
            for light in &mut profile {
                *light = from_fn(|colour| light[colour] - sky[colour]);
            }
            profile
        });
        Some(folded.collect())
    }
}

/// Where a star is in each step, and which way is across its trail there.
type Way = Vec<([f64; 2], [f64; 2])>;

/// How the sky turned over the picture.
struct Sky {
    paths: Paths,
    distortion: [f64; 2],
    half_diagonal: f64,
    /// How far it turned from one frame to the next, usually.
    step: f64,
}

impl Sky {
    fn of(sky_model: &Value, (width, height): (u32, u32)) -> Self {
        let turned = sky_model["turned_degrees"].as_array().unwrap();
        let turned: Vec<_> = turned
            .iter()
            .map(|turned| turned.as_f64().unwrap())
            .collect();
        let distortion = &sky_model["lens"]["distortion"];
        Self {
            paths: Paths::from(sky_model),
            distortion: from_fn(|n| distortion[n].as_f64().unwrap()),
            half_diagonal: f64::from(width).hypot(f64::from(height)) / 2.0,
            // one colour: these are no colours, but two turns of the sky.
            step: middle(turned.windows(2).map(|two| two[1] - two[0]).collect()).to_radians(),
        }
    }

    /// The way of the star at a place, for [`FRAMES`]. `None` if it leaves the picture or hardly moves.
    fn way_from(&self, x: f64, y: f64) -> Option<Way> {
        /// On a shorter way, a star's own width hides its joins.
        const SHORTEST: f64 = 3.0;
        let star = self.star(x, y);
        let place = |step: usize| {
            let angle = step as f64 / STEPS as f64 * self.step;
            self.place(self.paths.turned(star, angle))
        };
        let next = place(STEPS);
        if (next[0] - x).hypot(next[1] - y) < SHORTEST {
            return None;
        }
        let way = (0..FRAMES * STEPS).map(|step| {
            let (here, next) = (place(step), place(step + 1));
            let along = [next[0] - here[0], next[1] - here[1]];
            let length = along[0].hypot(along[1]);
            (here, [-along[1] / length, along[0] / length])
        });
        Some(way.collect())
    }

    /// How much further out the lens shows what belongs at a distance from its centre.
    fn stretch(&self, distance: f64) -> f64 {
        let squared = (distance / self.half_diagonal).powi(2);
        1.0 + self.distortion[0] * squared + self.distortion[1] * squared * squared
    }

    fn place(&self, star: [f64; 3]) -> [f64; 2] {
        let centre = self.paths.centre;
        let from_centre: [f64; 2] = {
            let place = self.paths.place(star);
            from_fn(|side| place[side] - centre[side])
        };
        let stretch = self.stretch(from_centre[0].hypot(from_centre[1]));
        from_fn(|side| centre[side] + stretch * from_centre[side])
    }

    fn star(&self, x: f64, y: f64) -> [f64; 3] {
        let centre = self.paths.centre;
        let shown = [x - centre[0], y - centre[1]];
        let mut belongs = shown;
        for _ in 0..20 {
            let stretch = self.stretch(belongs[0].hypot(belongs[1]));
            belongs = shown.map(|side| side / stretch);
        }
        self.paths
            .star(centre[0] + belongs[0], centre[1] + belongs[1])
    }
}

/// Where the middle of a trail is in each colour, within a pixel and a half of where it was looked for: where it is
/// brightest in all steps together. A lens can show the colours in slightly different places.
fn middles(folded: &[Profile]) -> [usize; 3] {
    from_fn(|colour| {
        let light = |offset: usize| -> f64 {
            let near = |profile: &Profile| {
                (offset - 2..=offset + 2)
                    .map(|n| profile[n][colour])
                    .sum::<f64>()
            };
            folded.iter().map(near).sum()
        };
        (SIDES - 6..=SIDES + 6)
            .max_by(|&a, &b| light(a).total_cmp(&light(b)))
            .unwrap()
    })
}

/// The light within half a pixel of a trail's middle. The brightest light there would mostly be noise in a faint colour.
fn light_of(profile: &Profile, middles: [usize; 3]) -> [f64; 3] {
    from_fn(|colour| {
        let near = &profile[middles[colour] - 2..=middles[colour] + 2];
        near.iter().map(|light| light[colour]).sum::<f64>() / near.len() as f64
    })
}

/// In which step a trail of the plain stack has its join in each colour. `None` if it isn't a lone, clear trail with one.
/// Where the lens shows the colours in slightly different places, they have their joins in different steps.
fn joins_of(folded: &[Profile], middles: [usize; 3]) -> Option<[usize; 3]> {
    /// How dark the sides of a lone trail are, as a part of its light.
    const DARK: f64 = 0.25;
    /// Less than this isn't sure to be a join.
    const DARKER: f64 = 0.92;
    let green = |profile: &Profile| light_of(profile, middles)[1];
    let usual = middle(folded.iter().map(green).collect());
    let is_alone = folded.iter().all(|profile| {
        let sides = profile[..16].iter().chain(&profile[OFFSETS - 16..]);
        // one colour: this only finds out whether another trail is near.
        sides.into_iter().all(|light| light[1].abs() < DARK * usual)
    });
    let light = |step: usize| average(folded, middles, step + STEPS - 1, 3);
    let joins: [usize; 3] = from_fn(|colour| {
        (0..STEPS)
            .min_by(|&a, &b| light(a)[colour].total_cmp(&light(b)[colour]))
            .unwrap()
    });
    // one colour: this only finds out whether the plain stack has a join here.
    let in_frames = light(joins[1] + STEPS / 2)[1];
    // one colour: the same.
    (usual > 0.01 && is_alone && light(joins[1])[1] < DARKER * in_frames).then_some(joins)
}

/// The light of a trail in some steps in a row.
fn average(folded: &[Profile], middles: [usize; 3], first: usize, steps: usize) -> [f64; 3] {
    let lights = (first..first + steps).map(|step| light_of(&folded[step % STEPS], middles));
    let sum = lights.fold([0.0; 3], |sum, light| from_fn(|n| sum[n] + light[n]));
    sum.map(|sum| sum / steps as f64)
}

/// How much light of each colour a trail has at its joins, as a part of what it has in the middle half of the frames.
fn colours_at(folded: &[Profile], middles: [usize; 3], joins: [usize; 3]) -> [f64; 3] {
    from_fn(|colour| {
        let join = joins[colour];
        let at_join = average(folded, middles, join + STEPS - 1, 3)[colour];
        at_join / average(folded, middles, join + STEPS / 4, STEPS / 2)[colour]
    })
}

/// The same for all colours together, as bright as they look.
fn brightness_at(folded: &[Profile], middles: [usize; 3], join: usize) -> f64 {
    let bright = |[red, green, blue]: [f64; 3]| 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    let at_join = bright(average(folded, middles, join + STEPS - 1, 3));
    at_join / bright(average(folded, middles, join + STEPS / 4, STEPS / 2))
}

/// How wide a trail is where it is half as bright as in its middle, in pixels.
// one colour: green counts the most for how wide a trail looks.
fn width_of(profile: &Profile, [_, middle, _]: [usize; 3]) -> f64 {
    let half = light_of(profile, [middle; 3])[1] / 2.0;
    // one colour: the same.
    let is_dark = |offset: &usize| profile[*offset][1] <= half;
    // Between the last bright place and the first dark one, the light changes evenly enough.
    let edge = |dark: f64, bright: f64| {
        // one colour: the same.
        let [dark_light, bright_light] = [dark, bright].map(|offset| profile[offset as usize][1]);
        bright + (dark - bright) * (bright_light - half) / (bright_light - dark_light)
    };
    let left = (0..middle).rev().find(is_dark).unwrap_or(0) as f64;
    let right = (middle..OFFSETS).find(is_dark).unwrap_or(OFFSETS - 1) as f64;
    (edge(right, right - 1.0) - edge(left, left + 1.0)) / 4.0
}

fn middle(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
}
