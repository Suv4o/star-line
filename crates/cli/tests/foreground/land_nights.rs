//! Nights with all kinds of land, drawn at random but the same in every run. They test where the skyline is and the light
//! of the whole picture, most of all beside the skyline.
//!
//! `cargo test` checks a few of them. `scripts/random-nights.sh land` checks as many as you like, and can compare them
//! with an older version.

use made_up_sequences::{MovingGlow, PaintedLand};

use super::*;
use crate::random_nights::{self, Judged as _, Kind, Tested};

mod kinds;

/// Points this close to the border of the land may be on either side of the skyline, and have the light of either.
const CLOSE: usize = 3;

/// The light is compared in squares of so many points, because of the noise.
const SQUARE: usize = 16;

/// The parts of a picture whose light is compared.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Sky,
    /// What is within `CLOSE` pixels of the skyline, or only partly hides the sky.
    Border,
    Foreground,
}

struct RandomNight {
    sequence: MadeUpSequence,
    /// What is in it, for the reader of a search.
    said: Vec<String>,
}

impl RandomNight {
    fn land(&mut self) -> &mut PaintedLand {
        self.sequence.painted_land.as_mut().unwrap()
    }

    fn say(&mut self, what: String) {
        self.said.push(what);
    }
}

/// What is really there, and which light each point may have.
struct Truth {
    width: usize,
    /// Whether nothing hides the sky there, and whether the land or the sea hides it as a whole. Neither is true at the
    /// border.
    is_sky: Vec<bool>,
    is_foreground: Vec<bool>,
    /// The least and the most light without the stars. They are the same where nothing moves or changes. What lights up
    /// the land in some frames is left out. So are the moon, a ship in its light and clouds that pass, because the night
    /// sky is taken without them.
    least: Vec<[f64; 3]>,
    most: Vec<[f64; 3]>,
    /// The light of the trails, and of those that are bright enough to be there in any case.
    trails: Vec<[f64; 3]>,
    bright_trails: Vec<[f64; 3]>,
}

/// Keeps the brightest light of each colour at each point.
fn keep_brightest(brightest: &mut [[f64; 3]], light: &[[f64; 3]]) {
    for (brightest, light) in brightest.iter_mut().flatten().zip(light.iter().flatten()) {
        *brightest = brightest.max(*light);
    }
}

impl Truth {
    fn of(night: &MadeUpSequence) -> Self {
        let mut still = MadeUpSequence {
            stars: Vec::new(),
            moon: None,
            clouds: Vec::new(),
            later_sensitivity: Vec::new(),
            sea: night.sea.map(|sea| Sea { waves: 0.0, ..sea }),
            ..night.clone()
        };
        // A glow that comes and stays is the moon, or a ship in its light. The night sky is taken without either.
        let rises = |glow: &MovingGlow| glow.strengths[0] == 0.0 && glow.strengths.is_sorted();
        still.moving_glows.retain(|glow| !rises(glow));
        let painted_land = still.painted_land.as_mut().unwrap();
        painted_land.lights.clear();
        let hides = painted_land.hides().to_vec();
        let width = night.width as usize;
        let sea = night
            .sea
            .map_or(hides.len(), |sea| sea.top as usize * width);
        let (is_sky, is_foreground) = hides
            .iter()
            .enumerate()
            .map(|(place, hides)| (*hides == 0.0 && place < sea, *hides == 1.0 || place >= sea))
            .unzip();

        // The night sky comes from the darker half of the frames.
        let last = night.frames - 1;
        let first = night.dusk.as_ref().map_or(0, |_| night.frames / 2);
        const LOOKS: u32 = 8;
        let looks = match (&night.dusk, still.moving_glows.is_empty()) {
            (None, true) => 0..=0,
            _ => 0..=LOOKS,
        };
        let mut looks = looks.map(|look| still.light(first + (last - first) * look / LOOKS));
        let mut least = looks.next().unwrap();
        let mut most = least.clone();
        for light in looks {
            keep_brightest(&mut most, &light);
            for (least, light) in least.iter_mut().flatten().zip(light.iter().flatten()) {
                *least = least.min(*light);
            }
        }

        let only_stars = MadeUpSequence {
            stars: night.stars.clone(),
            sky: [0.0; 3],
            glows: Vec::new(),
            moving_glows: Vec::new(),
            dusk: None,
            sea: None,
            painted_land: None,
            ..still
        };
        let mut trails = vec![[0.0; 3]; hides.len()];
        let mut bright_trails = trails.clone();
        for frame in 0..=last {
            let stars = only_stars.light(frame);
            keep_brightest(&mut trails, &stars);
            if frame >= first {
                keep_brightest(&mut bright_trails, &stars);
            }
        }
        for (place, light) in bright_trails.iter_mut().enumerate() {
            /// So bright is a star that no noise can hide.
            const BRIGHT: f64 = 0.03;
            let is_bright = |colour: usize| light[colour] > BRIGHT.max(2.0 * most[place][colour]);
            if !(0..3).all(is_bright) {
                *light = [0.0; 3];
            }
        }
        Self {
            width,
            is_sky,
            is_foreground,
            least,
            most,
            trails,
            bright_trails,
        }
    }

