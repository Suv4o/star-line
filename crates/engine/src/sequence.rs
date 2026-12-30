//! Works out which photos of a folder are the sequence, and in which order they were taken.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use rayon::prelude::*;

use crate::details::{CameraBody, Details, Time};
use crate::exposure::Settings;
use crate::names::file_name;
use crate::steps::{self, Break, ClockChange, Moments};
use crate::{
    Doubt, Error, LeftOutFrame, Order, PhotoTaken, Project, Reason, duplicates, order, test_shots,
};

pub(crate) struct Sequence {
    /// The frames in the order they were taken. There is at least one.
    pub frames: Vec<PathBuf>,
    pub order: Order,
    pub breaks: Vec<Break>,
    pub clock_changes: Vec<ClockChange>,
    pub moments: Moments,
    /// For each frame, how many seconds it would start after the one before it if the camera went straight on. `None` for
    /// the first one.
    pub usual_steps: Vec<Option<f64>>,
    /// What each frame was taken with.
    pub settings: Vec<Settings>,
    /// The photos that aren't used, sorted by name.
    pub left_out: Vec<LeftOutFrame>,
    /// The frames that are only used because the photographer brought them back, sorted by name.
    pub brought_back: Vec<LeftOutFrame>,
    /// All photos in the order they were taken.
    pub time_line: Vec<PhotoTaken>,
}

impl Sequence {
    /// The photos are those in the project's folder, sorted by name, and there is at least one.
    pub fn find(photos: &[PathBuf], project: &Project) -> Result<Self, Error> {
        let choices = Choices::of(project, photos)?;
        let details: Vec<_> = photos.par_iter().map(|file| Details::read(file)).collect();
        let duplicates = duplicates::find(photos, &details);
        let (automatic, in_order) = Automatic::of(photos, &details, duplicates);
        let in_order = add_brought_back(photos, &details, &automatic, in_order, &choices)?;

        let used_for: Vec<_> = (in_order.places.iter())
            .map(|&place| choices.used_for(place, &automatic))
            .collect();
        let used = used_for.concat();
        // Where each of them is in the order.
        let frames: Vec<_> = (used_for.iter().enumerate())
            .flat_map(|(frame, photos)| photos.iter().map(move |_| frame))
            .collect();
        if frames.is_empty() {
            return Err(Error::EverythingLeftOut {
                folder: project.photos.clone(),
            });
        }

        let name = |place: usize| file_name(&photos[place]);
        let names: Vec<_> = (in_order.places.iter().zip(&used_for))
            .map(|(&place, used)| name(used.first().copied().unwrap_or(place)))
            .collect();
        let steps = steps::find(&names, &in_order.frames.iter().collect::<Vec<_>>());

        let (is_used, not_used): (Vec<_>, Vec<_>) =
            (0..photos.len()).partition(|place| used.contains(place));
        let left_out = not_used.into_iter().map(|place| LeftOutFrame {
            file: name(place),
            reason: match (
                choices.instead_of(place, &automatic),
                &automatic.reasons[place],
            ) {
                (Some(other), _) => Reason::SameFrame { other: name(other) },
                (None, Some(reason)) => reason.clone(),
                (None, None) => Reason::YourChoice,
            },
        });
        let brought_back = is_used.into_iter().filter_map(|place| {
            let reason = automatic.reasons[place].clone()?;
            Some(LeftOutFrame {
                file: name(place),
                reason,
            })
        });
        let time_line = time_line(&in_order.places, &details, &automatic.duplicates);
        let time_line = time_line.into_iter().map(|place| PhotoTaken {
            file: name(place),
            taken: details[place].time_shown.clone(),
            exposure_seconds: details[place].exposure_seconds,
            aperture: details[place].aperture,
            iso: details[place].iso,
            automatic: automatic.reasons[place].clone(),
        });
        Ok(Self {
            left_out: left_out.collect(),
            brought_back: brought_back.collect(),
            time_line: time_line.collect(),
            breaks: (steps.each.iter())
                .filter_map(|step| step.break_here.clone())
                .collect(),
            clock_changes: (steps.each.iter())
                .filter_map(|step| step.clock_change.clone())
                .collect(),
            moments: steps.moments.of(&frames),
            usual_steps: (0..frames.len())
                .map(|number| {
                    let before = frames[number.checked_sub(1)?];
                    Some(steps.each.get(before)?.usual_seconds)
                })
                .collect(),
            settings: (frames.iter())
                .map(|&frame| Settings::of(&in_order.frames[frame]))
                .collect(),
            frames: used.iter().map(|&place| photos[place].clone()).collect(),
            order: in_order.order,
        })
    }
}

