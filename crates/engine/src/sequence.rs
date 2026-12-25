//! Works out which photos of a folder are the sequence, and in which order they were taken.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use rayon::prelude::*;

use crate::details::{CameraBody, Details, Time};
use crate::exposure::Settings;
use crate::names::file_name;
use crate::steps::{self, Break, ClockChange, Moments};
use crate::{LeftOutFrame, Order, Reason, duplicates, order};

pub(crate) struct Sequence {
    /// The frames in the order they were taken. There is at least one.
    pub frames: Vec<PathBuf>,
    pub order: Order,
    pub breaks: Vec<Break>,
    pub clock_changes: Vec<ClockChange>,
    pub moments: Moments,
    /// What each frame was taken with.
    pub settings: Vec<Settings>,
    /// The photos that aren't used, sorted by name.
    pub left_out: Vec<LeftOutFrame>,
}

impl Sequence {
    /// The photos are sorted by name, and there is at least one.
    pub fn find(photos: &[PathBuf]) -> Self {
        let details: Vec<_> = photos.par_iter().map(|file| Details::read(file)).collect();
        let duplicates = duplicates::find(photos, &details);
        let originals = (0..photos.len()).filter(|place| !duplicates.contains_key(place));
        let (camera, from_one_camera) = from_one_camera(&details, originals);

        let (mut files, mut frames, mut left_out) = (Vec::new(), Vec::new(), Vec::new());
        for (place, (file, details)) in photos.iter().zip(details).enumerate() {
            let reason = if let Some(&used) = duplicates.get(&place) {
                Reason::SameFrame {
                    used: file_name(&photos[used]),
                }
            } else if !from_one_camera.contains(&place) {
                let could_be_the_same =
                    details.camera.could_be(&camera) || camera.could_be(&details.camera);
                if could_be_the_same {
                    Reason::MaybeOtherCamera
                } else {
                    Reason::OtherCamera
                }
            } else {
                files.push(file.clone());
                frames.push(details);
                continue;
            };
            left_out.push(LeftOutFrame {
                file: file_name(file),
                reason,
            });
        }

        use_utc(&mut frames);
        let (places, order) = order::find(&files, &frames);
        let files: Vec<_> = places.iter().map(|&place| files[place].clone()).collect();
        let names: Vec<_> = files.iter().map(|file| file_name(file)).collect();
        let frames: Vec<_> = places.iter().map(|&place| &frames[place]).collect();
        let (breaks, clock_changes, moments) = steps::find(&names, &frames);
        Self {
            order,
            breaks,
            clock_changes,
            moments,
            settings: frames.iter().map(|frame| Settings::of(frame)).collect(),
            left_out,
            frames: files,
        }
    }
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