    /// Which points have none of a kind within so many pixels.
    fn far_from(&self, is_so: impl Fn(usize) -> bool, distance: usize) -> Vec<bool> {
        let (width, height) = (self.width, self.least.len() / self.width);
        // How many there are above and to the left of each point.
        let mut sums = vec![0_u32; (width + 1) * (height + 1)];
        for y in 0..height {
            let mut row = 0;
            for x in 0..width {
                row += u32::from(is_so(y * width + x));
                sums[(y + 1) * (width + 1) + x + 1] = sums[y * (width + 1) + x + 1] + row;
            }
        }
        let sum = |x: usize, y: usize| sums[y * (width + 1) + x];
        let is_far = |place: usize| {
            let (x, y) = (place % width, place / width);
            let (left, top) = (x.saturating_sub(distance), y.saturating_sub(distance));
            let right = (x + distance + 1).min(width);
            let bottom = (y + distance + 1).min(height);
            sum(right, bottom) + sum(left, top) == sum(left, bottom) + sum(right, top)
        };
        (0..width * height).map(is_far).collect()
    }

    /// The light of each square of a part, in all three colours. What is right beside the border has squares of its own,
    /// because halos are there. Squares with only a few points are left out.
    fn squares(&self, light: &[[f64; 3]], part: Part) -> Vec<[Light; 3]> {
        const ENOUGH: usize = SQUARE * SQUARE / 8;
        const BESIDE: usize = 6;
        let inside = |distance: usize| {
            let sky = self.far_from(|place| !self.is_sky[place], distance);
            let foreground = self.far_from(|place| !self.is_foreground[place], distance);
            match part {
                Part::Sky => sky,
                Part::Foreground => foreground,
                Part::Border => {
                    let both = sky.iter().zip(foreground);
                    both.map(|(sky, foreground)| !sky && !foreground).collect()
                }
            }
        };
        let (counts, is_away) = (inside(CLOSE), inside(CLOSE + BESIDE));
        let (width, height) = (self.width, self.least.len() / self.width);
        let across = width.div_ceil(SQUARE);
        let mut squares = vec![[Vec::new(), Vec::new()]; across * height.div_ceil(SQUARE)];
        for place in (0..counts.len()).filter(|place| counts[*place]) {
            let (x, y) = (place % width, place / width);
            squares[y / SQUARE * across + x / SQUARE][usize::from(is_away[place])].push(place);
        }
        let squares = squares.iter().flatten();
        let squares = squares.filter(|places| places.len() >= ENOUGH);
        let light_of = |places: &Vec<usize>| {
            [0, 1, 2].map(|colour| self.light_of(places, colour, light, part))
        };
        squares.map(light_of).collect()
    }

    /// The least and the most of a value within `CLOSE` pixels of a point.
    fn around(&self, place: usize, value: impl Fn(usize) -> f64) -> (f64, f64) {
        let (width, height) = (self.width, self.least.len() / self.width);
        let (x, y) = (place % width, place / width);
        let rows = y.saturating_sub(CLOSE)..(y + CLOSE + 1).min(height);
        let columns = x.saturating_sub(CLOSE)..(x + CLOSE + 1).min(width);
        let places = rows.flat_map(|y| columns.clone().map(move |x| y * width + x));
        places.fold((f64::MAX, f64::MIN), |(least, most), place| {
            (least.min(value(place)), most.max(value(place)))
        })
    }

