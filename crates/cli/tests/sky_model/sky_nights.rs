//! Nights that are drawn at random but are the same in every run, to test the rule that every step between two
//! frames is right in the report, or listed as unconfirmed.
//!
//! `cargo test` checks a few of them. `scripts/random-nights.sh sky` checks as many as you like, and can compare them with
//! an older version.

use std::f64::consts::TAU;

use super::*;
use crate::random_nights::{self, Kind, Tested};

mod kinds;

/// Everything about a night that can be wrong.
struct RandomNight {
    sequence: MadeUpSequence,
    /// From which frame on the clock is changed, and by how many seconds.
    clock_changes: Vec<(u32, f64)>,
    without_time: Vec<u32>,
    in_whole_seconds: bool,
    /// The photos that somebody deleted.
    deleted: Vec<u32>,
}

/// Drawing takes much longer with all the stars that a long lens never sees. A star keeps its distance from the
/// pole, so it is never closer to the middle of the picture than the difference of their distances.
fn leave_out_stars_never_seen(night: &mut MadeUpSequence) {
    /// For a camera that is moved, and for distortion.
    const SPARE: f64 = 10.0;
    let view = night.view.as_ref().unwrap();
    if view.lens.projection != Projection::Rectilinear {
        return; // it sees most of the sky
    }
    let [right, down, ahead] = view.north_pole;
    let middle = right.hypot(down).atan2(ahead).to_degrees();
    let half_diagonal = f64::from(night.width).hypot(f64::from(night.height)) / 2.0;
    let corner = (half_diagonal / view.lens.focal_length).atan().to_degrees();
    night
        .stars
        .retain(|star| (star.distance - middle).abs() < corner + SPARE);
}

impl RandomNight {
    fn with_a_right_clock(sequence: MadeUpSequence) -> Self {
        Self {
            sequence,
            clock_changes: Vec::new(),
            without_time: Vec::new(),
            in_whole_seconds: false,
            deleted: Vec::new(),
        }
    }

    fn focal_length(&self) -> f64 {
        self.sequence.view.as_ref().unwrap().lens.focal_length
    }
}

/// What the command made of a night.
#[derive(Default)]
struct Judged {
    has_model: bool,
    /// What is wrong in the report although it doesn't say so.
    wrong: Vec<String>,
    /// The steps that the report calls unconfirmed.
    listed: Vec<usize>,
    /// How many of them are right.
    right_but_listed: usize,
    seconds: f64,
}

impl random_nights::Judged for Judged {
    fn wrong(&self) -> &[String] {
        &self.wrong
    }

    fn worse_than(&self, before: &Self) -> Option<String> {
        if !before.wrong.is_empty() {
            None
        } else if !self.wrong.is_empty() {
            Some("it was right before".to_owned())
        } else {
            let has_lost_model = before.has_model && !self.has_model;
            has_lost_model.then(|| "it has no model any more".to_owned())
        }
    }

    fn also(&self) -> Option<String> {
        Some(format!("listed: {:?}", self.listed))
    }

    fn sum_up(all: &[&Self]) -> String {
        let count = |is_so: fn(&Judged) -> bool| all.iter().filter(|night| is_so(night)).count();
        format!(
            "{} nights, {} wrong, {} with a model, {} certain, {} right steps listed, slowest {:.1} s",
            all.len(),
            count(|night| !night.wrong.is_empty()),
            count(|night| night.has_model),
            count(|night| night.has_model && night.listed.is_empty()),
            all.iter()
                .map(|night| night.right_but_listed)
                .sum::<usize>(),
            all.iter().map(|night| night.seconds).fold(0.0, f64::max),
        )
    }
}

impl random_nights::Night for RandomNight {
    const KINDS: &'static [Kind<Self>] = kinds::KINDS;
    type Judged = Judged;

    fn draw(kind: &Kind<Self>, number: u32) -> Self {
        let mut random = kind.random(number);
        let mut night = Self::with_a_right_clock(kinds::clear_night(&mut random));
        (kind.change)(&mut night, &mut random);
        leave_out_stars_never_seen(&mut night.sequence);
        // Nobody could tell a change of a few seconds from a camera that needed a little longer.
        night.clock_changes.retain(|(_, by)| by.abs() > 5.0);
        night
    }

    fn write(&self, folder: &Path) {
        let night = &self.sequence;
        let file_type = if night.camera.noise > 0.0 {
            FileType::Raw
        } else {
            FileType::Tiff16
        };
        let files = night.write_with(folder, file_type, |frame, details| {
            change_the_clock(&self.clock_changes, &self.without_time, frame, details);
            details.sub_seconds = !self.in_whole_seconds;
        });
        let files = files.unwrap();
        for frame in &self.deleted {
            fs::remove_file(&files[*frame as usize]).unwrap();
        }
    }

