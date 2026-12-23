//! Puts the frames of one camera in the order they were taken.

use std::cmp::Ordering;
use std::path::PathBuf;

use serde::Serialize;

use crate::details::Details;
use crate::names::numbers_in_names;

/// How the frames were put in order, and how sure that is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Order {
    /// What the order comes from.
    pub from: Source,
    /// What else says the same.
    pub confirmed_by: Vec<Source>,
    /// Whether there are no doubts.
    pub sure: bool,
    /// Why the order could be wrong.
    pub doubts: Vec<Doubt>,
}

/// Something that can put frames in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    CaptureTime,
    ShutterCount,
    /// The numbers that the camera gave the folder and the file. If it didn't write them into the files, they
    /// come from names that look like a camera's.
    FileNumbers,
    FileNames,
}

/// A reason why the order could be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// The order comes from numbers or names alone, and nothing else says the same.
    Unconfirmed,
    /// The capture times contradict the camera's counters or the names of the files, and it isn't clear which
    /// of them are right.
    Contradiction,
    /// Some frames don't say when they were taken. They are where their names put them or, if the names
    /// aren't in the order of the other frames, at the end.
    TimeUnknown,
    /// Some frames have the same capture time, and only their names tell them apart.
    SameTime,
    /// Some frames start while the one before them is still being exposed, which one camera can't do.
    Overlap,
}

/// Names that were changed at random hardly ever go back only once if there are this many.
const ENOUGH_TO_TELL: usize = 8;

/// Puts frames in order. The files are sorted by name, and `frames` are their details. Returns their places in
/// the right order.
///
/// Capture times decide if every frame has one and the camera's counters don't contradict them. Otherwise
/// the first of these does that every frame has: the shutter count, the file number, the name. Names can be
/// changed by anyone, so they only overrule times that can't be right.
pub(crate) fn find(files: &[PathBuf], frames: &[Details]) -> (Vec<usize>, Order) {
    let with_time = frames.iter().filter(|frame| frame.time.is_some()).count();
    let most_have_a_time = with_time * 2 > frames.len();
    let clock_goes_back = |places: &[usize]| {
        clock_steps(frames, places)
            .filter(|step| step.is_lt())
            .count()
    };
    let counters = counters(frames);
    let agree: Vec<_> = counters
        .iter()
        .filter(|(_, places)| clock_goes_back(places) == 0)
        .collect();
    let mut confirmed_by = Vec::new();
    let mut doubts = Vec::new();

    let (from, places) = if with_time == frames.len() && !agree.is_empty() {
        confirmed_by.extend(agree.iter().map(|(source, _)| *source));
        let has = |source| counters.iter().any(|(other, _)| *other == source);
        if has(Source::ShutterCount) && !confirmed_by.contains(&Source::ShutterCount) {
            doubts.push(Doubt::Contradiction);
        }
        // Counters also tell frames in the same second apart.
        (Source::CaptureTime, agree[0].1.clone())
    } else if let Some((source, places)) = counters.first() {
        if most_have_a_time && clock_goes_back(places) == 0 {
            confirmed_by.push(Source::CaptureTime);
        }
        let others = counters[1..].iter().filter(|(_, other)| other == places);
        confirmed_by.extend(others.map(|(source, _)| *source));
        if confirmed_by.is_empty() && clock_goes_back(places) > 1 {
            doubts.push(Doubt::Contradiction);
        }
        if confirmed_by.is_empty() && *source == Source::FileNumbers {
            doubts.push(Doubt::Unconfirmed);
        }
        (*source, places.clone())
    } else {
        let (source, by_name) = by_name(files);
        let by_time = || {
            let mut places = by_name.clone();
            places.sort_by_key(|&place| (frames[place].time.is_none(), frames[place].time));
            places
        };
        if with_time == frames.len() {
            let places = by_time();
            let overlap = overlap(frames, &places);
            // Names go back once if the clock was set back, or if the numbers started again.
            let names_go_back_once =
                frames.len() >= ENOUGH_TO_TELL && clock_goes_back(&by_name) == 1;
            if names_go_back_once {
                doubts.push(Doubt::Contradiction);
            } else if overlap {
                doubts.push(Doubt::Overlap);
            }
            if clock_steps(frames, &places).any(Ordering::is_eq) {
                doubts.push(Doubt::SameTime);
            }
            if names_go_back_once && (overlap || skips_a_day(frames, &places)) {
                (source, by_name)
            } else {
                (Source::CaptureTime, places)
            }
        } else if most_have_a_time {
            doubts.push(Doubt::TimeUnknown);
            let names_agree = clock_goes_back(&by_name) == 0;
            let places = if names_agree { by_name } else { by_time() };
            (Source::CaptureTime, places)
        } else {
            doubts.push(Doubt::Unconfirmed);
            (source, by_name)
        }
    };
    let order = Order {
        from,
        confirmed_by,
        sure: doubts.is_empty(),
        doubts,
    };
    (places, order)
}

