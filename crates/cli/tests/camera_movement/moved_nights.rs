//! Nights in which the camera moved, or didn't, drawn at random but the same in every run. They test how far the frames
//! still are from each other after those that moved are turned back.
//!
//! `cargo test` checks a few of them. `scripts/random-nights.sh moves` checks as many as you like, and can compare them with
//! an older version.

use super::*;
use crate::random_nights::{self, Kind, Tested};

mod kinds;

/// A mistake of so many pixels can't be seen. It comes on top of the half pixel by which every frame may be off.
const HARDLY: f64 = 0.4;

/// And so large a part of a movement, because nobody knows the lens better than that where the land hides the stars.
const OF_MOVEMENT: f64 = 0.02;

/// Frames that moved less than this, in pixels, stay as they are.
const STAYS: f64 = 0.5;

struct RandomNight {
    sequence: MadeUpSequence,
    file_type: FileType,
    /// Whether the engine may say that nobody can tell how the camera moved.
    may_be_unknown: bool,
    said: Vec<String>,
}

/// What a command made of a night.
struct Judged {
    wrong: Vec<String>,
    is_known: bool,
    /// How far a frame still is from where it belongs, at most, in pixels at its worst place.
    furthest: f64,
}

impl RandomNight {
    /// How far the picture moved from one frame to another, at its worst place.
    fn moved(&self, from: u32, to: u32) -> f64 {
        moved(&self.sequence, from, to)
    }

    fn say(&mut self, what: String) {
        self.said.push(what);
    }

    fn compare(&self, report: &serde_json::Value) -> Judged {
        let numbers = |names: &serde_json::Value| -> Vec<u32> {
            let names: Vec<String> = serde_json::from_value(names.clone()).unwrap();
            let number = |name: &String| -> Option<u32> {
                name["frame-".len()..].split('.').next()?.parse().ok()
            };
            names
                .iter()
                .map(|name| number(name).unwrap_or_else(|| panic!("{name}")) - 1)
                .collect()
        };
        let frames = numbers(&report["frames_used"]);
        let movement = &report["camera_movement"];
        let mut wrong = Vec::new();
        let mut allowed = vec![STAYS + HARDLY; frames.len()];
        let off: Vec<f64> = if movement.is_null() {
            // All of them stay as they are. The best that can be said of that is how far they are from the one in the middle.
            let from = |steady: &u32| {
                let off = frames.iter().map(|&frame| self.moved(*steady, frame));
                off.collect::<Vec<_>>()
            };
            let all = frames.iter().map(from);
            all.min_by(|a, b| most(a).total_cmp(&most(b))).unwrap()
        } else {
            let said: Vec<f64> = serde_json::from_value(movement["moved_pixels"].clone()).unwrap();
            let straightened = numbers(&movement["straightened"]);
            let steady = said.iter().position(|&moved| moved == 0.0).unwrap();
            let off = frames.iter().zip(&said).zip(&mut allowed);
            let off = off.map(|((&frame, said), allowed)| {
                let really = self.moved(frames[steady], frame);
                *allowed += OF_MOVEMENT * really;
                if !straightened.contains(&frame) {
                    return really;
                }
                if really < STAYS - HARDLY {
                    wrong.push(format!(
                        "frame {frame} moved by {really:.2} pixels and is turned back by {said:.2}"
                    ));
                }
                (said - really).abs() + STAYS
            });
            off.collect()
        };
        let furthest = most(&off);
        if !movement.is_null() {
            for ((frame, off), allowed) in frames.iter().zip(&off).zip(allowed) {
                if *off > allowed {
                    wrong.push(format!("frame {frame} is still off by {off:.2} pixels"));
                }
            }
        } else if !self.may_be_unknown {
            wrong.push("it doesn't say how the camera moved".to_owned());
        }
        Judged {
            wrong,
            is_known: !movement.is_null(),
            furthest,
        }
    }
}

fn most(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

impl random_nights::Judged for Judged {
    fn wrong(&self) -> &[String] {
        &self.wrong
    }

    fn worse_than(&self, before: &Self) -> Option<String> {
        let is_further = self.furthest > before.furthest.max(STAYS) + HARDLY;
        is_further.then(|| "the frames are further apart".to_owned())
    }

    fn also(&self) -> Option<String> {
        Some(format!("off by up to {:.2} pixels", self.furthest))
    }

    fn sum_up(all: &[&Self]) -> String {
        let count = |is_so: fn(&Self) -> bool| all.iter().filter(|night| is_so(night)).count();
        let furthest: Vec<_> = all.iter().map(|night| night.furthest).collect();
        format!(
            "{} nights, {} wrong, {} in which nobody can tell. Frames are off by up to {:.2} pixels",
            all.len(),
            count(|night| !night.wrong.is_empty()),
            count(|night| !night.is_known),
            most(&furthest),
        )
    }
}

impl random_nights::Night for RandomNight {
    const KINDS: &'static [Kind<Self>] = kinds::KINDS;
    type Judged = Judged;

    fn draw(kind: &Kind<Self>, number: u32) -> Self {
        let mut random = kind.random(number);
        let mut night = kinds::steady_night(&mut random);
        (kind.change)(&mut night, &mut random);
        night
    }

    fn describe(&self) -> String {
        let night = &self.sequence;
        let view = night.view.as_ref().unwrap();
        let mut said = format!(
            "{:?} {:.0} px, pole {:.2?}, {} frames of {:.0} + {:.1} s",
            view.lens.projection,
            view.lens.focal_length,
            view.north_pole,
            night.frames,
            night.exposure_seconds,
            night.dead_seconds,
        );
        for what in &self.said {
            said += &format!(", {what}");
        }
        for turn in &night.camera_turns {
            let [from, to] = turn.between;
            let moved = self.moved(from, to);
            said += &format!(", moved by {moved:.2} px in frames {from} to {to}");
        }
        said
    }

    fn write(&self, folder: &Path) {
        self.sequence.write(folder, self.file_type).unwrap();
    }

    fn judge(&self, photos: &Path, star_line: &Path) -> Result<Judged, String> {
        let out = tempfile::tempdir().unwrap();
        random_nights::stack(star_line, &[], photos, out.path())?;
        let report = fs::read_to_string(out.path().join("report.json")).unwrap();
        Ok(self.compare(&serde_json::from_str(&report).unwrap()))
    }
}

/// One night of each kind that is always tested. `scripts/random-nights.sh moves` tries more.
#[test]
fn the_camera_is_followed_through_random_nights() {
    random_nights::assert_nothing_is_wrong::<RandomNight>();
}

/// The tripod sank and was bumped there. Undoing that puts the stars a little further off, because nobody knows it exactly, and
/// only few stars show it. Other nights of this kind may stay unknown.
#[test]
fn a_movement_that_is_only_roughly_known_isnt_taken_for_fog() {
    let mut kinds = kinds::KINDS.iter();
    let hot_pixels = kinds.find(|kind| kind.name == "hot-pixels").unwrap();

    let judged = random_nights::judge::<RandomNight>(hot_pixels, 129);

    assert!(judged.is_known, "nobody can tell how the camera moved");
    assert!(judged.wrong.is_empty(), "{:?}", judged.wrong);
}

/// The wide search behind `scripts/random-nights.sh moves`.
#[test]
#[ignore = "for scripts/random-nights.sh"]
fn search() {
    random_nights::search::<RandomNight>();
}