    fn describe(&self) -> String {
        let night = &self.sequence;
        let view = night.view.as_ref().unwrap();
        let mut said = format!(
            "{:?} {:.0} px, {}x{}, pole {:.2?}, {} stars, {} frames of {:.0} + {:.1} s",
            view.lens.projection,
            view.lens.focal_length,
            night.width,
            night.height,
            view.north_pole,
            night.stars.len(),
            night.frames,
            night.exposure_seconds,
            night.dead_seconds,
        );
        let mut add = |is_there: bool, what: String| {
            if is_there {
                said += &format!(", {what}");
            }
        };
        let clouds = night
            .clouds
            .iter()
            .map(|clouds| (&clouds.frames, clouds.cover));
        let clouds: Vec<_> = clouds.collect();
        add(
            !night.pauses.is_empty(),
            format!("pauses {:.0?}", night.pauses),
        );
        add(
            !self.clock_changes.is_empty(),
            format!("clock {:.0?}", self.clock_changes),
        );
        add(
            !self.without_time.is_empty(),
            format!("no time {:?}", self.without_time),
        );
        add(
            !self.deleted.is_empty(),
            format!("deleted {:?}", self.deleted),
        );
        add(self.in_whole_seconds, "whole seconds".to_owned());
        add(!clouds.is_empty(), format!("clouds {clouds:.2?}"));
        add(night.moved.is_some(), format!("moved {:.1?}", night.moved));
        if let Some((first, Rotation { axis, degrees })) = night.rotated {
            let what = format!("turned at {first} by {degrees:.2} degrees around {axis:.2?}");
            add(true, what);
        }
        add(
            night.drift != (0.0, 0.0),
            format!("drift {:.2?}", night.drift),
        );
        add(
            night.trembling > 0.0,
            format!("trembling {:.2}", night.trembling),
        );
        add(night.wind > 0.0, format!("wind {:.2}", night.wind));
        add(night.scatter > 0.0, format!("scatter {:.2}", night.scatter));
        add(
            night.glitter.is_some(),
            format!("glitter {:?}", night.glitter),
        );
        add(
            !night.lamps.is_empty(),
            format!("{} lamps {:?}", night.lamps.len(), night.lamps_lit),
        );
        add(
            !night.lit_frames.is_empty(),
            format!("lit {:?}", night.lit_frames),
        );
        add(night.dusk.is_some(), format!("dusk {:.1?}", night.dusk));
        add(
            !night.later_exposures.is_empty(),
            format!("then {:.0?}", night.later_exposures),
        );
        said
    }

    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Judged, String> {
        let out = tempfile::tempdir().unwrap();
        let seconds = random_nights::stack(star_line, &[], photos, out.path())?;
        let report = fs::read_to_string(out.path().join("report.json")).unwrap();
        let judged = self.compare(&serde_json::from_str(&report).unwrap());
        Ok(Judged { seconds, ..judged })
    }
}

impl RandomNight {
    /// Compares a report with what really happened.
    fn compare(&self, report: &serde_json::Value) -> Judged {
        /// How far off stars may be without a word about it, if the time or the lens is wrong.
        const PIXELS: f64 = 1.0;
        let night = &self.sequence;
        let mut judged = Judged::default();
        if report["sky_model"].is_null() {
            return judged;
        }
        judged.has_model = true;
        // The first versions with a model listed nothing.
        if !report["sky_model"]["unconfirmed_steps"].is_null() {
            judged.listed = unconfirmed(report);
        }
        let model = Model::of(report, night);
        // After a few frames, a long pause makes them look like test shots.
        let left_out = report["frames_left_out"].as_array().unwrap();
        let left_out: Vec<_> = (left_out.iter())
            .map(|photo| number(&photo["file"]) as u32)
            .collect();
        let frames: Vec<u32> = (0..night.frames)
            .filter(|frame| !self.deleted.contains(frame) && !left_out.contains(frame))
            .collect();
        assert_eq!(frames.len(), model.turned_degrees.len(), "{report}");
        // A camera that trembles moves the stars as well.
        let most = PIXELS.max(night.trembling);
        for (place, pair) in frames.windows(2).enumerate() {
            let [before, after] = pair else { continue };
            let real = night.middle(*after) - night.middle(*before);
            let turned = model.turned_degrees[place + 1] - model.turned_degrees[place];
            let said = turned / 360.0 * DAY;
            // The stars are the same again a day later.
            let off = (said - real + DAY / 2.0).rem_euclid(DAY) - DAY / 2.0;
            let is_listed = judged.listed.contains(&(*after as usize));
            let pixels = self.typically_off(*after, |star, seconds| {
                Some(night.star_position(star, seconds + off))
            });
            if said < -0.5 {
                let what = format!("the sky turns back by {said:.0} s before frame {after}");
                judged.wrong.push(what);
            } else if off.abs() < MOST_SECONDS_OFF {
                judged.right_but_listed += usize::from(is_listed);
            } else if pixels > most && !is_listed {
                let what = format!("the step to frame {after} is {off:+.0} s off, {pixels:.1} px");
                judged.wrong.push(what);
            }
            // With the right time, only the lens and the pole can be wrong. A camera that was turned has another
            // pole afterwards.
            if night.rotated.is_none() {
                let degrees = real / DAY * 360.0;
                let pixels = self.typically_off(*after, |star, seconds| {
                    // The model knows the lens only as far as the picture goes.
                    let place = night.star_position(star, seconds - real);
                    (self.is_in_the_picture(place)).then(|| model.moved(place, degrees))
                });
                if pixels > most && !is_listed {
                    let what = format!("the lens is {pixels:.1} px off at frame {after}");
                    judged.wrong.push(what);
                }
            }
        }
        judged
    }

