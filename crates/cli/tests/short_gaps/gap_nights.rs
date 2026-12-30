//! Nights with all kinds of short gaps, drawn at random but the same in every run. They test how bright the
//! trails are at their joins, and that none of their light runs in front of branches or leaves specks.
//!
//! `cargo test` checks a few of them. `scripts/random-nights.sh gaps` checks as many as you like, and can compare them with
//! an older version.

use std::sync::OnceLock;

use super::*;
use crate::random_nights::{self, Kind, Tested};

mod kinds;

struct RandomNight {
    sequence: MadeUpSequence,
    /// Whether the photos say how long they were exposed.
    exposure_is_known: bool,
    /// The picture without any gap, without the branches and without the lights that are lit in one frame. Drawing it takes
    /// longer than stacking the photos.
    truth: OnceLock<Light>,
}

/// What a command made of a night.
#[derive(Default)]
struct Judged {
    wrong: Vec<String>,
    has_model: bool,
    /// `None` if there are too few places to tell.
    joins: Option<Brightness>,
    /// The same in the middle of the frames, where nothing had to be closed.
    frames: Option<Brightness>,
    /// The part of the light behind the branches that runs in front of them, in the colour with the most. `None` if hardly
    /// any trail passes behind one.
    on_branches: Option<f64>,
    /// How many points are brighter than the sky and every photo.
    specks: usize,
}

/// How bright the trails are in some places. 1 is as bright as without any gap.
#[derive(Clone, Copy)]
struct Brightness {
    /// Where they are darkest, in all colours together.
    darkest: f64,
    /// In the middle of all places, for each colour.
    usual: [f64; 3],
}

impl Brightness {
    fn of(places: &[&Compared]) -> Option<Self> {
        /// With fewer, the noise of a single star decides. With more, too few nights through a long lens can be compared.
        const ENOUGH: usize = 40;
        let all_colours = |one: &&Compared| one.shares.iter().sum::<f64>() / 3.0;
        let usual =
            |colour: usize| part_from_below(places.iter().map(|one| one.shares[colour]), 0.5);
        (places.len() >= ENOUGH).then(|| Self {
            darkest: darkest_twentieth(places.iter().map(all_colours)),
            usual: [0, 1, 2].map(usual),
        })
    }

    fn darkest_colour(&self) -> f64 {
        self.usual.into_iter().fold(f64::MAX, f64::min)
    }
}

impl random_nights::Judged for Judged {
    fn wrong(&self) -> &[String] {
        &self.wrong
    }

    fn worse_than(&self, before: &Self) -> Option<String> {
        // With less room, a different rounding at a few points would count as well. With more, a small step back in every
        // version wouldn't be noticed.
        const DARKER: f64 = 0.03;
        const MORE_ON_BRANCHES: f64 = 0.005;
        let is_darker = |of: fn(&Brightness) -> f64| {
            let both = self.joins.as_ref().zip(before.joins.as_ref());
            both.is_some_and(|(now, before)| of(now) < of(before) - DARKER)
        };
        let both = self.on_branches.zip(before.on_branches);
        if before.has_model && !self.has_model {
            Some("it has no model any more".to_owned())
        } else if is_darker(|joins| joins.darkest) || is_darker(Brightness::darkest_colour) {
            Some("the joins are darker".to_owned())
        } else if both.is_some_and(|(now, before)| now > before + MORE_ON_BRANCHES) {
            Some("more light runs in front of the branches".to_owned())
        } else if self.specks > before.specks {
            Some("there are more specks".to_owned())
        } else {
            let is_new = before.wrong.is_empty() && !self.wrong.is_empty();
            is_new.then(|| "nothing was wrong before".to_owned())
        }
    }

    fn also(&self) -> Option<String> {
        let trails = |some: Option<Brightness>| {
            some.map_or("?".to_owned(), |Brightness { darkest, usual }| {
                format!("{darkest:.2} at the darkest and {usual:.2?} usually")
            })
        };
        let on_branches = self.on_branches.map(|part| format!("{part:.3}"));
        Some(format!(
            "joins {}, frames {}, on branches {}, {} specks",
            trails(self.joins),
            trails(self.frames),
            on_branches.as_deref().unwrap_or("?"),
            self.specks
        ))
    }

