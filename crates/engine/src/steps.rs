//! Looks at the steps from each frame to the next: where the camera paused, where frames are missing, and where
//! its clock was changed.

use serde::Serialize;

use crate::details::Details;
use crate::sky_model::median;

/// A place where the next frame didn't follow after the usual time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Break {
    /// The file names of the frames before and after it.
    pub between: [String; 2],
    /// From the start of one of them to the start of the other. `None` if the times don't tell.
    pub seconds: Option<f64>,
    /// How many frames the camera took in between that aren't there. `None` without a shutter count: then
    /// frames may be missing or not.
    pub missing_frames: Option<u32>,
    /// How much longer it took than the usual time for this many frames, or 0 if it was about as long.
    /// `None` if the times or the shutter count don't tell.
    pub pause_seconds: Option<f64>,
}

/// A place where the camera's clock was changed, because somebody set it or because it lost its time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClockChange {
    /// The file names of the frames before and after it.
    pub between: [String; 2],
    /// About how far it was moved, less than zero if it was set back.
    pub seconds: f64,
}

/// What is known about each step from a frame to the next.
pub(crate) struct Steps {
    /// One fewer than there are frames.
    pub each: Vec<Step>,
    /// The usual time between two exposures.
    pub dead_seconds: f64,
    pub moments: Moments,
}

/// The step from one frame to the next.
pub(crate) struct Step {
    /// How long it takes if the camera goes straight on.
    pub usual_seconds: f64,
    /// How much longer it took, without the time for missing frames. `None` if nobody knows how long it was.
    pub pause_seconds: Option<f64>,
    /// Whether it is about as long as the interval of a timer.
    pub is_by_timer: bool,
    /// Whether a few frames would have fitted into it exactly, and nobody knows whether the camera took them.
    pub may_miss_frames: bool,
    /// `None` if the camera went straight on.
    pub break_here: Option<Break>,
    pub clock_change: Option<ClockChange>,
}

