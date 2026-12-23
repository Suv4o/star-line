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

/// Finds the breaks and where the clock was changed. The frames are in the order they were taken.
pub(crate) fn find(names: &[String], frames: &[&Details]) -> (Vec<Break>, Vec<ClockChange>) {
    let steps = steps(names, frames);
    let usual_dead_time = usual_dead_time(&steps);
    let (mut breaks, mut clock_changes) = (Vec::new(), Vec::new());
    let mut set_back = None::<f64>; // by how many seconds
    for step in &steps {
        let between = || step.between.map(String::clone);
        let frames = f64::from(step.missing_frames.unwrap_or(0)) + 1.0;
        let usual = frames * (step.exposure_seconds + usual_dead_time);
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
    (breaks, clock_changes)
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