    fn sum_up(all: &[&Self]) -> String {
        let count = |is_so: fn(&Self) -> bool| all.iter().filter(|night| is_so(night)).count();
        let joins: Vec<_> = all.iter().filter_map(|night| night.joins).collect();
        let darkest = joins.iter().map(|joins| joins.darkest);
        let usual = joins.iter().map(Brightness::darkest_colour);
        let mut said = format!(
            "{} nights, {} wrong, {} with a model. {} with joins to look at: {:.2} at the darkest, {:.2} usually",
            all.len(),
            count(|night| !night.wrong.is_empty()),
            count(|night| night.has_model),
            joins.len(),
            darkest.fold(f64::NAN, f64::min),
            usual.fold(f64::NAN, f64::min),
        );
        let on_branches: Vec<_> = all.iter().filter_map(|night| night.on_branches).collect();
        if !on_branches.is_empty() {
            let most = on_branches.iter().copied().fold(f64::NAN, f64::max);
            let nights = on_branches.len();
            said += &format!(". {nights} with trails behind branches: {most:.3} in front at most");
        }
        let specks: usize = all.iter().map(|night| night.specks).sum();
        said + &format!(". {specks} specks")
    }
}

impl random_nights::Night for RandomNight {
    const KINDS: &'static [Kind<Self>] = kinds::KINDS;
    type Judged = Judged;

    fn draw(kind: &Kind<Self>, number: u32) -> Self {
        let mut random = kind.random(number);
        let mut night = Self::with(kinds::clear_night(&mut random));
        (kind.change)(&mut night, &mut random);
        night.leave_out_stars_never_seen();
        night
    }

    fn describe(&self) -> String {
        let night = &self.sequence;
        let view = night.view.as_ref().unwrap();
        let mut said = format!(
            "{:.0} px, pole {:.2?}, {} stars, {} frames of {:.0} + {:.1} s, gaps of {:.1} px",
            view.lens.focal_length,
            view.north_pole,
            night.stars.len(),
            night.frames,
            night.exposure_seconds,
            night.dead_seconds,
            self.widest_gap(),
        );
        if night.camera.noise > 0.0 {
            said += &format!(", noise {:.0}", night.camera.noise);
        }
        if let Some(land) = night.foreground {
            // one colour: the land has the same colour as the sky.
            let bright = land.light[1] / night.sky[1];
            said += &format!(
                ", land {bright:.2} times as bright as the sky from row {}",
                land.top
            );
        }
        if !night.walls.is_empty() {
            said += &format!(", {} branches", night.walls.len());
        }
        if !night.lamps.is_empty() {
            said += &format!(
                ", {} lights in frame {}",
                night.lamps.len(),
                night.lamps_lit.start
            );
        }
        if !self.exposure_is_known {
            said += ", no exposure times";
        }
        said
    }

    fn write(&self, folder: &Path) {
        let night = &self.sequence;
        let file_type = if night.camera.noise > 0.0 {
            FileType::Raw
        } else {
            FileType::Tiff16
        };
        let change = |_, details: &mut Details| {
            details.exposure_seconds = details.exposure_seconds.filter(|_| self.exposure_is_known);
        };
        night.write_with(folder, file_type, change).unwrap();
    }

    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Judged, String> {
        let stack = |options: &[&str]| {
            let out = tempfile::tempdir().unwrap();
            random_nights::stack(star_line, options, photos, out.path())?;
            let report = fs::read(out.path().join("report.json")).unwrap();
            let report: Value = serde_json::from_slice(&report).unwrap();
            Ok::<_, String>((read_picture(&out.path().join("stack.tif")), report))
        };
        let (plain, _) = stack(&["--plain"])?;
        let (picture, report) = stack(&[])?;
        Ok(self.compare(&picture, &plain, !report["sky_model"].is_null()))
    }
}

impl RandomNight {
    fn with(sequence: MadeUpSequence) -> Self {
        Self {
            sequence,
            exposure_is_known: true,
            truth: OnceLock::new(),
        }
    }