    fn light_of(&self, places: &[usize], colour: usize, light: &[[f64; 3]], part: Part) -> Light {
        let average = |of: &dyn Fn(usize) -> f64| {
            places.iter().map(|place| of(*place)).sum::<f64>() / places.len() as f64
        };
        let off = places
            .iter()
            .map(|place| light[*place][colour] - self.least[*place][colour]);
        let mut off: Vec<_> = off.collect();
        // How far noise spreads the points, in sigmas of a Gaussian. It is taken from points near each other, so that a
        // dark part of the square doesn't pass for noise.
        const NEAR: usize = 4; // because the closest ones share their noise
        let differ = off.iter().zip(&off[NEAR..]);
        let mut differ: Vec<_> = differ.map(|(one, other)| (one - other).abs()).collect();
        differ.sort_by(f64::total_cmp);
        let mut sigma = differ[differ.len() / 2] / (0.674 * 2.0_f64.sqrt());
        if part != Part::Foreground {
            // Many trails pass for noise too. They only make points brighter, so the darkest ones tell as well.
            off.sort_by(f64::total_cmp);
            let part = |part: f64| off[(part * off.len() as f64) as usize];
            sigma = sigma.min((part(0.3) - part(0.1)) / 0.757);
        }
        let least = |place: usize| self.least[place][colour];
        let most = |place: usize| self.most[place][colour];
        let trails = |place: usize| self.trails[place][colour];
        let (still, trails) = match part {
            // Where two frames meet, or a frame is noisy, a trail can have less light.
            Part::Sky => (
                (average(&least), average(&most)),
                (
                    0.5 * average(&|place| self.bright_trails[place][colour]),
                    average(&trails),
                ),
            ),
            // The skyline can be a little beside its place, so the light of either side is right.
            Part::Border => (
                (
                    average(&|place| self.around(place, least).0),
                    average(&|place| self.around(place, most).1),
                ),
                (0.0, average(&|place| self.around(place, trails).1)),
            ),
            Part::Foreground => ((average(&least), average(&most)), (0.0, 0.0)),
        };
        Light {
            found: average(&|place| light[place][colour]),
            // Neighbours on the sensor share their noise, so 4 points tell as much as one.
            noise: 3.0 * sigma / (places.len() as f64 / 4.0).sqrt(),
            still,
            trails,
        }
    }
}

/// What can be wrong with a picture, and how much of it hardly anyone would see. With lower limits, a few grains of noise
/// and the gaps between a tree's twigs make a night wrong. With higher ones, a thin mast can vanish.
const FAULTS: [(&str, usize); 8] = [
    ("points of the sky count as foreground", 200),
    ("points of the foreground count as sky", 100),
    ("squares of the foreground are too dark", 4),
    ("squares of the foreground are too bright", 4),
    ("squares of the sky are too dark, or have lost trails", 4),
    ("squares of the sky are too bright", 4),
    ("squares of the skyline are darker than both sides", 4),
    ("squares of the skyline are brighter than both sides", 4),
];

/// A square with less than half the light or more than twice as much counts as so many, because a single one is plain to
/// see.
const PLAIN: usize = 5;

/// What the command made of a night.
#[derive(Clone)]
struct Judged {
    /// How much is wrong, for each of the [`FAULTS`]. Without a skyline, nobody can say.
    amounts: Option<[usize; FAULTS.len()]>,
    wrong: Vec<String>,
    seconds: f64,
}

impl Judged {
    fn new(amounts: [usize; FAULTS.len()]) -> Self {
        let wrong = FAULTS.iter().zip(amounts);
        let wrong = wrong.filter(|((_, most), amount)| amount > most);
        Self {
            amounts: Some(amounts),
            wrong: wrong
                .map(|((what, _), amount)| format!("{amount} {what}"))
                .collect(),
            seconds: 0.0,
        }
    }

    fn without_skyline() -> Self {
        Self {
            amounts: None,
            wrong: vec!["it has no skyline".to_owned()],
            seconds: 0.0,
        }
    }
}

impl random_nights::Judged for Judged {
    fn wrong(&self) -> &[String] {
        &self.wrong
    }

    /// Many nights have a fault that every version has. A night gets worse when one of its faults grows by more than what
    /// hardly anyone would see, and by a tenth. The noise is the same for both versions, so it makes no difference. With
    /// less than a tenth, every change to how a sea is found would count, and with more, a new fault could hide behind a
    /// large old one.
    fn worse_than(&self, before: &Self) -> Option<String> {
        let before = before.amounts?;
        let Some(now) = self.amounts else {
            return Some("it has no skyline any more".to_owned());
        };
        let grown = FAULTS.iter().zip(now.into_iter().zip(before));
        let grown: Vec<_> = grown
            .filter(|((_, most), (now, before))| *now > before + most.max(&(before / 10)))
            .map(|((what, _), (now, before))| format!("{now} {what}, and {before} before"))
            .collect();
        (!grown.is_empty()).then(|| grown.join("; "))
    }

    fn sum_up(all: &[&Self]) -> String {
        let wrong = all.iter().filter(|night| !night.wrong.is_empty()).count();
        let slowest = all.iter().map(|night| night.seconds).fold(0.0, f64::max);
        let nights = all.len();
        let mut said = format!("{nights} nights, {wrong} wrong, slowest {slowest:.1} s");
        for (fault, (what, _)) in FAULTS.iter().enumerate() {
            let amounts = all.iter().filter_map(|night| night.amounts);
            let sum: usize = amounts.map(|amounts| amounts[fault]).sum();
            if sum > 0 {
                said += &format!("\n    {sum} {what}");
            }
        }
        said
    }
}

impl random_nights::Night for RandomNight {
    const KINDS: &'static [Kind<Self>] = kinds::KINDS;
    type Judged = Judged;

