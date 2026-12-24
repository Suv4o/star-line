//! Puts the frames of one camera in the order they were taken.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::details::{Details, Time};
use crate::names::{numbers_in_names, pattern};
use crate::steps::{DAY, YEAR};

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
    /// Nothing else says the same as what the order comes from.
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

/// What puts frames in order, and the frames it knows, in that order.
type Ordered = (Source, Vec<usize>);

/// Puts frames in order. The files are sorted by name, and `frames` are their details. Returns their places in
/// the right order.
///
/// Capture times decide if every frame has one and the camera's counters don't contradict them. Otherwise
/// the first of these does that most frames have: the shutter count, the file number, the capture time. Names
/// can be changed by anyone, so they only overrule times that can't be right.
///
/// The order is only certain if something else says the same: a clock may have been changed during the night.
/// What only a few frames say can't confirm it, but it can contradict it.
pub(crate) fn find(files: &[PathBuf], frames: &[Details]) -> (Vec<usize>, Order) {
    let mut by_time: Vec<_> = (0..frames.len()).collect();
    by_time.retain(|&place| frames[place].time.is_some());
    by_time.sort_by_key(|&place| frames[place].time);
    let names = Names::read(files);
    let is_common = |(_, places): &Ordered| is_most(places, frames);
    let (counters, rare): (Vec<_>, Vec<_>) = counters(frames).into_iter().partition(is_common);

    let (places, mut order) = if counters.is_empty() {
        by_time_and_names(frames, by_time, names)
    } else {
        by_counters(frames, &counters, &by_time, &names)
    };
    if !rare.iter().all(|(_, other)| is_same_order(&places, other)) {
        let others = [Doubt::Unconfirmed, Doubt::Contradiction];
        order.doubts.retain(|doubt| !others.contains(doubt));
        order.doubts.push(Doubt::Contradiction);
        order.sure = false;
    }
    (places, order)
}

/// The order by the camera's counters, and by capture time if they agree with it. Those that more frames have
/// come first.
fn by_counters(
    frames: &[Details],
    counters: &[Ordered],
    by_time: &[usize],
    names: &Names,
) -> (Vec<usize>, Order) {
    let all_have_a_time = by_time.len() == frames.len();
    let agrees = |(_, known): &&Ordered| all_have_a_time && clock_goes_back(frames, known) == 0;
    let (counter, known) = counters.iter().find(agrees).unwrap_or(&counters[0]);
    let mut doubts = Vec::new();
    let mut places = known.clone();
    if known.len() < frames.len() {
        let names_agree = names.are_alike() && is_same_order(known, &names.places);
        if names_agree {
            places.clone_from(&names.places);
        } else {
            add_by_time(frames, &mut places, by_time);
            add_at_the_end(&mut places, &names.places);
        }
        if !names_agree || clock_goes_back(frames, &places) > 0 {
            doubts.push(Doubt::Incomplete);
        }
        let is_guess = |pair: &[usize]| {
            is_same_time(frames, pair) && !pair.iter().all(|place| known.contains(place))
        };
        if places.windows(2).any(is_guess) {
            doubts.push(Doubt::SameTime);
        }
    }

    let goes_back = clock_goes_back(frames, &places);
    let times_agree = goes_back == 0 && is_most(by_time, frames);
    let from = if times_agree && all_have_a_time {
        Source::CaptureTime
    } else {
        *counter
    };
    let agree = counters
        .iter()
        .filter(|(_, other)| is_same_order(&places, other));
    let times = times_agree.then_some(Source::CaptureTime);
    let confirmed_by = times.into_iter().chain(agree.map(|(source, _)| *source));
    let confirmed_by: Vec<_> = confirmed_by.filter(|source| *source != from).collect();

    let count_contradicts = counters
        .iter()
        .any(|(source, count)| *source == Source::ShutterCount && !is_same_order(&places, count));
    let is_alone = confirmed_by.is_empty();
    let others_contradict = counters.len() > 1 || goes_back > most_clock_changes(frames.len());
    if count_contradicts || (is_alone && others_contradict) || has_two_counts(frames, &places) {
        doubts.push(Doubt::Contradiction);
    }
    if is_alone && from == Source::FileNumbers {
        doubts.push(Doubt::Unconfirmed);
    }
    (places, Order::new(from, confirmed_by, doubts))
}

/// The order by capture time or by name, because there are no counters.
fn by_time_and_names(frames: &[Details], by_time: Vec<usize>, names: Names) -> (Vec<usize>, Order) {
    if !is_most(&by_time, frames) {
        let doubts = vec![Doubt::Unconfirmed];
        return (names.places, Order::new(names.source, Vec::new(), doubts));
    }
    let goes_back = clock_goes_back(frames, &names.places);
    let most_changes = match names.source {
        // Nobody mixes up a camera's own names without changing them.
        Source::FileNumbers => MOST_CLOCK_CHANGES,
        _ if names.are_alike() => most_clock_changes(frames.len()),
        // "Evening 1" and "dawn 1" don't say which was first.
        _ => 0,
    };
    let names_agree = names.agree_with_times(frames, &by_time);
    // Then the clock was set back, or the names started again.
    let names_contradict = (1..=most_changes).contains(&goes_back);
    let overlap = overlap(frames, &by_time);
    let longest = longest_step(frames, &by_time);
    if names_contradict && (overlap || longest > YEAR) {
        let doubts = vec![Doubt::Contradiction];
        return (names.places, Order::new(names.source, Vec::new(), doubts));
    }

    let mut doubts = Vec::new();
    if names_contradict {
        doubts.push(Doubt::Contradiction);
    } else if overlap {
        doubts.push(Doubt::Overlap);
    } else if longest > DAY && !names_agree {
        doubts.push(Doubt::TooFarApart);
    }
    if by_time.windows(2).any(|pair| is_same_time(frames, pair)) {
        doubts.push(Doubt::SameTime);
    }
    let mut places = by_time;
    if places.len() < frames.len() {
        doubts.push(Doubt::Incomplete);
        if goes_back == 0 {
            places = names.places;
        } else {
            add_at_the_end(&mut places, &names.places);
        }
    }
    if !names_agree && doubts.is_empty() {
        doubts.push(Doubt::Unconfirmed);
    }
    let confirmed_by = names_agree.then_some(names.source).into_iter().collect();
    (
        places,
        Order::new(Source::CaptureTime, confirmed_by, doubts),
    )
}