    /// Drawing takes much longer with all the stars that a long lens never sees.
    fn leave_out_stars_never_seen(&mut self) {
        const BESIDE: f64 = 20.0;
        let night = self.sequence.clone();
        let moments: Vec<_> = (0..4 * night.frames)
            .map(|quarter| {
                night.middle(quarter / 4) + night.exposure_seconds * f64::from(quarter % 4) / 4.0
            })
            .collect();
        self.sequence.stars.retain(|star| {
            moments.iter().any(|moment| {
                let (x, y) = night.star_position(star, *moment);
                (-BESIDE..f64::from(night.width) + BESIDE).contains(&x)
                    && (-BESIDE..f64::from(night.height) + BESIDE).contains(&y)
            })
        });
    }

    /// How far the fastest star moves between two frames, in pixels.
    fn widest_gap(&self) -> f64 {
        let night = &self.sequence;
        let is_seen = |star: &&Star| {
            let (x, y) = night.star_position(star, night.middle(night.frames / 2));
            (0.0..f64::from(night.width)).contains(&x)
                && (0.0..f64::from(night.height)).contains(&y)
        };
        let moves = night.stars.iter().filter(is_seen).map(|star| {
            let [start, end] =
                [0.0, night.dead_seconds].map(|seconds| night.star_position(star, seconds));
            (end.0 - start.0).hypot(end.1 - start.1)
        });
        moves.fold(0.0, f64::max)
    }

    fn truth(&self) -> &Light {
        self.truth.get_or_init(|| {
            let bare = MadeUpSequence {
                walls: Vec::new(),
                lamps: Vec::new(),
                ..self.sequence.clone()
            };
            let mut truth = without_any_gap(&bare);
            // The moments don't end exactly with the last frame, so a trail would be a little too short.
            for frame in [0, bare.frames - 1] {
                truth.points = brightest(truth.points, bare.light(frame));
            }
            truth
        })
    }

    /// Compares a finished picture with what is really there. The plain stack has the brightest light of all photos.
    fn compare(&self, picture: &Light, plain: &Light, has_model: bool) -> Judged {
        let mut wrong = Vec::new();
        if !has_model {
            wrong.push("there is no model of the sky, so every gap is open".to_owned());
        }
        let (joins, frames) = self.trails(picture, &mut wrong);
        let on_branches = self.on_branches(picture, &mut wrong);
        let specks = self.specks(picture, plain);
        if specks > 0 {
            wrong.push(format!(
                "{specks} points are brighter than the sky and every photo"
            ));
        }
        Judged {
            wrong,
            has_model,
            joins,
            frames,
            on_branches,
            specks,
        }
    }

    /// How bright the trails are at the joins and in the frames.
    fn trails(
        &self,
        picture: &Light,
        wrong: &mut Vec<String>,
    ) -> (Option<Brightness>, Option<Brightness>) {
        /// The spec's limit for a night without noise.
        const LEAST: f64 = 0.9;
        /// How far a colour can usually be off in the frames. With less, much noise and guessed colours would count. With more,
        /// it wouldn't show if all trails were darker.
        const FRAMES_OFF: f64 = 0.15;
        /// And how far the joins can be from the frames. With less, the darker one of two noisy frames would count. With more,
        /// a colour that is missing a sixth of its light wouldn't.
        const JOINS_OFF: f64 = 0.12;
        /// The joins of a trail are open if they usually have less light than this. In a gap that is much narrower than the
        /// trail, there is about half of it. With more, single faint trails that are closed a pixel beside their path would
        /// count too.
        const OPEN: f64 = 0.6;
        /// With fewer places, noise decides whether a trail is open.
        const PLACES_OF_A_TRAIL: usize = 12;

        let night = &self.sequence;
        let places = self.places(picture);
        // The gap reaches so far to both sides of its middle, as a part of the time from one frame to the next.
        let in_gap = night.dead_seconds / (night.exposure_seconds + night.dead_seconds) / 2.0;
        let there = |is_there: &dyn Fn(f64) -> bool| -> Vec<&Compared> {
            let there = places.iter();
            there
                .filter(|one| is_there(one.away_from_join(night)))
                .collect()
        };
        let at_joins = there(&|away| away < in_gap.max(0.05));
        let in_frames = there(&|away| away > in_gap.max(0.2) + 0.1);

        let trails = at_joins.chunk_by(|one, next| one.star == next.star);
        let is_open = |places: &&[&Compared]| {
            let shares = places.iter().flat_map(|one| one.shares);
            places.len() >= PLACES_OF_A_TRAIL && part_from_below(shares, 0.5) < OPEN
        };
        let open = trails.filter(is_open).count();
        if open > 0 {
            wrong.push(format!("{open} trails have open gaps"));
        }

        let (joins, frames) = (Brightness::of(&at_joins), Brightness::of(&in_frames));
        let Some((at_joins, in_frames)) = joins.zip(frames) else {
            let few = at_joins.len().min(in_frames.len());
            wrong.push(format!("there are only {few} places of trails to look at"));
            return (joins, frames);
        };
        let least = if night.camera.noise > 0.0 {
            LEAST.min(in_frames.darkest - DARKER_WITH_NOISE)
        } else {
            LEAST
        };
        if at_joins.darkest < least {
            wrong.push(format!(
                "the darkest joins have {:.2} of their light, and the frames {:.2}",
                at_joins.darkest, in_frames.darkest
            ));
        }
        let (at_joins, in_frames) = (at_joins.usual, in_frames.usual);
        let is_off = |colour: usize| (at_joins[colour] - in_frames[colour]).abs() > JOINS_OFF;
        if (0..3).any(is_off) {
            wrong.push(format!(
                "the joins usually have {at_joins:.2?} of each colour, and the frames {in_frames:.2?}"
            ));
        }
        if in_frames
            .iter()
            .any(|share| (share - 1.0).abs() > FRAMES_OFF)
        {
            wrong.push(format!(
                "the trails usually have {in_frames:.2?} of each colour"
            ));
        }
        (joins, frames)
    }