/// When the frames were taken, by the middle of their exposures.
pub(crate) struct Moments {
    /// The seconds from the first frame's middle to each one's.
    pub seconds: Vec<f64>,
    /// How each of them is known.
    pub known: Vec<Known>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Known {
    /// From the camera's clock. Two times go together if they have the same clock number, which goes up when
    /// somebody changes the clock. If the time since the frame before isn't as long as usual, the camera paused,
    /// or somebody changed the clock without leaving another trace. Without fractions, a time is up to a second
    /// too early.
    ByClock {
        clock: usize,
        is_as_usual: bool,
        has_fractions: bool,
    },
    /// The photo doesn't say, so the usual time after the frame before it is assumed.
    No,
}

/// What two frames in a row say about the step between them.
struct Said<'a> {
    between: [&'a String; 2],
    /// From the start of one exposure to the start of the next, as the clock shows it.
    seconds: Option<f64>,
    missing_frames: Option<u32>,
    /// How long the first was exposed.
    exposure_seconds: f64,
}

/// Times in whole seconds make a step look up to a second longer or shorter than it was, and cameras need a little longer
/// now and then.
const TIMER_ROUNDING: f64 = 1.1;

pub(crate) const DAY: f64 = 86_400.0;
pub(crate) const YEAR: f64 = 365.0 * DAY;

/// Finds the breaks, where the clock was changed, and when each frame was taken. The frames are in the order
/// they were taken, and there is at least one.
pub(crate) fn find(names: &[String], frames: &[&Details]) -> Steps {
    let steps = said(names, frames);
    let by_timer = by_timer(&steps);
    let usual_dead_time = usual_dead_time(&steps, &by_timer);
    let mut each = Vec::with_capacity(steps.len());
    let mut moments = Moments::starting_with(frames[0]);
    let mut set_back = None::<f64>; // by how many seconds
    for (place, step) in steps.iter().enumerate() {
        let between = || step.between.map(String::clone);
        let photos_taken = f64::from(step.missing_frames.unwrap_or(0)) + 1.0;
        let usual_seconds = step.exposure_seconds + usual_dead_time;
        let usual = photos_taken * usual_seconds;
        let mut clock_change = None;
        let mut seconds = step.seconds;
        if let Some(change) = seconds.map(|shown| shown - usual) {
            let was_set_back = seconds < Some(0.0);
            let is_put_right = set_back.is_some_and(|back| (change - back).abs() < 0.1 * back);
            // Somebody may take a photo and the next one days later, but not years later. A camera that was
            // used in between shows it by its shutter count.
            let is_set_forward = change > YEAR && step.missing_frames.unwrap_or(0) == 0;
            if was_set_back || is_put_right || is_set_forward {
                set_back = was_set_back.then_some(-change);
                clock_change = Some(ClockChange {
                    between: between(),
                    seconds: change,
                });
                seconds = None; // nobody knows how long it really was
            }
        }
        moments.add(&frames[..=place + 1], clock_change.is_some(), usual);
        // A timer can't set off the camera before the exposure has ended.
        let usual_seconds =
            by_timer[place].map_or(usual_seconds, |interval| interval.max(usual_seconds));
        let usual = photos_taken * usual_seconds;
        let pause = seconds.map(|seconds| {
            let pause = seconds - usual;
            if pause > tolerance(usual) { pause } else { 0.0 }
        });
        let is_break = step.missing_frames > Some(0) || pause > Some(0.0);
        let may_miss_frames = step.missing_frames.is_none()
            && pause.is_some_and(|pause| fits_a_few_frames(pause, usual_seconds));
        each.push(Step {
            usual_seconds,
            pause_seconds: pause,
            is_by_timer: by_timer[place].is_some(),
            may_miss_frames,
            break_here: is_break.then(|| Break {
                between: between(),
                seconds,
                missing_frames: step.missing_frames,
                pause_seconds: step.missing_frames.and(pause),
            }),
            clock_change,
        });
    }
    Steps {
        each,
        dead_seconds: usual_dead_time,
        moments,
    }
}

impl Moments {
    /// The moments of only some of the frames. `frames` are their places, in order, and there is at least one.
    pub fn of(&self, frames: &[usize]) -> Self {
        let mut of_some = Self {
            seconds: Vec::with_capacity(frames.len()),
            known: Vec::with_capacity(frames.len()),
        };
        let mut clocks = Vec::new(); // the numbers of those that are left
        for (number, &frame) in frames.iter().enumerate() {
            (of_some.seconds).push(self.seconds[frame] - self.seconds[frames[0]]);
            // The steps that led here from the frame before it, over those in between.
            let steps = number.checked_sub(1).map(|before| frames[before] + 1);
            let steps = &self.known[steps.unwrap_or(frame + 1)..=frame];
            of_some.known.push(match self.known[frame] {
                Known::ByClock {
                    clock,
                    has_fractions,
                    ..
                } => {
                    let known = clocks.iter().position(|&other| other == clock);
                    let is_as_usual = !steps.iter().any(|step| step.is_after_unusual_step());
                    Known::ByClock {
                        clock: known.unwrap_or(clocks.len()),
                        is_as_usual,
                        has_fractions,
                    }
                }
                Known::No => Known::No,
            });
            if let Some(clock) = self.known[frame].clock()
                && !clocks.contains(&clock)
            {
                clocks.push(clock);
            }
        }
        of_some
    }

    fn starting_with(first: &Details) -> Self {
        Self {
            seconds: vec![0.0],
            known: vec![Known::of(first, 0, true)],
        }
    }