/// What Star Line decides by itself. The photographer's choice for one photo doesn't change it for any other.
struct Automatic {
    /// For each photo that shows the same frame as another, the place of the one that counts.
    duplicates: HashMap<usize, usize>,
    /// Why each photo is left out, or `None` if it is used.
    reasons: Vec<Option<Reason>>,
}

impl Automatic {
    /// Also returns the photos of the sequence's camera in order.
    fn of(
        photos: &[PathBuf],
        details: &[Details],
        duplicates: HashMap<usize, usize>,
    ) -> (Self, InOrder) {
        let originals = (0..photos.len()).filter(|place| !duplicates.contains_key(place));
        let (camera, same_camera) = from_one_camera(details, originals);
        let reason = |place: usize| {
            if let Some(&counts) = duplicates.get(&place) {
                let other = file_name(&photos[counts]);
                return Some(Reason::SameFrame { other });
            }
            let own = &details[place].camera;
            if same_camera.contains(&place) {
                None
            } else if own.could_be(&camera) || camera.could_be(own) {
                Some(Reason::MaybeOtherCamera)
            } else {
                Some(Reason::OtherCamera)
            }
        };
        let mut reasons: Vec<_> = (0..photos.len()).map(reason).collect();
        let in_order = InOrder::of(photos, details, same_camera);
        for (&place, reason) in in_order.places.iter().zip(in_order.not_in_sequence()) {
            reasons[place] = reason;
        }
        let automatic = Self {
            duplicates,
            reasons,
        };
        (automatic, in_order)
    }

    /// Of all photos that show the same frame as this one, the one that counts.
    fn original(&self, place: usize) -> usize {
        self.duplicates.get(&place).copied().unwrap_or(place)
    }
}

/// Photos that may be from another camera only get a place in the order if the photographer brings them back.
fn add_brought_back(
    photos: &[PathBuf],
    details: &[Details],
    automatic: &Automatic,
    in_order: InOrder,
    choices: &Choices,
) -> Result<InOrder, Error> {
    let mut more = Vec::new();
    for &place in &choices.bring_back {
        let original = automatic.original(place);
        match automatic.reasons[original] {
            Some(Reason::OtherCamera) => {
                return Err(Error::BroughtBackFromOtherCamera {
                    photo: file_name(&photos[place]),
                });
            }
            Some(Reason::MaybeOtherCamera) if !more.contains(&original) => more.push(original),
            _ => {}
        }
    }
    if more.is_empty() {
        return Ok(in_order);
    }
    let places = [in_order.places, more].concat();
    Ok(InOrder::of(photos, details, places))
}

/// What the photographer says about photos, by their places among the photos.
struct Choices {
    leave_out: BTreeSet<usize>,
    bring_back: BTreeSet<usize>,
}

impl Choices {
    fn of(project: &Project, photos: &[PathBuf]) -> Result<Self, Error> {
        let places: HashMap<_, _> = (photos.iter().enumerate())
            .map(|(place, file)| (file_name(file), place))
            .collect();
        let find = |names: &[String]| -> Result<BTreeSet<_>, Error> {
            let place = |name: &String| {
                places
                    .get(name)
                    .copied()
                    .ok_or_else(|| Error::UnknownPhoto {
                        photo: name.clone(),
                        folder: project.photos.clone(),
                    })
            };
            names.iter().map(place).collect()
        };
        let choices = Self {
            leave_out: find(&project.leave_out)?,
            bring_back: find(&project.bring_back)?,
        };
        match choices.leave_out.intersection(&choices.bring_back).next() {
            Some(&both) => Err(Error::LeftOutAndBroughtBack {
                photo: file_name(&photos[both]),
            }),
            None => Ok(choices),
        }
    }

    /// Which photos are used for a frame, by the place of the one that counts. If others that show the same were
    /// brought back, they take its place.
    fn used_for(&self, original: usize, automatic: &Automatic) -> Vec<usize> {
        let same = |place: &&usize| automatic.original(**place) == original;
        let brought_back: Vec<_> = self.bring_back.iter().filter(same).copied().collect();
        let is_used = automatic.reasons[original].is_none() && !self.leave_out.contains(&original);
        if brought_back.is_empty() && is_used {
            vec![original]
        } else {
            brought_back
        }
    }

    /// The photo that was brought back and shows the same as this one.
    fn instead_of(&self, place: usize, automatic: &Automatic) -> Option<usize> {
        let original = automatic.original(place);
        let mut brought_back = self.bring_back.iter().copied();
        brought_back.find(|&other| automatic.original(other) == original)
    }
}

/// Frames in the order they were taken.
struct InOrder {
    /// Where each of them is among the photos.
    places: Vec<usize>,
    frames: Vec<Details>,
    order: Order,
}

