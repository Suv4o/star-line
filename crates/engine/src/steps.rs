//! Looks at the steps from each frame to the next: where the camera paused, where frames are missing, and where
//! its clock was changed.

use serde::Serialize;

use crate::details::Details;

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

/// When the frames were taken, by the middle of their exposures.
pub(crate) struct Moments {
    /// The seconds from the first frame's middle to each one's.
    pub seconds: Vec<f64>,
    /// How each of them is known.
    pub known: Vec<Known>,
    /// The least time there can be from the middle of the frame before to each one's, in seconds: a photo can't
    /// start before the last one ended.
    pub least: Vec<f64>,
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

/// The step from one frame to the next.
struct Step<'a> {
    between: [&'a String; 2],
    /// From the start of one exposure to the start of the next, as the clock shows it.
    seconds: Option<f64>,
    missing_frames: Option<u32>,
    /// How long the first was exposed.
    exposure_seconds: f64,
}

pub(crate) const DAY: f64 = 86_400.0;
pub(crate) const YEAR: f64 = 365.0 * DAY;

/// Finds the breaks, where the clock was changed, and when each frame was taken. The frames are in the order
/// they were taken, and there is at least one.
pub(crate) fn find(
    names: &[String],
    frames: &[&Details],
) -> (Vec<Break>, Vec<ClockChange>, Moments) {
    let steps = steps(names, frames);
    let usual_dead_time = usual_dead_time(&steps);
    let (mut breaks, mut clock_changes) = (Vec::new(), Vec::new());
    let mut moments = Moments::starting_with(frames[0]);
    let mut set_back = None::<f64>; // by how many seconds
    for (place, step) in steps.iter().enumerate() {
        let between = || step.between.map(String::clone);
        let photos_taken = f64::from(step.missing_frames.unwrap_or(0)) + 1.0;
        let usual = photos_taken * (step.exposure_seconds + usual_dead_time);
        let mut seconds = step.seconds;
        if let Some(change) = seconds.map(|shown| shown - usual) {
            let was_set_back = seconds < Some(0.0);
            let is_put_right = set_back.is_some_and(|back| (change - back).abs() < 0.1 * back);
            // Somebody may take a photo and the next one days later, but not years later. A camera that was
            // used in between shows it by its shutter count.
            let is_set_forward = change > YEAR && step.missing_frames.unwrap_or(0) == 0;
            if was_set_back || is_put_right || is_set_forward {
                set_back = was_set_back.then_some(-change);
                clock_changes.push(ClockChange {
                    between: between(),
                    seconds: change,
                });
                seconds = None; // nobody knows how long it really was
            }
        }
        let is_changed = step.seconds.is_some() && seconds.is_none();
        moments.add(&frames[..=place + 1], is_changed, usual);
        let pause = seconds.map(|seconds| {
            // Cameras round the times they write, and need a little longer now and then.
            let pause = seconds - usual;
            if pause > (0.05 * usual).max(1.0) {
                pause
            } else {
                0.0
            }
        });
        if step.missing_frames.is_some_and(|missing| missing > 0) || pause.is_some_and(|p| p > 0.0)
        {
            breaks.push(Break {
                between: between(),
                seconds,
                missing_frames: step.missing_frames,
                pause_seconds: step.missing_frames.and(pause),
            });
        }
    }
    (breaks, clock_changes, moments)
}

impl Moments {
    fn starting_with(first: &Details) -> Self {
        Self {
            seconds: vec![0.0],
            known: vec![Known::of(first, 0, true)],
            least: vec![0.0],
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
        self.least
            .push((half(this) + half(frames[before]) - ROUNDING).max(0.0));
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

fn steps<'a>(names: &'a [String], frames: &[&Details]) -> Vec<Step<'a>> {
    // If some don't say how long they were exposed, none of them count. Then exposures and the time
    // between them can't be told apart, and don't have to be.
    let exposures: Option<Vec<_>> = frames.iter().map(|frame| frame.exposure_seconds).collect();
    let exposures = exposures.unwrap_or_else(|| vec![0.0; frames.len()]);
    let step = |place: usize| {
        let (first, second) = (frames[place], frames[place + 1]);
        Step {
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

/// The time between two exposures that is usual in this sequence: the one in the middle.
fn usual_dead_time(steps: &[Step]) -> f64 {
    let mut times: Vec<_> = steps
        .iter()
        .filter(|step| step.missing_frames.unwrap_or(0) == 0)
        .filter_map(|step| Some((step.seconds?, step.exposure_seconds)))
        .filter(|(seconds, _)| *seconds >= 0.0)
        .map(|(seconds, exposure)| seconds - exposure)
        .collect();
    times.sort_by(f64::total_cmp);
    // Of two in the middle, the shorter one: a pause is never usual.
    let middle = times.len().saturating_sub(1) / 2;
    times.get(middle).copied().unwrap_or(0.0)
}
