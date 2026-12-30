//! Finds the photos that were taken around a sequence and aren't part of it: test shots and stray frames.
//!
//! Only what the camera wrote about each photo is used. While setting up, the photographer takes photos one by one, looks
//! at them and changes the settings. In a sequence, the camera takes many in a row, one right after the other.
//!
//! A good frame that is lost is worse than a test shot that stays. So only photos that stand nearly alone are left out.
//! Three alike that are long enough to show stars, one right after the other, stay whatever happened around them.
//! `random_nights_lose_none_of_their_frames` tries that with the habits of many photographers.

use std::ops::Range;

use crate::Reason;
use crate::exposure::Settings;
use crate::sky_model::median;
use crate::steps::Steps;

/// Photos with no long pause between them. Unlike in a run, the camera may have paused for a moment.
struct Row {
    photos: Range<usize>,
    /// How long the camera had paused before the first of them, in seconds.
    pause: f64,
    /// Whether another photo would have fitted into that pause.
    is_long_pause: bool,
    /// Whether it is a sequence, or a part of one.
    is_long: bool,
}

/// For each photo, why it isn't part of the sequence, or `None` if it is. The photos are in the order they were
/// taken.
///
/// In doubt, a photo counts as a part of it. So all of them do if hardly any follow each other, or if too many would
/// be left out: then somebody took the sequence by hand.
pub(crate) fn find(settings: &[Settings], steps: &Steps) -> Vec<Option<Reason>> {
    /// After so many seconds without a photo, a few more aren't part of the sequence, whatever their settings are.
    /// With a shorter time, the last frames after a long pause would be left out. With a longer one, photos of the sunset
    /// would count as test shots, and if there are many, they would all stay.
    const ANOTHER_TIME: f64 = 3600.0;
    /// At most one in so many photos of one evening can be left out. With a smaller number, a few photos in a row are
    /// enough to throw out most of a sequence that was taken by hand. With a larger one, all test shots stay in a short
    /// sequence.
    const ONE_IN: usize = 4;

    let mut reasons = vec![None; settings.len()];
    let rows = rows(settings, steps);
    if !rows.iter().any(|row| row.is_long) {
        return reasons;
    }
    let mut strays = Vec::new();
    for evening in rows.chunk_by(|_, next| next.pause <= ANOTHER_TIME) {
        let photos = evening[0].photos.start..evening[evening.len() - 1].photos.end;
        let has_stars = settings[photos.clone()].iter().any(may_show_stars);
        if !has_stars || !evening.iter().any(|row| row.is_long) {
            strays.extend(photos);
            continue;
        }
        let found = in_one_evening(settings, evening);
        if found.len() * ONE_IN <= photos.len() {
            for (photo, reason) in found {
                reasons[photo] = Some(reason);
            }
        }
    }
    // If most photos were taken hours from the sequence, somebody took them that way. With a smaller share, a few
    // daylight photos would stay in a short sequence.
    if strays.len() * 2 <= settings.len() {
        for photo in strays {
            reasons[photo] = Some(Reason::StrayFrame);
        }
    }
    reasons
}

/// The photos of one evening that aren't part of its sequence. At least one of the rows is long.
fn in_one_evening(settings: &[Settings], rows: &[Row]) -> Vec<(usize, Reason)> {
    let first = rows.iter().position(|row| row.is_long);
    let last = rows.iter().rposition(|row| row.is_long);
    let (first, last) = first.zip(last).expect("one of the rows is long");

    let before = rows[0].photos.start..rows[first].photos.start;
    let mut found: Vec<_> = before.map(|photo| (photo, Reason::TestShot)).collect();

    // Between two parts of the sequence, the photographer raises the ISO or opens the aperture as it gets darker, and
    // often takes a few photos before the next change. They show the same trails. Only with another exposure time than
    // before and after, a photo is a test shot.
    let mut long_before = first;
    for next in first + 1..=last {
        if !rows[next].is_long {
            continue;
        }
        let around = [&rows[long_before], &rows[next]];
        let between = around[0].photos.end..around[1].photos.start;
        let is_part = |photo: usize| {
            let mut others = around.iter().flat_map(|row| row.photos.clone());
            others.any(|other| settings[photo].are_meant_as_long_as(&settings[other]))
        };
        let tests = between.filter(|&photo| !is_part(photo));
        found.extend(tests.map(|photo| (photo, Reason::TestShot)));
        long_before = next;
    }

    // After the sequence, photographers light up the land for a photo of its own. But they also start the camera again
    // for a few more frames.
    let sequence = &rows[last].photos;
    let is_stray = |row: &&Row| {
        let is_part = |other: usize| settings[row.photos.start].are_meant_like(&settings[other]);
        row.is_long_pause && !sequence.clone().any(is_part)
    };
    if let Some(stray) = rows[last + 1..].iter().find(is_stray) {
        let end = rows[rows.len() - 1].photos.end;
        found.extend((stray.photos.start..end).map(|photo| (photo, Reason::StrayFrame)));
    }
    found
}