    /// Adds the last of `frames`, which has all of them up to there. `usual` is the usual time from the start of
    /// the one before it to its start.
    fn add(&mut self, frames: &[&Details], is_changed: bool, usual: f64) {
        /// Times in whole seconds make a step look up to a second longer or shorter than it was.
        const ROUNDING: f64 = 1.5;
        let half = |frame: &Details| frame.exposure_seconds.unwrap_or(0.0) / 2.0;
        let this = frames[frames.len() - 1];
        // The last one before it that says when it was taken.
        let other = (self.known.iter().enumerate().rev())
            .find_map(|(place, known)| known.clock().map(|clock| (place, clock)));
        let clock = other.map_or(0, |(_, clock)| clock);
        let after_other = other.filter(|_| !is_changed).and_then(|(place, _)| {
            let passed = this.time?.seconds_after(frames[place].time?);
            let passed = passed + half(this) - half(frames[place]);
            (passed >= 0.0).then(|| self.seconds[place] + passed)
        });
        let before = self.seconds.len() - 1;
        let usual = self.seconds[before] + usual.max(1.0) + half(this) - half(frames[before]);
        let is_as_usual = after_other.is_some_and(|seconds| (seconds - usual).abs() < ROUNDING);
        (self.seconds).push(after_other.unwrap_or(usual));
        let is_new_clock = other.is_some() && this.time.is_some() && after_other.is_none();
        let clock = clock + usize::from(is_new_clock);
        self.known.push(Known::of(this, clock, is_as_usual));
    }
}

impl Known {
    fn of(frame: &Details, clock: usize, is_as_usual: bool) -> Self {
        frame.time.map_or(Self::No, |time| Self::ByClock {
            clock,
            is_as_usual,
            has_fractions: time.nanoseconds.is_some(),
        })
    }

    pub fn is_after_unusual_step(self) -> bool {
        match self {
            Self::ByClock { is_as_usual, .. } => !is_as_usual,
            Self::No => false,
        }
    }

    pub fn is_in_whole_seconds(self) -> bool {
        match self {
            Self::ByClock { has_fractions, .. } => !has_fractions,
            Self::No => false,
        }
    }

    pub fn clock(self) -> Option<usize> {
        match self {
            Self::ByClock { clock, .. } => Some(clock),
            Self::No => None,
        }
    }
}

fn said<'a>(names: &'a [String], frames: &[&Details]) -> Vec<Said<'a>> {
    // If some don't say how long they were exposed, none of them count. Then exposures and the time
    // between them can't be told apart, and don't have to be.
    let exposures: Option<Vec<_>> = frames.iter().map(|frame| frame.exposure_seconds).collect();
    let exposures = exposures.unwrap_or_else(|| vec![0.0; frames.len()]);
    let step = |place: usize| {
        let (first, second) = (frames[place], frames[place + 1]);
        Said {
            between: [&names[place], &names[place + 1]],
            seconds: first
                .time
                .and_then(|time| Some(second.time?.seconds_after(time))),
            missing_frames: missing_frames(first, second),
            exposure_seconds: exposures[place],
        }
    };
    (0..frames.len().saturating_sub(1)).map(step).collect()
}

/// How many photos the camera took between two frames, without those that were deleted in the camera: their file
/// number goes to the next photo, so there is no file to look for.
fn missing_frames(first: &Details, second: &Details) -> Option<u32> {
    let photos = second.shutter_count?.checked_sub(first.shutter_count?)?;
    let files = first.file_number.zip(second.file_number);
    let files = files.map(|((_, first), (_, second))| {
        // After 9999 comes 1.
        (u32::from(second) + 9999 - u32::from(first)) % 9999
    });
    let files = files.filter(|&files| files > 0).unwrap_or(photos);
    photos.min(files).checked_sub(1)
}

/// How far off a step may be: cameras round the times they write, and need a little longer now and then.
fn tolerance(seconds: f64) -> f64 {
    (0.05 * seconds).max(1.0)
}

/// Whether some frames, of `usual_seconds` each, take as long as a pause.
fn fits_a_few_frames(pause: f64, usual_seconds: f64) -> bool {
    /// The photographer deletes a few that a plane or a torch has spoiled. Any longer pause fits some number of frames.
    const MOST: f64 = 5.0;
    let frames = (pause / usual_seconds).round();
    (1.0..=MOST).contains(&frames)
        && (pause - frames * usual_seconds).abs() < tolerance(usual_seconds)
}