    /// The places of trails that can be compared.
    fn places(&self, picture: &Light) -> Vec<Compared> {
        let night = &self.sequence;
        // Beside land and branches, gaps stay open as far as the frames are turned. So they do where a light in one frame
        // covers the star, because the two frames don't show the same then.
        let beside = 5.0 + self.widest_gap();
        let mut compared = compare(night, picture, self.truth(), |_| true);
        let followed: Vec<_> = (night.stars.iter())
            .filter(|star| self.is_followed(star))
            .collect();
        compared.retain(|one| {
            let is_followed = followed.contains(&&one.star);
            let place = night.star_position(&one.star, one.seconds);
            // Nothing in a picture is brighter than white.
            let is_white = one.expected.iter().any(|light| *light > 0.95);
            !is_followed
                && piece_of_trail(night, one) > 5.0
                && !is_white
                && !self.is_beside_land(place, beside)
                && !self.is_beside_light(place, beside)
        });
        compared
    }

    /// Whether another star is on the same trail right before or behind this one. Without any gap, the two are always in the
    /// same frame and their light adds up. In the photos, only a part of it does.
    fn is_followed(&self, star: &Star) -> bool {
        const PIXELS_BESIDE: f64 = 5.0;
        const FRAMES_AWAY: f64 = 2.0;
        const DAY: f64 = 86_164.0;
        let night = &self.sequence;
        let focal_length = night.view.as_ref().unwrap().lens.focal_length;
        let beside = (PIXELS_BESIDE / focal_length).to_degrees();
        let away = FRAMES_AWAY * (night.exposure_seconds + night.dead_seconds) / DAY * 360.0;
        night.stars.iter().any(|other| {
            let around = (other.angle - star.angle + 180.0).rem_euclid(360.0) - 180.0;
            other != star && (other.distance - star.distance).abs() < beside && around.abs() < away
        })
    }

    /// Whether a light in one frame is so close to a place.
    fn is_beside_light(&self, (x, y): (f64, f64), beside: f64) -> bool {
        let mut lights = self.sequence.lamps.iter();
        lights.any(|light| (light.place.0 - x).hypot(light.place.1 - y) < beside)
    }

    fn is_beside_land(&self, (x, y): (f64, f64), beside: f64) -> bool {
        let night = &self.sequence;
        let is_near = |range: &std::ops::Range<u32>, at: f64| {
            (f64::from(range.start) - beside..f64::from(range.end) + beside).contains(&at)
        };
        let is_near_land = (night.foreground).is_some_and(|land| y > f64::from(land.top) - beside);
        let mut walls = night.walls.iter();
        is_near_land || walls.any(|wall| is_near(&wall.columns, x) && is_near(&wall.rows, y))
    }