/// Which way the clock went from each frame to the next, where both say when they were taken.
fn clock_steps(frames: &[Details], places: &[usize]) -> impl Iterator<Item = Ordering> {
    let time = |place: usize| frames[place].time;
    places
        .windows(2)
        .filter_map(move |pair| Some(time(pair[1])?.compare(time(pair[0])?)))
}

/// Whether a frame starts before the one before it has ended.
fn overlap(frames: &[Details], places: &[usize]) -> bool {
    seconds_between(frames, places).any(|(frame, seconds)| {
        // Without fractions, a time can be a second off.
        frame
            .exposure_seconds
            .is_some_and(|exposure| seconds + 1.0 < exposure)
    })
}

/// Whether there is more than a day between two frames.
fn skips_a_day(frames: &[Details], places: &[usize]) -> bool {
    seconds_between(frames, places).any(|(_, seconds)| seconds > 86_400.0)
}

/// Each frame but the last, and the time from its start to the start of the next one.
fn seconds_between<'a>(
    frames: &'a [Details],
    places: &'a [usize],
) -> impl Iterator<Item = (&'a Details, f64)> {
    places.windows(2).filter_map(|pair| {
        let (frame, next) = (&frames[pair[0]], &frames[pair[1]]);
        Some((frame, next.time?.seconds_after(frame.time?)))
    })
}

/// The orders in which the camera counted the frames, for each counter that gave every frame a number of its
/// own.
fn counters(frames: &[Details]) -> Vec<(Source, Vec<usize>)> {
    let shutter_counts = frames.iter().map(|frame| Some((0, frame.shutter_count?)));
    let file_numbers = frames.iter().map(|frame| {
        let (folder, file) = frame.file_number?;
        Some((folder, file.into()))
    });
    let by_shutter_count = sorted(shutter_counts).map(|sorted| places(&sorted));
    let by_file_number = sorted(file_numbers).map(|sorted| from_the_first_file(&sorted));
    [
        (Source::ShutterCount, by_shutter_count),
        (Source::FileNumbers, by_file_number),
    ]
    .into_iter()
    .filter_map(|(source, places)| Some((source, places?)))
    .collect()
}

/// The order that the names give, and whether it comes from the camera's own numbers in them.
fn by_name(files: &[PathBuf]) -> (Source, Vec<usize>) {
    let numbers = numbers_in_names(files).map(|number| Some((0, number?.into())));
    match sorted(numbers) {
        Some(sorted) => (Source::FileNumbers, from_the_first_file(&sorted)),
        None => (Source::FileNames, (0..files.len()).collect()),
    }
}

/// The number of a folder and that of a file in it, and the frame's place. Shutter counts and the numbers in
/// names go on from folder to folder, so for them the folder is always 0.
type Numbered = ((u16, u32), usize);

/// Sorts frames by their numbers. `None` unless every frame has one of its own.
fn sorted(numbers: impl Iterator<Item = Option<(u16, u32)>>) -> Option<Vec<Numbered>> {
    let with_place = |(place, number): (usize, Option<_>)| Some((number?, place));
    let mut numbers = numbers
        .enumerate()
        .map(with_place)
        .collect::<Option<Vec<_>>>()?;
    numbers.sort();
    let each_has_its_own = numbers.windows(2).all(|pair| pair[0].0 != pair[1].0);
    each_has_its_own.then_some(numbers)
}

fn places(sorted: &[Numbered]) -> Vec<usize> {
    sorted.iter().map(|&(_, place)| place).collect()
}

/// After 9999 a camera starts again at 1, in a new folder. If all files seem to be in the same one, the
/// longest stretch without any numbers is where it hasn't been yet, so the first file is the one after it.
fn from_the_first_file(sorted: &[Numbered]) -> Vec<usize> {
    let mut places = places(sorted);
    let (Some(&((folder, first), _)), Some(&((last_folder, last), _))) =
        (sorted.first(), sorted.last())
    else {
        return places;
    };
    if folder == last_folder {
        let (mut start, mut longest) = (0, first + 9999 - last);
        for (place, pair) in sorted.windows(2).enumerate() {
            let stretch = pair[1].0.1 - pair[0].0.1;
            if stretch > longest {
                (start, longest) = (place + 1, stretch);
            }
        }
        places.rotate_left(start);
    }
    places
}