/// For each step, the interval of the timer that set off the camera, if one did. The steps are about as long then,
/// however long the exposures are. As it gets dark, those become longer and the time between them shorter.
fn by_timer(steps: &[Said]) -> Vec<Option<f64>> {
    /// Fewer steps can be about as long as each other by chance.
    const FEWEST: usize = 5;
    /// So many seconds may a step differ from the others around it. An app in a phone is that inexact, and an interval
    /// that is set longer and longer changes about as much in a few steps.
    const OFF: f64 = 5.0;
    /// And no more than this share of it, or photos that are quickly taken one after the other would look like it.
    const SHARE: f64 = 0.25;
    /// If all others differ by less than this, the timer is exact. The odd one is a pause then.
    const EXACT: f64 = 0.2;

    let each: Vec<_> = (steps.iter())
        .map(|step| Some(step.seconds? / (f64::from(step.missing_frames.unwrap_or(0)) + 1.0)))
        .collect();
    // The interval of each few steps in a row, if they are about as long as each other.
    let intervals: Vec<_> = (each.windows(FEWEST))
        .map(|some| {
            let some: Vec<_> = some.iter().copied().collect::<Option<_>>()?;
            let interval = median(some.iter().copied())?;
            let mut off: Vec<_> = some.iter().map(|step| (step - interval).abs()).collect();
            off.sort_by(f64::total_cmp);
            let (next, most) = (off[FEWEST - 2], off[FEWEST - 1]);
            let is_inexact = next > EXACT && most <= OFF.min(SHARE * interval);
            (most <= TIMER_ROUNDING || is_inexact).then_some(interval)
        })
        .collect();
    let most_of_the_night = usual(each.iter().copied().flatten().collect());
    let interval = |(place, step): (usize, &Option<f64>)| {
        let off = |interval: f64| step.map_or(f64::INFINITY, |step| (step - interval).abs());
        let around = (intervals.iter().take(place + 1)).skip((place + 1).saturating_sub(FEWEST));
        // Some photographers stop the timer every few frames to change the settings. A step that is as long as most of
        // the night's isn't a pause either.
        let as_most = most_of_the_night.filter(|&interval| off(interval) <= TIMER_ROUNDING);
        // An interval that grows is a little different around each step.
        let all = around.copied().flatten().chain(as_most);
        all.min_by(|&a, &b| off(a).total_cmp(&off(b)))
    };
    each.iter().enumerate().map(interval).collect()
}

/// The time between two exposures that is usual in this sequence: the one in the middle.
fn usual_dead_time(steps: &[Said], by_timer: &[Option<f64>]) -> f64 {
    // For each step that says so: how long the camera was exposing, how long it wasn't, and whether a timer set it off.
    let known: Vec<_> = (steps.iter().zip(by_timer))
        .filter(|(step, _)| step.missing_frames.unwrap_or(0) == 0)
        .filter_map(|(step, interval)| {
            let seconds = step.seconds.filter(|&seconds| seconds >= 0.0)?;
            let exposed = step.exposure_seconds;
            Some((exposed, seconds - exposed, interval.is_some()))
        })
        .collect();
    // A timer that waits after a short exposure doesn't show how long the camera needs. After the longest ones it does.
    let by_timer = known.iter().filter(|(.., is_by_timer)| *is_by_timer);
    let longest = (by_timer.clone().map(|&(exposed, ..)| exposed)).fold(0.0, f64::max);
    let after_longest = by_timer.filter(|(exposed, ..)| *exposed > longest - TIMER_ROUNDING);
    let needed = usual(after_longest.map(|&(_, dead, _)| dead).collect());
    let without_wait = |&(_, dead, is_by_timer): &(f64, f64, bool)| match needed {
        Some(needed) if is_by_timer => dead.min(needed),
        _ => dead,
    };
    usual(known.iter().map(without_wait).collect()).unwrap_or(0.0)
}

/// The time in the middle, or of two in the middle, the shorter one: a pause is never usual. `None` without any.
fn usual(mut times: Vec<f64>) -> Option<f64> {
    times.sort_by(f64::total_cmp);
    times.get(times.len().saturating_sub(1) / 2).copied()
}