impl InOrder {
    fn of(photos: &[PathBuf], details: &[Details], mut places: Vec<usize>) -> Self {
        places.sort_unstable(); // the photos are sorted by name
        let files: Vec<_> = places.iter().map(|&place| photos[place].clone()).collect();
        let mut frames: Vec<_> = places.iter().map(|&place| details[place].clone()).collect();
        use_utc(&mut frames);
        let (sorted, order) = order::find(&files, &frames);
        Self {
            places: sorted.iter().map(|&at| places[at]).collect(),
            frames: sorted.iter().map(|&at| frames[at].clone()).collect(),
            order,
        }
    }

    /// For each frame, why it isn't part of the sequence. If the order may be wrong, so may the pauses that tell it.
    fn not_in_sequence(&self) -> Vec<Option<Reason>> {
        let is_doubtful = |doubt: &Doubt| matches!(doubt, Doubt::Contradiction | Doubt::Overlap);
        if self.order.doubts.iter().any(is_doubtful) {
            return vec![None; self.frames.len()];
        }
        let names = vec![String::new(); self.frames.len()]; // nobody reads what is found with them
        let steps = steps::find(&names, &self.frames.iter().collect::<Vec<_>>());
        let settings: Vec<_> = self.frames.iter().map(Settings::of).collect();
        test_shots::find(&settings, &steps)
    }
}

/// The places of all photos in the order they were taken. `in_order` has those of the sequence's camera in their order.
/// Photos of other cameras go where their own times put them, or to the end, and duplicates after the photo that they
/// show again.
fn time_line(
    in_order: &[usize],
    details: &[Details],
    duplicates: &HashMap<usize, usize>,
) -> Vec<usize> {
    let mut line = in_order.to_vec();
    let is_missing = |place: &usize| !duplicates.contains_key(place) && !in_order.contains(place);
    for place in (0..details.len()).filter(is_missing) {
        let is_later = |other: &usize| {
            let times = details[place].time.zip(details[*other].time);
            times.is_some_and(|(own, others)| others.compare(own).is_gt())
        };
        let next = line.iter().position(is_later).unwrap_or(line.len());
        line.insert(next, place);
    }
    let mut same = HashMap::<_, Vec<_>>::new();
    for duplicate in (0..details.len()).filter(|place| duplicates.contains_key(place)) {
        let original = duplicates[&duplicate];
        same.entry(original).or_default().push(duplicate);
    }
    let with_duplicates = |place: usize| {
        let same = same.get(&place).cloned().unwrap_or_default();
        [vec![place], same].concat()
    };
    line.into_iter().flat_map(with_duplicates).collect()
}

/// Turns the times into UTC if they are from several time zones, as when summer time ends during the night. A
/// photo has no time then if it doesn't give its zone, or if that is too far from the others'.
fn use_utc(details: &mut [Details]) {
    const SUMMER_TIME: i64 = 3600;
    let mut zones = HashMap::<_, usize>::new();
    for zone in details.iter().filter_map(|photo| photo.ahead_of_utc) {
        *zones.entry(zone).or_default() += 1;
    }
    let usual = zones.iter().max_by_key(|&(zone, photos)| (photos, zone));
    let Some((&usual, _)) = usual.filter(|_| zones.len() > 1) else {
        return;
    };
    for photo in details {
        let zone = photo
            .ahead_of_utc
            .filter(|zone| (zone - usual).abs() <= SUMMER_TIME);
        photo.time = photo.time.zip(zone).map(|(time, ahead)| Time {
            seconds: time.seconds - ahead,
            ..time
        });
    }
}

/// Chooses the camera that took the most of these photos, and returns it with its photos. Of two that took as
/// many, it is the one with the first photo by name.
///
/// A photo that lost what it said about its camera belongs to the only one it can be from. If it can be from
/// several, it isn't used with any of them, because two cameras must never be mixed.
fn from_one_camera(
    details: &[Details],
    places: impl Iterator<Item = usize> + Clone,
) -> (CameraBody, Vec<usize>) {
    let said: HashSet<_> = places.clone().map(|place| &details[place].camera).collect();
    let is_vague = |one: &CameraBody| {
        let mut others = said.iter().filter(|&&other| other != one);
        others.any(|other| one.could_be(other))
    };
    let cameras: Vec<_> = said.iter().filter(|camera| !is_vague(camera)).collect();

    let mut photos = HashMap::<_, Vec<_>>::new();
    for place in places {
        let camera = &details[place].camera;
        let mut possible = cameras.iter().filter(|other| camera.could_be(other));
        let camera = match (possible.next(), possible.next()) {
            (Some(only), None) => only,
            _ => camera,
        };
        photos.entry(camera).or_default().push(place);
    }
    let (camera, photos) = photos
        .into_iter()
        .max_by_key(|(_, photos)| (photos.len(), Reverse(photos[0])))
        .expect("a folder without photos is refused before");
    (camera.clone(), photos)
}