    /// The part of the light of bright trails behind the branches that the picture shows in front of them.
    fn on_branches(&self, picture: &Light, wrong: &mut Vec<String>) -> Option<f64> {
        const BRIGHT: f64 = 0.1;
        /// Only so much of a point's light counts, or a single white trail would decide.
        const COUNTED: f64 = 0.2;
        /// Everything fainter is far from any trail.
        const NOTHING: f64 = 0.001;
        /// So much light has to be behind the branches, or behind one of them. With less, noise decides.
        const ENOUGH: f64 = 5.0;
        const ENOUGH_BEHIND_ONE: f64 = 1.0;
        /// With less, noise alone would count as light. With more, bright trails that shine on the branches a little wouldn't.
        const MOST: f64 = 0.02;
        /// The same for a single branch, which has fewer points.
        const MOST_ON_ONE: f64 = 0.2;

        let night = &self.sequence;
        if night.walls.is_empty() {
            return None;
        }
        let land = night.foreground?.light;
        // The brightest of some noisy frames is a little brighter than the branch itself, also where no star passes.
        let (mut elsewhere, mut without) = ([0.0; 3], 0.0);
        let mut branches = vec![Branch::default(); night.walls.len()];
        for (number, (light, star)) in picture.points.iter().zip(&self.truth().points).enumerate() {
            let x = (number % picture.width) as u32;
            let y = (number / picture.width) as u32;
            let Some(branch) = night.walls.iter().position(|wall| wall.is_at(x, y)) else {
                continue;
            };
            let star: [f64; 3] =
                std::array::from_fn(|colour| (star[colour] - night.sky[colour]).min(COUNTED));
            if star.iter().all(|light| *light > BRIGHT) {
                let branch = &mut branches[branch];
                branch.points += 1.0;
                for colour in 0..3 {
                    branch.in_front[colour] += (light[colour] - land[colour]).min(COUNTED);
                    branch.behind[colour] += star[colour];
                }
            } else if star.iter().all(|light| *light < NOTHING) {
                without += 1.0;
                (0..3).for_each(|colour| elsewhere[colour] += light[colour] - land[colour]);
            }
        }
        let noise = elsewhere.map(|light| light / without);
        let all = branches.iter().fold(Branch::default(), Branch::and);
        if all.light_behind() < ENOUGH {
            wrong.push("hardly any trail passes behind a branch".to_owned());
            return None;
        }

        let part = all.part_in_front(noise);
        if part > MOST {
            wrong.push(format!(
                "{part:.3} of the light behind the branches runs in front of them"
            ));
        }
        let ones = branches.iter();
        let ones = ones.filter(|one| one.light_behind() > ENOUGH_BEHIND_ONE);
        let one = ones.map(|one| one.part_in_front(noise)).fold(0.0, f64::max);
        if one > MOST_ON_ONE {
            wrong.push(format!(
                "{one:.2} of the light behind a single branch runs in front of it"
            ));
        }
        Some(part)
    }

    /// How many points are brighter than everything around them, both in the sky without any gap and in the photos. The photos
    /// count too because the colours of a sharp star are a little off in RAW files. The lights in one frame are left out: of
    /// a red light on a white trail, the plain stack only has the trail.
    fn specks(&self, picture: &Light, plain: &Light) -> usize {
        /// The colours of a sensor repeat every 2 pixels. With less, the wrong colours of a sharp star would count as soon as
        /// they are 1 pixel further along its trail. With more, specks a little further from a trail wouldn't count either.
        const AROUND: usize = 2;
        /// With less, the edges of trails that are a little wider at the joins would count. With more, faint specks wouldn't.
        const BRIGHTER: f64 = 0.05;
        /// So many times as bright as around it is still no speck. With less, sharp stars in noisy RAW files would count,
        /// because their colours are guessed from the points beside them. With more, a trail with twice its light wouldn't.
        const MANY_TIMES: f64 = 1.3;
        /// The brightest of all points in all frames has so many times the usual noise.
        const MOST_NOISE: f64 = 12.0;
        /// So far around a light in one frame, its own frame shows something of it.
        const LIGHT: f64 = 3.0;
        let camera = &self.sequence.camera;
        let room = BRIGHTER + MOST_NOISE * camera.noise / f64::from(camera.white_level);
        let truth = self.truth();
        let width = picture.width;
        let is_bright = |x: usize, y: usize| {
            let around = (y - AROUND..=y + AROUND)
                .flat_map(|y| (x - AROUND..=x + AROUND).map(move |x| y * width + x));
            let around: Vec<_> = around.collect();
            (0..3).any(|colour| {
                let there = around
                    .iter()
                    .map(|place| truth.points[*place][colour].max(plain.points[*place][colour]));
                picture.points[y * width + x][colour]
                    > MANY_TIMES * there.fold(0.0, f64::max) + room
            })
        };
        let places = (AROUND..picture.height - AROUND)
            .flat_map(|y| (AROUND..width - AROUND).map(move |x| (x, y)));
        places
            .filter(|&(x, y)| is_bright(x, y) && !self.is_beside_light((x as f64, y as f64), LIGHT))
            .count()
    }
}