    fn draw(kind: &Kind<Self>, number: u32) -> Self {
        let mut random = kind.random(number);
        let mut night = kinds::clear_night(&mut random);
        (kind.change)(&mut night, &mut random);
        if random.happens(0.5) {
            let (by, size) = (random.between(0.05, 0.3), random.between(3.0, 30.0));
            night.say(format!("land {by:.2} rough in patches of {size:.0}"));
            night.land().roughen(by, size, &mut random);
        }
        night
    }

    fn describe(&self) -> String {
        self.said.join(", ")
    }

    fn write(&self, folder: &Path) {
        self.sequence.write(folder, FileType::Raw).unwrap();
    }

    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Judged, String> {
        let out = tempfile::tempdir().unwrap();
        let seconds = random_nights::stack(star_line, &["--draw-skyline"], photos, out.path())?;
        let open = |name| image::open(out.path().join(name)).map(|picture| picture.into_rgb16());
        let picture = open("stack.tif").unwrap();
        // The camera stands still in all of these nights, and only what a moved camera shows is cropped.
        if picture.dimensions() != (self.sequence.width, self.sequence.height) {
            return Err("the app says that the camera moved".to_owned());
        }
        // Without a skyline there is no foreground of its own, and no such picture.
        let judged = open("skyline.tif").map_or_else(
            |_| Judged::without_skyline(),
            |tinted| self.compare(&picture, &tinted),
        );
        Ok(Judged { seconds, ..judged })
    }
}

/// The light of a square of points in one colour.
#[derive(Clone, Copy)]
struct Light {
    found: f64,
    /// How far noise alone can move it.
    noise: f64,
    /// The least and the most that would be right without stars, and what their trails add.
    still: (f64, f64),
    trails: (f64, f64),
}

impl Light {
    fn brighten(&mut self, times: f64) {
        for (least, most) in [&mut self.still, &mut self.trails] {
            *least *= times;
            *most *= times;
        }
    }

    /// Narrows what is right down to what this much dusk makes of it.
    fn know_dusk(&mut self, left: Range<f64>) {
        let (least, most) = self.still;
        self.still = (
            least + left.start * (most - least),
            least + left.end * (most - least),
        );
    }

    /// Nearly black land counts less, because its noise is blotchy. With more, land that is too dark would go unnoticed,
    /// and photographers brighten it.
    const NEARLY_BLACK: f64 = 2e-4;

    /// Whether it is darker than `part` of what would be right. Noise is no reason.
    fn is_below(self, part: f64) -> bool {
        self.found + self.noise + Self::NEARLY_BLACK
            < part * (self.still.0 + self.trails.0 + Self::NEARLY_BLACK)
    }

    fn is_above(self, times: f64) -> bool {
        self.found - self.noise + Self::NEARLY_BLACK
            > times * (self.still.1 + self.trails.1 + Self::NEARLY_BLACK)
    }
}

impl RandomNight {
    /// Compares a stack, and the same with its foreground tinted, with what is really there.
    fn compare(&self, picture: &Picture, tinted: &Picture) -> Judged {
        // Closer to what is right, the noise of the darkest nights would count. Further away, a glance shows it. The sky
        // has more room, because trails and glows are never quite left out.
        const FOREGROUND: Range<f64> = 0.8..1.25;
        const SKY: Range<f64> = 0.75..1.35;
        let truth = Truth::of(&self.sequence);
        let points = picture.pixels().zip(tinted.pixels());
        let is_foreground: Vec<_> = points
            .map(|(point, tinted)| is_tinted(point.0, tinted.0))
            .collect();
        let missed = |is_so: &[bool], has_none_near: Vec<bool>| {
            let both = is_so.iter().zip(has_none_near);
            both.filter(|(is_so, has_none)| **is_so && *has_none)
                .count()
        };
        let sky_as_foreground = truth.far_from(|place| !is_foreground[place], CLOSE);
        let foreground_as_sky = truth.far_from(|place| is_foreground[place], CLOSE);

        let light: Vec<_> = picture
            .pixels()
            .map(|point| point.0.map(to_light))
            .collect();
        let [mut sky, mut border, mut foreground] =
            [Part::Sky, Part::Border, Part::Foreground].map(|part| truth.squares(&light, part));
        let brighter = self.brighter(&sky);
        for light in [&mut sky, &mut border, &mut foreground]
            .into_iter()
            .flatten()
            .flatten()
        {
            light.brighten(brighter);
        }
        // Beside the skyline, the light of either side is right anyway.
        let dusk = self.dusk_left(&sky);
        for light in sky.iter_mut().chain(&mut foreground).flatten() {
            light.know_dusk(dusk.clone());
        }
        let count = |squares: &[[Light; 3]],
                     is_off: &dyn Fn(&Light, f64) -> bool,
                     limit: f64,
                     plain: f64| {
            let squares = squares.iter().map(|light| {
                let is_so = |limit| light.iter().any(|light| is_off(light, limit));
                if is_so(plain) {
                    PLAIN
                } else {
                    usize::from(is_so(limit))
                }
            });
            squares.sum()
        };
        let too_dark = |squares: &[[Light; 3]], limit| {
            count(squares, &|light, part| light.is_below(part), limit, 0.5)
        };
        let too_bright = |squares: &[[Light; 3]], limit| {
            count(squares, &|light, times| light.is_above(times), limit, 2.0)
        };
        Judged::new([
            missed(&truth.is_sky, sky_as_foreground),
            missed(&truth.is_foreground, foreground_as_sky),
            too_dark(&foreground, FOREGROUND.start),
            too_bright(&foreground, FOREGROUND.end),
            too_dark(&sky, SKY.start),
            too_bright(&sky, SKY.end),
            too_dark(&border, SKY.start),
            too_bright(&border, SKY.end),
        ])
    }

