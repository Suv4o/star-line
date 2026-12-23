//! Puts the frames of one camera in the order they were taken.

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
    /// The capture times, the camera's counters and the names of the files contradict each other, and it isn't
    /// clear which of them are right.
    Contradiction,
    /// Some frames lack what the others were put in order by. They are where something else puts them, such as
    /// their names. If nothing does, they are at the end.
    Incomplete,
    /// Some frames have the same capture time, and only their names tell them apart.
    SameTime,
    /// Some frames start while the one before them is still being exposed, which one camera can't do.
    Overlap,
    /// More than a day passes between two frames, as if the clock had been changed, and there is nothing to
    /// check that against.
    TooFarApart,
}

/// What puts the frames in order, and the frames it knows, in that order.
type Ordered = (Source, Vec<usize>);

/// Puts frames in order. The files are sorted by name, and `frames` are their details. Returns their places in
/// the right order.
///
/// Capture times decide if every frame has one and the camera's counters don't contradict them. Otherwise
/// the first of these does that most frames have: the shutter count, the file number, the capture time. Names
/// can be changed by anyone, so they only overrule times that can't be right.
pub(crate) fn find(files: &[PathBuf], frames: &[Details]) -> (Vec<usize>, Order) {
    let mut by_time: Vec<_> = (0..frames.len()).collect();
    by_time.retain(|&place| frames[place].time.is_some());
    by_time.sort_by_key(|&place| frames[place].time);
    let by_name = by_name(files);
    let counters = counters(frames);
    let agree = |(_, places): &&Ordered| clock_goes_back(frames, places) == 0;
    let agree: Vec<_> = counters.iter().filter(agree).collect();

    let (places, from, confirmed_by, doubts) = if counters.is_empty() {
        by_time_and_names(frames, by_time, by_name)
    } else if by_time.len() < frames.len() || agree.is_empty() {
        by_counter(frames, &counters, &by_time, &by_name.1)
    } else {
        // Counters also tell frames in the same second apart.
        let mut places = agree[0].1.clone();
        add_by_time(frames, &mut places, &by_time);
        let mut doubts = Vec::new();
        if counters[0].0 == Source::ShutterCount && agree[0].0 != Source::ShutterCount {
            doubts.push(Doubt::Contradiction);
        }
        let known = &agree[0].1;
        let is_guess = |pair: &[usize]| {
            is_same_time(frames, pair) && !pair.iter().all(|place| known.contains(place))
        };
        if known.len() < frames.len() && places.windows(2).any(is_guess) {
            doubts.push(Doubt::SameTime);
        }
        let confirmed_by = agree.iter().map(|(source, _)| *source).collect();
        (places, Source::CaptureTime, confirmed_by, doubts)
    };
    let order = Order {
        from,
        confirmed_by,
        sure: doubts.is_empty(),
        doubts,
    };
    (places, order)
}

/// The order, what it comes from, what confirms it, and the doubts.
type Found = (Vec<usize>, Source, Vec<Source>, Vec<Doubt>);

/// The order by the camera's first counter, because times are missing or contradict it.
fn by_counter(
    frames: &[Details],
    counters: &[Ordered],
    by_time: &[usize],
    by_name: &[usize],
) -> Found {
    let (from, places) = &counters[0];
    let goes_back = clock_goes_back(frames, places);
    let mut confirmed_by = Vec::new();
    if goes_back == 0 && is_most(by_time, frames) {
        confirmed_by.push(Source::CaptureTime);
    }
    let agree = |(_, other): &&Ordered| is_same_order(places, other);
    let agree = counters[1..].iter().filter(agree);
    confirmed_by.extend(agree.map(|(source, _)| *source));

    let mut doubts = Vec::new();
    let is_contradicted = counters.len() > 1 || goes_back > most_clock_changes(frames.len());
    if (confirmed_by.is_empty() && is_contradicted) || has_two_counts(frames, places) {
        doubts.push(Doubt::Contradiction);
    }
    if confirmed_by.is_empty() && *from == Source::FileNumbers {
        doubts.push(Doubt::Unconfirmed);
    }

    let mut places = places.clone();
    if places.len() < frames.len() {
        doubts.push(Doubt::Incomplete);
        add_by_time(frames, &mut places, by_time);
        add_by_name(&mut places, by_name);
    }
    (places, *from, confirmed_by, doubts)
}

/// The order by capture time or by name, because there are no counters.
fn by_time_and_names(frames: &[Details], by_time: Vec<usize>, by_name: Ordered) -> Found {
    let (names, by_name) = by_name;
    if !is_most(&by_time, frames) {
        return (by_name, names, Vec::new(), vec![Doubt::Unconfirmed]);
    }
    let goes_back = clock_goes_back(frames, &by_name);
    // Nobody mixes up a camera's own names without changing them.
    let most_changes = match names {
        Source::FileNumbers => MOST_CLOCK_CHANGES,
        _ => most_clock_changes(frames.len()),
    };
    // Then the clock was set back, or the names started again.
    let names_contradict = (1..=most_changes).contains(&goes_back);
    let overlap = overlap(frames, &by_time);
    let skips_a_day = skips_a_day(frames, &by_time);
    if names_contradict && (overlap || skips_a_day) {
        return (by_name, names, Vec::new(), vec![Doubt::Contradiction]);
    }

    let mut doubts = Vec::new();
    if names_contradict {
        doubts.push(Doubt::Contradiction);
    } else if overlap {
        doubts.push(Doubt::Overlap);
    } else if skips_a_day && goes_back > 0 {
        doubts.push(Doubt::TooFarApart);
    }
    if by_time.windows(2).any(|pair| is_same_time(frames, pair)) {
        doubts.push(Doubt::SameTime);
    }
    let mut places = by_time;
    if places.len() < frames.len() {
        doubts.push(Doubt::Incomplete);
        add_by_name(&mut places, &by_name);
    }
    let confirmed_by = if goes_back == 0 {
        vec![names]
    } else {
        Vec::new()
    };
    (places, Source::CaptureTime, confirmed_by, doubts)
}