/// The light at a branch where bright trails pass behind it.
#[derive(Clone, Copy, Default)]
struct Branch {
    points: f64,
    in_front: [f64; 3],
    behind: [f64; 3],
}

impl Branch {
    fn and(self, other: &Self) -> Self {
        let add = |one: [f64; 3], other: [f64; 3]| std::array::from_fn(|at| one[at] + other[at]);
        Self {
            points: self.points + other.points,
            in_front: add(self.in_front, other.in_front),
            behind: add(self.behind, other.behind),
        }
    }

    /// In the colour with the least.
    fn light_behind(&self) -> f64 {
        self.behind.into_iter().fold(f64::MAX, f64::min)
    }

    /// The part of the light behind it that runs in front of it, in the colour with the most.
    fn part_in_front(&self, noise: [f64; 3]) -> f64 {
        let part = |at: usize| (self.in_front[at] - self.points * noise[at]) / self.behind[at];
        (0..3).map(part).fold(f64::MIN, f64::max)
    }
}

/// One night of each kind that is always tested. `scripts/random-nights.sh gaps` tries more.
#[test]
fn trails_have_no_gaps_and_stay_behind_branches_on_random_nights() {
    random_nights::assert_nothing_is_wrong::<RandomNight>();
}

/// A night with its plain stack and its finished picture.
fn stacked(name: &str) -> (RandomNight, Light, Light) {
    let kind = kinds::KINDS.iter().find(|kind| kind.name == name).unwrap();
    let night = <RandomNight as random_nights::Night>::draw(kind, 0);
    let photos = tempfile::tempdir().unwrap();
    random_nights::Night::write(&night, photos.path());
    let [plain, picture] =
        [&["--plain"][..], &[]].map(|options| stack_folder(options, photos.path()).0);
    (night, plain, picture)
}

/// If the judge calls a faulty picture right, no search finds anything.
#[track_caller]
fn assert_judged(night: &RandomNight, picture: &Light, plain: &Light, wrong: &[&str]) {
    let judged = night.compare(picture, plain, true).wrong;
    let is_said = |part: &&str| judged.iter().any(|line| line.contains(part));
    assert_eq!(judged.is_empty(), wrong.is_empty(), "{judged:?}");
    assert!(wrong.iter().all(is_said), "{judged:?} instead of {wrong:?}");
}

/// A picture without any gap in which the light of some trails has changed at the joins, to so many times of what it was.
fn with_other_joins(night: &RandomNight, trails: impl Fn(usize) -> bool, times: [f64; 3]) -> Light {
    let sequence = &night.sequence;
    let start_to_start = sequence.exposure_seconds + sequence.dead_seconds;
    let gap = sequence.dead_seconds / start_to_start / 2.0;
    let truth = night.truth();
    let mut picture = truth.clone();
    let places = night.places(truth);
    let trail = places.chunk_by(|one, next| one.star == next.star);
    let changed = trail.enumerate().filter(|(number, _)| trails(*number));
    let at_joins = changed
        .flat_map(|(_, places)| places)
        .filter(|one| one.away_from_join(sequence) < gap.max(0.05));
    for one in at_joins {
        let (x, y) = sequence.star_position(&one.star, one.seconds);
        for (x, y) in (-3..=3)
            .flat_map(|down| (-3..=3).map(move |right| (x + f64::from(right), y + f64::from(down))))
        {
            let place = y.round() as usize * picture.width + x.round() as usize;
            for colour in 0..3 {
                let sky = sequence.sky[colour];
                picture.points[place][colour] =
                    sky + times[colour] * (truth.points[place][colour] - sky);
            }
        }
    }
    picture
}