    /// How many times as bright as the first frame the whole picture is. It is as bright as the usual frame, but if the
    /// settings changed, nobody can say which one that is. Then it is the one that fits the sky best. A single frame
    /// isn't the usual one.
    fn brighter(&self, sky: &[[Light; 3]]) -> f64 {
        let times = sky
            .iter()
            .flatten()
            .map(|light| light.found / light.still.0);
        let Some(found) = middle(times.collect()) else {
            return 1.0;
        };
        let night = &self.sequence;
        let later = night.later_sensitivity.iter();
        let later =
            later.map(|(first, later)| (*first, later.strength / night.sensitivity.strength));
        let mut changes = vec![(0, 1.0)];
        changes.extend(later);
        changes.push((night.frames, 1.0));
        let last = changes
            .windows(2)
            .filter(|change| change[1].0 > change[0].0 + 1);
        let off = |times: &f64| (found / times).ln().abs();
        let closest = last
            .map(|change| change[0].1)
            .min_by(|one, other| off(one).total_cmp(&off(other)));
        closest.unwrap_or(1.0)
    }

    /// How much of the light between the least and the most a dusk has left in the picture. It fades everywhere at the
    /// same time, so one part of the sky can't have more of it than another. With glows that move, nobody can say.
    fn dusk_left(&self, sky: &[[Light; 3]]) -> Range<f64> {
        if self.sequence.dusk.is_none() || !self.sequence.moving_glows.is_empty() {
            return 0.0..1.0;
        }
        let part = |light: &Light| (light.found - light.still.0) / (light.still.1 - light.still.0);
        let left = middle(sky.iter().flatten().map(part).collect());
        left.map_or(0.0..1.0, |left| {
            let left = left.clamp(0.0, 1.0); // or a sky that is too dark as a whole would pass for less dusk
            left..left
        })
    }
}