/// Splits the photos into rows. A new one starts after a long pause, and also if the settings were changed after a
/// look at the photo.
fn rows(settings: &[Settings], steps: &Steps) -> Vec<Row> {
    /// A pause in which the photographer may have looked at the photo, compared with the time that it took. With a
    /// smaller share, a dusk would fall apart where the ISO was raised. With a larger one, test shots would pass for a
    /// part of the sequence.
    const LOOK: f64 = 0.5;
    /// Turning a dial takes up to so many seconds. So a shorter pause alone doesn't show that somebody looked at a photo,
    /// however short that is. With more, short test shots that were taken alike would pass for a sequence, also with a
    /// look after each.
    const DIAL: f64 = 5.0;
    /// So many photos that were taken alike without a look are a sequence and not a test, however short they are. With
    /// two, some tests would pass for a sequence. With more, short stretches in the dusk would be lost. Photos in
    /// daylight don't count, because the camera often takes a few of them in a row.
    const ALIKE: usize = 3;
    /// If the camera goes on for as long as so many photos usually take, it is a sequence too, also if each of them has
    /// other settings. The half makes up for rounded times.
    const PHOTOS: f64 = 2.5;
    /// And also after so many seconds. Nobody waits longer for test shots, however long the exposures are. With more, two
    /// long exposures before a pause would be lost.
    const MOST: f64 = 300.0;

    // How long each photo takes with the time until the next one can start.
    let last = settings.last().and_then(|settings| settings.seconds);
    let lengths = (steps.each.iter()).map(|step| step.usual_seconds);
    let mut lengths: Vec<_> = lengths
        .chain([last.unwrap_or(0.0) + steps.dead_seconds])
        .collect();
    let usual = median(lengths.iter().copied()).expect("there is at least one photo");
    let enough = (PHOTOS * usual).min(MOST);
    // A single long exposure, such as one for the land, is no sequence.
    for length in &mut lengths {
        *length = length.min(usual);
    }

    let new = |photo: usize, pause: f64, is_long_pause: bool| Row {
        photos: photo..photo + 1,
        pause,
        is_long_pause,
        is_long: lengths[photo] >= enough,
    };
    let mut rows = vec![new(0, 0.0, false)];
    // Since the last look at a photo: how long the camera went on, and how many photos it took alike.
    let (mut without_look, mut alike) = (lengths[0], 1);
    for (photo, step) in steps.each.iter().enumerate() {
        let next = photo + 1;
        let row = rows.last_mut().expect("there is at least one");
        let is_as_long = |a: usize, b: usize| settings[a].are_meant_as_long_as(&settings[b]);
        let is_changed = !settings[photo].are_meant_like(&settings[next]);
        // If frames may be missing, the camera may have gone straight on.
        let is_pause = is_changed || !step.may_miss_frames;
        let pause = step.pause_seconds.filter(|_| is_pause).unwrap_or(0.0);
        let is_look = pause >= DIAL.max(LOOK * step.usual_seconds);
        let is_long_pause = is_look && pause >= step.usual_seconds;
        // Nobody needs a long look at a photo that is much too bright.
        let was_tried = row.photos.start == photo || !is_as_long(photo - 1, photo);
        let is_short_look =
            pause > 0.0 && was_tried && !is_as_long(photo, next) && !step.is_by_timer;
        if is_long_pause || (is_look && is_changed) || is_short_look {
            rows.push(new(next, pause, is_long_pause));
            (without_look, alike) = (lengths[next], 1);
            continue;
        }
        if is_look {
            (without_look, alike) = (0.0, 0);
        }
        without_look += lengths[next];
        alike = if is_changed { 1 } else { alike + 1 };
        row.photos.end = next + 1;
        row.is_long |= without_look >= enough || alike >= ALIKE && may_show_stars(&settings[next]);
    }
    rows
}

/// Whether the exposure was long enough for more than the brightest stars. Photos of the land in daylight aren't.
fn may_show_stars(settings: &Settings) -> bool {
    settings.seconds.is_none_or(|seconds| seconds >= 1.0)
}