#[test]
fn dark_and_bright_joins_are_judged_wrong() {
    let (night, plain, _) = stacked("wide");
    let truth = night.truth();
    let all = |_| true;

    assert_judged(&night, truth, &plain, &[]);
    assert_judged(
        &night,
        &plain,
        &plain,
        &["the darkest joins", "the joins usually", "open gaps"],
    );
    let no_model = night.compare(truth, &plain, false).wrong;
    assert!(no_model[0].contains("no model"), "{no_model:?}");
    for colour in 0..3 {
        let mut times = [1.0; 3];
        times[colour] = 0.8;
        assert_judged(
            &night,
            &with_other_joins(&night, all, times),
            &plain,
            &["the joins usually"],
        );
    }
    let bright = with_other_joins(&night, all, [1.5; 3]);
    assert_judged(&night, &bright, &plain, &["the joins usually"]);
    let every_tenth = with_other_joins(&night, |trail| trail % 10 == 0, [0.0; 3]);
    assert_judged(&night, &every_tenth, &plain, &["open gaps"]);

    let mut dark = truth.clone();
    for light in &mut dark.points {
        let sky = night.sequence.sky;
        *light = std::array::from_fn(|colour| (light[colour] + sky[colour]) / 2.0);
    }
    assert_judged(&night, &dark, &plain, &["the trails usually"]);

    let hardly_any_star = MadeUpSequence {
        stars: night.sequence.stars[..3].to_vec(),
        ..night.sequence.clone()
    };
    let night = RandomNight::with(hardly_any_star);
    assert_judged(
        &night,
        night.truth(),
        &plain,
        &["places of trails to look at"],
    );
}

#[test]
fn light_in_front_of_branches_is_judged_wrong() {
    let (mut night, plain, picture) = stacked("dark-branches");
    // So much of the light behind some branches in front of them.
    let with_light = |part: f64, is_there: &dyn Fn(usize) -> bool| {
        let mut picture = picture.clone();
        let sequence = &night.sequence;
        let points = picture.points.iter_mut().zip(&night.truth().points);
        for (place, (light, star)) in points.enumerate() {
            let (x, y) = ((place % plain.width) as u32, (place / plain.width) as u32);
            let mut branches = sequence.walls.iter().enumerate();
            if branches.any(|(number, wall)| wall.is_at(x, y) && is_there(number)) {
                for colour in 0..3 {
                    light[colour] += part * (star[colour] - sequence.sky[colour]);
                }
            }
        }
        picture
    };

    assert_judged(&night, &picture, &plain, &[]);
    let faint = with_light(0.05, &|_| true);
    assert_judged(
        &night,
        &faint,
        &plain,
        &["of the light behind the branches"],
    );
    let on_one = with_light(1.0, &|branch| branch == 1);
    assert_judged(&night, &on_one, &plain, &["behind a single branch"]);

    night.sequence.walls.truncate(1);
    assert_judged(
        &night,
        &picture,
        &plain,
        &["hardly any trail passes behind"],
    );
}

#[test]
fn specks_are_judged_wrong() {
    let (night, plain, picture) = stacked("lights-in-one-frame");
    let is_dark = |light: [f64; 3]| light.iter().all(|light| *light < 0.3);
    let middle = picture.points.len() / 2 + picture.width / 2;
    let speck = (middle..)
        .find(|place| is_dark(night.truth().points[*place]) && is_dark(plain.points[*place]))
        .unwrap();

    assert_judged(&night, &picture, &plain, &[]);
    for colour in 0..3 {
        let mut picture = picture.clone();
        picture.points[speck][colour] = 0.9;
        assert_judged(
            &night,
            &picture,
            &plain,
            &["brighter than the sky and every photo"],
        );
    }
}

/// The wide search behind `scripts/random-nights.sh gaps`.
#[test]
#[ignore = "for scripts/random-nights.sh"]
fn search() {
    random_nights::search::<RandomNight>();
}