    fn is_in_the_picture(&self, (x, y): (f64, f64)) -> bool {
        let night = &self.sequence;
        (0.0..f64::from(night.width)).contains(&x) && (0.0..f64::from(night.height)).contains(&y)
    }

    /// How far stars in the picture are from a `guess` in a frame, except for the worst twentieth. The guess is
    /// asked with a star and the middle of the frame's exposure. It can be anywhere, or `None` if it can't tell.
    fn typically_off(&self, frame: u32, guess: impl Fn(&Star, f64) -> Option<(f64, f64)>) -> f64 {
        /// So many tell enough.
        const STARS: usize = 200;
        let night = &self.sequence;
        let seconds = night.middle(frame);
        let off = night.stars.iter().filter_map(|star| {
            let (x, y) = night.star_position(star, seconds);
            if !self.is_in_the_picture((x, y)) {
                return None;
            }
            guess(star, seconds).map(|guess| (guess.0 - x).hypot(guess.1 - y))
        });
        let mut off: Vec<f64> = off.take(STARS).collect();
        off.sort_by(f64::total_cmp);
        off.get(off.len() * 19 / 20).copied().unwrap_or(0.0)
    }
}

/// One night of each kind that is always tested. `scripts/random-nights.sh sky` tries more.
#[test]
fn a_wrong_step_is_never_called_right_on_random_nights() {
    let all = random_nights::assert_nothing_is_wrong::<RandomNight>();

    // These nights are quick to stack, and most of them have a model without any doubt. Otherwise this would pass
    // without looking at any step.
    let is_certain = |night: &&Judged| night.has_model && night.listed.is_empty();
    let certain = all.iter().filter(is_certain).count();
    let all = all.len();
    assert!(certain > all / 2, "only {certain} of {all} are certain");
}

/// If the judge calls a wrong report right, no search finds anything.
#[test]
fn a_wrong_report_is_judged_wrong() {
    const HOUR: f64 = 3600.0;
    let mut long_pause = easy_night();
    long_pause.pauses = vec![(15, 2.0 * HOUR)];
    // Six hours later, none of its stars are in the picture any more.
    let mut others_later = night_far_from_the_pole();
    leave_out_stars_never_seen(&mut others_later);
    for (sequence, frame, wrong_times) in [
        (long_pause, 15, [30.0, 60.0, 6.0 * HOUR]),
        (others_later, 5, [60.0, 6.0 * HOUR, 12.0 * HOUR]),
    ] {
        let report = report(&sequence, FileType::Tiff16);
        let night = RandomNight::with_a_right_clock(sequence);
        let wrong = |report: &serde_json::Value| night.compare(report).wrong;
        assert_eq!(wrong(&report), [""; 0]);
        let with_a_longer_step = |seconds: f64| {
            let mut changed = report.clone();
            let turned = changed["sky_model"]["turned_degrees"].as_array_mut();
            for turned in &mut turned.unwrap()[frame..] {
                *turned = json!(turned.as_f64().unwrap() + seconds / DAY * 360.0);
            }
            changed
        };
        for seconds in wrong_times {
            let mut changed = with_a_longer_step(seconds);
            assert!(!wrong(&changed).is_empty(), "{seconds} s off isn't noticed");
            let after = format!("frame-{:04}.tif", frame + 1);
            changed["sky_model"]["unconfirmed_steps"] = json!([{ "between": ["", after] }]);
            assert_eq!(wrong(&changed), [""; 0], "{seconds} s off, but listed");
        }
        let turns_back = with_a_longer_step(-3.0 * HOUR);
        assert!(!wrong(&turns_back).is_empty(), "the sky turns back");
        let mut other_lens = report.clone();
        other_lens["sky_model"]["lens"]["projection"] = json!("equidistant");
        other_lens["sky_model"]["north_pole"] = json!([0.0, 0.5, 1.0]);
        assert!(!wrong(&other_lens).is_empty(), "another lens and pole");
    }
}

/// The wide search behind `scripts/random-nights.sh sky`.
#[test]
#[ignore = "for scripts/random-nights.sh"]
fn search() {
    random_nights::search::<RandomNight>();
}