/// The one in the middle, if they are sorted.
fn middle(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// A kind that changes nothing would only repeat clear nights.
#[test]
fn every_kind_of_night_is_different_from_a_clear_one() {
    for kind in kinds::KINDS {
        let mut random = kind.random(0);
        let clear = kinds::clear_night(&mut random);
        let mut night = kinds::clear_night(&mut kind.random(0));
        assert!(
            night.sequence == clear.sequence,
            "the same number gives the same night"
        );
        (kind.change)(&mut night, &mut random);
        assert!(
            night.sequence != clear.sequence,
            "{} is a clear night",
            kind.name
        );
        assert!(
            night.said.len() > clear.said.len(),
            "{} says nothing",
            kind.name
        );
    }
}

/// One night of each kind that is always tested. `scripts/random-nights.sh land` tries more.
#[test]
fn the_land_of_random_nights_is_right() {
    random_nights::assert_nothing_is_wrong::<RandomNight>();
}

/// The value in a picture that has this light, the other way round than [`to_light`].
fn from_light(light: f64) -> u16 {
    let value = if light <= 0.003_130_8 {
        12.92 * light
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (value * f64::from(u16::MAX)).round() as u16
}

/// If the judge calls a wrong picture right, no search finds anything. So here is a picture as it should be, and the same
/// one with each fault that a person would see.
#[test]
fn a_wrong_picture_is_judged_wrong() {
    const WIDTH: u32 = 1200;
    const HEIGHT: u32 = 800;
    const SEA: u32 = 500;
    const LAND: u32 = 600;
    // The sky down to row 500, then the sea, and the land from row 600 on. On the left, there is a thin mast, and on the
    // right a tower with a window.
    let mut night = kinds::clear_night(&mut Random::new(1));
    let own = night.sequence.sky.map(|light| 0.7 * light);
    night.sequence.painted_land = Some(PaintedLand::new(WIDTH, HEIGHT));
    night.sequence.sea = Some(Sea {
        top: SEA,
        waves: 0.3,
    });
    let land = night.land();
    land.paint(own, 1.0, |_, y| f64::from(LAND) - y);
    land.stick(own, (300.0, 610.0), (300.0, 200.0), (4.0, 4.0));
    land.paint(own, 1.0, |x, y| (1000.0 - x).max(x - 1100.0).max(300.0 - y));
    land.cut(|x, y| (x - 1050.0).abs().max((y - 350.0).abs()) - 9.0);
    // From the middle on, the photos have a quarter of the light. The picture may be as bright as either half, but not as
    // the one frame that clouds have dimmed.
    let usual = night.sequence.sensitivity;
    let with = |strength: f64| Sensitivity {
        strength: strength * usual.strength,
        ..usual
    };
    let middle = night.sequence.frames / 2;
    night.sequence.later_sensitivity = vec![(2, with(0.6)), (3, usual), (middle, with(0.25))];

    let truth = Truth::of(&night.sequence);
    let mut random = Random::new(1);
    let mut noisy = |light: f64| light + 0.2 * own[1] * random.gaussian();
    let empty: Vec<_> = truth
        .least
        .iter()
        .map(|light| light.map(&mut noisy))
        .collect();
    let place = |x: u32, y: u32| (y * WIDTH + x) as usize;
    let with_trails = |x: u32, y: u32| {
        let (empty, trails) = (empty[place(x, y)], truth.trails[place(x, y)]);
        [0, 1, 2].map(|colour| {
            if truth.is_sky[place(x, y)] {
                empty[colour].max(trails[colour])
            } else {
                empty[colour]
            }
        })
    };
    let is_land = |x: u32, y: u32| !truth.is_sky[place(x, y)];

    type Lights<'a> = &'a dyn Fn(u32, u32) -> [f64; 3];
    type Line<'a> = &'a dyn Fn(u32, u32) -> bool;
    let judge = |light: Lights, is_foreground: Line| {
        let picture = Picture::from_fn(WIDTH, HEIGHT, |x, y| Rgb(light(x, y).map(from_light)));
        let tinted = Picture::from_fn(WIDTH, HEIGHT, |x, y| {
            let tint = if is_foreground(x, y) { 0.5 } else { 0.0 };
            let light = light(x, y).into_iter().zip([0.35, 0.0, 0.08]);
            let mut light =
                light.map(|(light, colour)| from_light(light + tint * (colour - light)));
            Rgb([0; 3].map(|_| light.next().unwrap()))
        });
        night.compare(&picture, &tinted)
    };
    let right = judge(&with_trails, &is_land);
    assert_eq!(right.wrong, [""; 0]);
    let dimmer = judge(
        &|x, y| with_trails(x, y).map(|light| 0.25 * light),
        &is_land,
    );
    assert_eq!(dimmer.wrong, [""; 0], "as bright as the later frames");

    // Another skyline, in a picture with the right light.
    let line = |is_foreground: Line| judge(&with_trails, is_foreground);
    let is_mast = |x: u32, y: u32| (290..310).contains(&x) && y < SEA;
    let is_window = |x: u32, y: u32| (1030..1070).contains(&x) && (330..370).contains(&y);
    let is_right_above = |x: u32, y: u32| (600..800).contains(&x) && (490..SEA).contains(&y);
    // So many times the light in a part of it. Where stars pass, times 0 is the light without them.
    let times = |is_there: Line, times: [f64; 3]| {
        let light = |x: u32, y: u32| {
            let light = with_trails(x, y);
            let times = if is_there(x, y) { times } else { [1.0; 3] };
            [0, 1, 2].map(|colour| times[colour] * light[colour])
        };
        judge(&light, &is_land)
    };
    let everywhere = |_: u32, _: u32| true;
    let on_land = |x: u32, y: u32| (600..700).contains(&x) && y >= 700;
    let small_hole = |x: u32, y: u32| (608..624).contains(&x) && (704..720).contains(&y);
    let along_the_skyline = |_: u32, y: u32| (SEA - 3..SEA + 3).contains(&y);
    let far_up = |x: u32, y: u32| (900..1000).contains(&x) && (20..100).contains(&y);
    let at_the_border = |x: u32, y: u32| x < 16 && (100..300).contains(&y);
    let below_the_skyline = |_: u32, y: u32| (SEA..SEA + 8).contains(&y);
    let above_the_skyline = |_: u32, y: u32| (SEA - 8..SEA).contains(&y);
    let in_the_sea = |x: u32, y: u32| x < 900 && (SEA..LAND).contains(&y);
    let without_trails = |x: u32, y: u32| empty[place(x, y)];
    const SKY_AS_FOREGROUND: usize = 0;
    const FOREGROUND_AS_SKY: usize = 1;
    const DARK_FOREGROUND: usize = 2;
    const BRIGHT_FOREGROUND: usize = 3;
    const DARK_SKY: usize = 4;
    const BRIGHT_SKY: usize = 5;
    const DARK_SKYLINE: usize = 6;
    const BRIGHT_SKYLINE: usize = 7;
    let wrong = [
        (
            "sky above the sea is land",
            vec![SKY_AS_FOREGROUND],
            line(&|x, y| is_land(x, y) || is_right_above(x, y)),
        ),
        (
            "the window is closed",
            vec![SKY_AS_FOREGROUND],
            line(&|x, y| is_land(x, y) || is_window(x, y)),
        ),
        (
            "the mast is gone",
            vec![FOREGROUND_AS_SKY],
            line(&|x, y| is_land(x, y) && !is_mast(x, y)),
        ),
        (
            "the sea is sky",
            vec![FOREGROUND_AS_SKY],
            line(&|x, y| is_land(x, y) && !in_the_sea(x, y)),
        ),
        (
            "dark land",
            vec![DARK_FOREGROUND],
            times(&on_land, [0.65; 3]),
        ),
        (
            "a small hole in the land",
            vec![DARK_FOREGROUND],
            times(&small_hole, [0.0; 3]),
        ),
        (
            "a black sea",
            vec![DARK_FOREGROUND, DARK_SKYLINE],
            times(&in_the_sea, [0.0; 3]),
        ),
        (
            "a dark band below the skyline",
            vec![DARK_FOREGROUND, DARK_SKYLINE],
            times(&below_the_skyline, [0.4; 3]),
        ),
        (
            "a black line along the skyline",
            vec![DARK_FOREGROUND, DARK_SKYLINE],
            times(&along_the_skyline, [0.0; 3]),
        ),
        (
            "a bright line along the skyline",
            vec![BRIGHT_FOREGROUND, BRIGHT_SKYLINE],
            times(&along_the_skyline, [3.0; 3]),
        ),
        (
            "bright land",
            vec![BRIGHT_FOREGROUND],
            times(&on_land, [1.5; 3]),
        ),
        (
            "red land",
            vec![BRIGHT_FOREGROUND],
            times(&on_land, [1.4, 1.0, 1.0]),
        ),
        (
            "a dark patch in the sky",
            vec![DARK_SKY],
            times(&far_up, [0.5; 3]),
        ),
        (
            "a dark border",
            vec![DARK_SKY],
            times(&at_the_border, [0.0; 3]),
        ),
        (
            "a dark halo",
            vec![DARK_SKY],
            times(&above_the_skyline, [0.5; 3]),
        ),
        (
            "no trails",
            vec![DARK_SKY],
            judge(&without_trails, &is_land),
        ),
        (
            "a bright patch in the sky",
            vec![BRIGHT_SKY],
            times(&far_up, [2.0; 3]),
        ),
        (
            "a blue halo",
            vec![BRIGHT_SKY],
            times(&above_the_skyline, [1.0, 1.0, 1.8]),
        ),
        (
            "too bright",
            vec![BRIGHT_FOREGROUND, BRIGHT_SKY, BRIGHT_SKYLINE],
            times(&everywhere, [2.0; 3]),
        ),
        (
            "as dark as a single frame",
            vec![DARK_FOREGROUND, DARK_SKY, DARK_SKYLINE],
            times(&everywhere, [0.6; 3]),
        ),
        (
            "too dark",
            vec![DARK_FOREGROUND, DARK_SKY, DARK_SKYLINE],
            times(&everywhere, [0.1; 3]),
        ),
    ];
    for (what, faults, judged) in &wrong {
        let expected = faults.iter().map(|fault| FAULTS[*fault].0);
        let found = judged.wrong.iter().zip(expected.clone());
        assert!(
            judged.wrong.len() == faults.len() && { found }
                .all(|(found, what)| found.ends_with(what)),
            "{what}: it says {:?} and not {:?}",
            judged.wrong,
            expected.collect::<Vec<_>>()
        );
        assert!(judged.worse_than(&right).is_some(), "{what} is worse");
        assert_eq!(right.worse_than(judged), None, "{what} was wrong before");
    }
}

/// Dusk and glows that move give the sky more than one light that is right. Only what they really do to it counts.
#[test]
fn a_changing_sky_may_have_only_the_light_it_had() {
    let mut night = kinds::clear_night(&mut Random::new(1)).sequence;
    night.stars = Vec::new();
    night.frames = 10;
    let place = |x: usize| 100 * 1200 + x;
    let most_and_least = |night: &MadeUpSequence, x: usize| {
        let truth = Truth::of(night);
        [truth.most[place(x)], truth.least[place(x)]]
    };
    let still = [night.light(0)[place(1100)]; 2];

    // It passes the left side only, and is strongest in the middle of the night.
    let glow = Glow {
        place: (100.0, 100.0),
        reach: (60.0, 60.0),
        light: [0.02, 0.03, 0.04],
        turns: false,
    };
    let strengths = (0..10).map(|frame| if frame == 4 { 1.0 } else { 0.0 });
    night.moving_glows = vec![MovingGlow {
        glow,
        step: (0.0, 0.0),
        strengths: strengths.collect(),
    }];
    let below_the_glow = [night.light(4)[place(100)], night.light(0)[place(100)]];
    assert_eq!(most_and_least(&night, 100), below_the_glow);
    assert_eq!(most_and_least(&night, 1100), still, "far from the glow");

    // If it comes and stays, it is the moon that has risen. The night sky is taken without it.
    night.moving_glows = vec![MovingGlow::that_stays(glow, 4, 10)];
    let before = [night.light(0)[place(100)]; 2];
    assert_eq!(most_and_least(&night, 100), before);

    // The night sky is taken from the darker half of a dusk.
    night.moving_glows.clear();
    night.dusk = Some(Dusk {
        light: [0.1, 0.2, 0.3],
        halves_after: 2.0,
    });
    let darker_half = [5, 9].map(|frame| night.light(frame)[place(1100)]);
    assert_eq!(most_and_least(&night, 1100), darker_half);
}

/// A dusk fades everywhere at the same time, so no part of the sky may have more of it left than the rest. And the whole
/// sky may only be as light as in the darker half of the frames.
#[test]
fn a_sky_with_another_dusk_is_judged_wrong() {
    let mut night = kinds::clear_night(&mut Random::new(1));
    night.sequence.stars = Vec::new();
    night.sequence.frames = 10;
    night.sequence.dusk = Some(Dusk {
        light: night.sequence.sky.map(|light| 20.0 * light),
        halves_after: 2.0,
    });
    let truth = Truth::of(&night.sequence);
    let [first, before, after] = [0, 5, 8].map(|frame| night.sequence.light(frame));
    let half: Vec<_> = after
        .iter()
        .map(|light| light.map(|light| 0.5 * light))
        .collect();
    // The sky has the light of another picture where `is_other` says so. The land is always as it should be.
    let judge = |other: &[[f64; 3]], is_other: fn(u32, u32) -> bool| {
        let light = |x: u32, y: u32| {
            let place = (y * 1200 + x) as usize;
            let is_other = !truth.is_foreground[place] && is_other(x, y);
            if is_other { other[place] } else { after[place] }
        };
        let picture = Picture::from_fn(1200, 800, |x, y| Rgb(light(x, y).map(from_light)));
        let tinted = Picture::from_fn(1200, 800, |x, y| {
            let is_sky = truth.is_sky[(y * 1200 + x) as usize];
            let tint = if is_sky { 0.0 } else { 0.5 };
            let light = light(x, y).into_iter().zip([0.35, 0.0, 0.08]);
            let mut light =
                light.map(|(light, colour)| from_light(light + tint * (colour - light)));
            Rgb([0; 3].map(|_| light.next().unwrap()))
        });
        night.compare(&picture, &tinted).wrong
    };
    const DARK_SKY: usize = 4;
    const BRIGHT_SKY: usize = 5;
    let has =
        |wrong: &[String], fault: usize| wrong.iter().any(|wrong| wrong.ends_with(FAULTS[fault].0));
    let everywhere = |_, _| true;
    assert_eq!(judge(&after, everywhere), [""; 0]);
    assert_eq!(
        judge(&before, everywhere),
        [""; 0],
        "as light as an earlier frame"
    );
    let patch = judge(&before, |x, y| x < 100 && y < 100);
    assert!(patch.len() == 1 && has(&patch, BRIGHT_SKY), "{patch:?}");
    let dark = judge(&half, everywhere);
    assert!(has(&dark, DARK_SKY), "half the light: {dark:?}");
    let bright = judge(&first, everywhere);
    assert!(
        has(&bright, BRIGHT_SKY),
        "as light as the first frame: {bright:?}"
    );
}

/// Many nights have a fault with every version. It counts when it grows.
#[test]
fn a_fault_that_grows_makes_a_night_worse() {
    let with = |squares: usize| Judged::new([0, 0, squares, 0, 0, 0, 0, 0]);
    let is_worse = |now: &Judged, before: &Judged| now.worse_than(before).is_some();
    assert!(is_worse(&with(120), &with(100)), "a fifth more");
    assert!(!is_worse(&with(105), &with(100)), "hardly more");
    assert!(!is_worse(&with(9), &with(6)), "too little to see");
    assert!(!is_worse(&with(100), &with(120)), "less");
    let without = Judged::without_skyline();
    assert!(!without.wrong.is_empty());
    assert!(is_worse(&without, &with(0)), "the skyline is gone");
    assert!(!is_worse(&with(100), &without), "now there is one");
    assert!(!is_worse(&without, &without), "there never was one");
}

/// The wide search behind `scripts/random-nights.sh land`.
#[test]
#[ignore = "for scripts/random-nights.sh"]
fn search() {
    random_nights::search::<RandomNight>();
}