impl Order {
    fn new(from: Source, confirmed_by: Vec<Source>, doubts: Vec<Doubt>) -> Self {
        Self {
            from,
            confirmed_by,
            sure: doubts.is_empty(),
            doubts,
        }
    }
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
    let with_time = with_time(frames, places);
    let pairs = with_time.windows(2);
    pairs
        .filter(|pair| pair[1].1.compare(pair[0].1).is_lt())
        .count()
}

fn with_time(frames: &[Details], places: &[usize]) -> Vec<(usize, Time)> {
    let with_time = |&place: &usize| Some((place, frames[place].time?));
    places.iter().filter_map(with_time).collect()
}

/// Whether the numbers jump further than one camera can count, so that there were two side by side or one after
/// the other. When a clock is set, the numbers just go on.
fn has_two_counts(frames: &[Details], places: &[usize]) -> bool {
    const TEST_SHOTS: f64 = 100.0; // more than anybody takes to check a clock
    const MOST_IN_A_SECOND: f64 = 1.0; // for longer than a few seconds
    let too_far = |numbers: Option<(u32, u32)>, seconds: f64| {
        let further = numbers.map(|(before, after)| f64::from(after.abs_diff(before)));
        further > Some(TEST_SHOTS + MOST_IN_A_SECOND * seconds)
    };
    let jumps = |[before, after]: [usize; 2]| {
        let (before, after) = (&frames[before], &frames[after]);
        let seconds = before.time.zip(after.time);
        let seconds = seconds.map_or(0.0, |(before, after)| after.seconds_after(before));
        let files = before.file_number.zip(after.file_number);
        // After another memory card, files can go on at any number.
        let files = files.filter(|_| seconds < 0.0);
        let files = files.map(|((_, before), (_, after))| (before.into(), after.into()));
        too_far(
            before.shutter_count.zip(after.shutter_count),
            seconds.max(0.0),
        ) || too_far(files, 0.0)
    };
    with_time(frames, places)
        .windows(2)
        .any(|pair| jumps([pair[0].0, pair[1].0]))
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

fn add_at_the_end(places: &mut Vec<usize>, all: &[usize]) {
    let missing = all.iter().filter(|place| !places.contains(place));
    let missing: Vec<_> = missing.copied().collect();
    places.extend(missing);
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

/// The longest time between two frames, in seconds.
fn longest_step(frames: &[Details], places: &[usize]) -> f64 {
    let seconds = seconds_between(frames, places).map(|(_, seconds)| seconds);
    seconds.fold(0.0, f64::max)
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

/// The orders in which the camera counted the frames, for each counter that gave every frame that has it a number
/// of its own. The one that the most frames have comes first.
fn counters(frames: &[Details]) -> Vec<Ordered> {
    let shutter_counts = frames.iter().map(|frame| Some((0, frame.shutter_count?)));
    let file_numbers = frames.iter().map(|frame| {
        let (folder, file) = frame.file_number?;
        Some((folder, file.into()))
    });
    let by_shutter_count = sorted(shutter_counts).map(|sorted| places(&sorted));
    let by_file_number = sorted(file_numbers).map(|sorted| from_the_first_file(&sorted));
    let mut counters: Vec<_> = [
        (Source::ShutterCount, by_shutter_count),
        (Source::FileNumbers, by_file_number),
    ]
    .into_iter()
    .filter_map(|(source, places)| Some((source, places?)))
    .collect();
    counters.sort_by_key(|(_, places)| Reverse(places.len()));
    counters
}

/// What the names of the files say about the order.
struct Names {
    /// Whether it comes from the camera's own numbers in them.
    source: Source,
    places: Vec<usize>,
    /// The same for each group of names that only differ in their numbers.
    groups: Vec<Vec<usize>>,
}

impl Names {
    fn read(files: &[PathBuf]) -> Self {
        let numbers = numbers_in_names(files).map(|number| Some((0, number?.into())));
        let (source, places) = match sorted(numbers) {
            Some(sorted) if sorted.len() == files.len() => {
                (Source::FileNumbers, from_the_first_file(&sorted))
            }
            _ => (Source::FileNames, (0..files.len()).collect()),
        };
        let mut groups = HashMap::<_, Vec<_>>::new();
        for &place in &places {
            groups
                .entry(pattern(&files[place]))
                .or_default()
                .push(place);
        }
        Self {
            source,
            places,
            groups: groups.into_values().collect(),
        }
    }

    fn are_alike(&self) -> bool {
        self.groups.len() == 1
    }

    /// Whether they confirm the order by time. A few names of another kind don't matter if they don't contradict
    /// it and are between the others. Only the clock says that a photo is before or after all the others.
    fn agree_with_times(&self, frames: &[Details], by_time: &[usize]) -> bool {
        let mut ends = by_time.first().into_iter().chain(by_time.last());
        let confirms =
            |group: &Vec<usize>| is_most(group, frames) && ends.all(|end| group.contains(end));
        let goes_back = |group: &Vec<usize>| clock_goes_back(frames, group) > 0;
        !self.groups.iter().any(goes_back) && self.groups.iter().any(confirms)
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