/// A clock is set now and then, but not all the time.
const MOST_CLOCK_CHANGES: usize = 3;

/// How often the clock can have been changed in so many frames. If names or numbers have nothing to do with the
/// times, the clock seems to go back far more often than once in eight frames.
fn most_clock_changes(frames: usize) -> usize {
    (frames / 8).min(MOST_CLOCK_CHANGES)
}

fn is_most(places: &[usize], frames: &[Details]) -> bool {
    places.len() * 2 > frames.len()
}

/// How often the clock goes back in this order. Frames without a time are passed over.
fn clock_goes_back(frames: &[Details], places: &[usize]) -> usize {
    clock_set_back(frames, places).len()
}

/// The frames before and after each place where the clock goes back.
fn clock_set_back(frames: &[Details], places: &[usize]) -> Vec<[usize; 2]> {
    let with_time = |&place: &usize| Some((place, frames[place].time?));
    let with_time: Vec<_> = places.iter().filter_map(with_time).collect();
    let pairs = with_time.windows(2);
    pairs
        .filter(|pair| pair[1].1.compare(pair[0].1).is_lt())
        .map(|pair| [pair[0].0, pair[1].0])
        .collect()
}

/// Whether the shutter count jumps where the clock goes back. When a clock is set, the count just goes on, so
/// these are two cameras that ran side by side.
fn has_two_counts(frames: &[Details], places: &[usize]) -> bool {
    const TEST_SHOTS: u32 = 100; // more than anybody takes to check a clock
    clock_set_back(frames, places).into_iter().any(|pair| {
        let [before, after] = pair.map(|place| frames[place].shutter_count);
        let counts = before.zip(after);
        counts.is_some_and(|(before, after)| after.abs_diff(before) > TEST_SHOTS)
    })
}

fn is_same_time(frames: &[Details], pair: &[usize]) -> bool {
    let times = frames[pair[0]].time.zip(frames[pair[1]].time);
    times.is_some_and(|(first, second)| first.compare(second).is_eq())
}

/// Whether the frames that are in both come in the same order.
fn is_same_order(places: &[usize], others: &[usize]) -> bool {
    let in_places = others.iter().filter(|place| places.contains(place));
    let in_others = places.iter().filter(|place| others.contains(place));
    in_places.eq(in_others)
}

/// Adds the frames that are missing in an order, each next to the one that was taken closest to it.
fn add_by_time(frames: &[Details], places: &mut Vec<usize>, by_time: &[usize]) {
    for (at, &place) in by_time.iter().enumerate() {
        if places.contains(&place) {
            continue;
        }
        let find = |other: &usize| places.iter().position(|place| place == other);
        // All that come before it by time are there already.
        let before = at.checked_sub(1).and_then(|at| find(&by_time[at]));
        let after = by_time[at + 1..].iter().find_map(find);
        let seconds_to = |other: usize| {
            let times = frames[place].time.zip(frames[places[other]].time);
            times.map_or(f64::INFINITY, |(own, others)| {
                own.seconds_after(others).abs()
            })
        };
        let to = match (before, after) {
            (Some(before), Some(after)) if seconds_to(after) < seconds_to(before) => after,
            (None, Some(after)) => after,
            (Some(before), _) => before + 1,
            (None, None) => places.len(),
        };
        places.insert(to, place);
    }
}

/// Adds the frames that are missing in an order: where their names put them if all names are in this order, and
/// otherwise at the end.
fn add_by_name(places: &mut Vec<usize>, by_name: &[usize]) {
    if is_same_order(places, by_name) {
        *places = by_name.to_vec();
    } else {
        let missing = by_name.iter().filter(|place| !places.contains(place));
        let missing: Vec<_> = missing.copied().collect();
        places.extend(missing);
    }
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

/// The orders in which the camera counted the frames, for each counter that most frames have and that gave each
/// of them a number of its own.
fn counters(frames: &[Details]) -> Vec<Ordered> {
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
    .filter(|(_, places)| is_most(places, frames))
    .collect()
}

/// The order that the names give, and whether it comes from the camera's own numbers in them.
fn by_name(files: &[PathBuf]) -> Ordered {
    let numbers = numbers_in_names(files).map(|number| Some((0, number?.into())));
    match sorted(numbers) {
        Some(sorted) if sorted.len() == files.len() => {
            (Source::FileNumbers, from_the_first_file(&sorted))
        }
        _ => (Source::FileNames, (0..files.len()).collect()),
    }
}

/// The number of a folder and that of a file in it, and the frame's place. Shutter counts and the numbers in
/// names go on from folder to folder, so for them the folder is always 0.
type Numbered = ((u16, u32), usize);

/// Sorts the frames that have a number. `None` if two have the same.
fn sorted(numbers: impl Iterator<Item = Option<(u16, u32)>>) -> Option<Vec<Numbered>> {
    let with_place = |(place, number): (usize, Option<_>)| Some((number?, place));
    let mut numbers: Vec<_> = numbers.enumerate().filter_map(with_place).collect();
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
