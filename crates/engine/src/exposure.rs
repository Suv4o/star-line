//! Works out how much light each frame collected compared with the others. The settings say so roughly, but no
//! camera and lens do exactly what they say. So the same stars are compared on both sides of every change.
//!
//! Stars also change by themselves: they rise out of the haze, or mist comes up. In a pause that can be more than
//! what the camera is off by. So the frames before a change are also compared with those before them, and the
//! frames after it with those after them, and what the stars do by themselves is taken off.

use std::cmp::Reverse;
use std::ops::Range;

use serde::Serialize;

use crate::SkyModel;
use crate::details::Details;
use crate::sky_model::median;
use crate::stars::Star;

/// What a frame was taken with, as far as the photo says.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Settings {
    pub seconds: Option<f64>,
    pub aperture: Option<f64>,
    pub iso: Option<f64>,
}

impl Settings {
    pub fn of(details: &Details) -> Self {
        Self {
            seconds: details.exposure_seconds,
            aperture: details.aperture,
            iso: details.iso,
        }
    }

    /// Whether they are the same. Some cameras write 30 seconds in several ways, such as 29.9.
    fn are_like(&self, other: &Self) -> bool {
        let alike = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (a / b - 1.0).abs() < 0.02,
            (None, None) => true,
            _ => false,
        };
        alike(self.seconds, other.seconds)
            && alike(self.aperture, other.aperture)
            && alike(self.iso, other.iso)
    }

    /// How many times as much light a frame with the settings `after` collects. What one of the two doesn't say is
    /// left out.
    fn times_until(&self, after: &Self) -> f64 {
        let times = |before: Option<f64>, after: Option<f64>| match (before, after) {
            (Some(before), Some(after)) => after / before,
            _ => 1.0,
        };
        times(self.seconds, after.seconds) * times(self.iso, after.iso)
            / times(self.aperture, after.aperture).powi(2)
    }
}

/// A place where the photographer changed the exposure time, the aperture or the ISO.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SettingsChange {
    /// The file names of the frames before and after it.
    pub between: [String; 2],
    /// How many times as much light the frame after it collected, going by its settings.
    pub by_settings: f64,
    /// The same, measured from the stars on both sides. `None` if there are too few.
    pub by_stars: Option<f64>,
    /// What evens out the trails, if it isn't a plain stack: the first two together, by how sure the stars are. If
    /// they don't tell, it can also come from other frames with the same settings.
    pub used: f64,
}

/// How much light each frame collected.
pub(crate) struct Exposures {
    /// For each frame, compared with the settings that give the most light, test shots left out.
    pub relative: Vec<f64>,
    /// How many seconds each frame was exposed, and how many it is with those settings. `None` if the photos don't
    /// say.
    pub seconds: Vec<Option<(f64, f64)>>,
    pub changes: Vec<SettingsChange>,
}

/// So many frames in a row are compared with as many others.
const COMPARED: usize = 5;

/// How many times as much light one thing has as another, as a logarithm, and how far off that may be.
#[derive(Clone, Copy, Debug)]
struct Times {
    log: f64,
    error: f64,
}

/// `stars` are those of each frame, and `names` its file.
pub(crate) fn find(
    names: &[String],
    settings: &[Settings],
    stars: &[&[Star]],
    model: Option<&SkyModel>,
) -> Exposures {
    // Frames with the same settings collect the same light, also if there are others in between.
    let mut kinds = Vec::<Settings>::new();
    let kind_of: Vec<_> = (settings.iter())
        .map(|settings| {
            let known = kinds.iter().position(|kind| kind.are_like(settings));
            known.unwrap_or_else(|| {
                kinds.push(*settings);
                kinds.len() - 1
            })
        })
        .collect();
    let places: Vec<_> = (0..kind_of.len()).collect();
    // Frames in a row with the same settings.
    let stretches: Vec<_> = (places.chunk_by(|&a, &b| kind_of[a] == kind_of[b]))
        .map(|stretch| stretch[0]..stretch[stretch.len() - 1] + 1)
        .collect();
    let kind_of_stretch = |stretch: usize| kind_of[stretches[stretch].start];

    let by_settings = |before: usize, after: usize| {
        kinds[kind_of_stretch(before)].times_until(&kinds[kind_of_stretch(after)])
    };
    let compare = |before: usize, after: usize| {
        let compared = Compared {
            stars,
            model: model?,
        };
        compared.stretches(&stretches[before], &stretches[after])
    };
    // The stars and the settings together, by how sure each of them is.
    let together = |before: usize, after: usize, by_stars: Times| {
        /// How far off a camera and a lens usually are: a fifth of a stop.
        const USUAL_ERROR: f64 = 0.14;
        let share = USUAL_ERROR.powi(2) / (USUAL_ERROR.powi(2) + by_stars.error.powi(2));
        let by_settings = by_settings(before, after).ln();
        by_settings + share * (by_stars.log - by_settings)
    };
    let next_to_each_other: Vec<_> = (1..stretches.len())
        .map(|stretch| compare(stretch - 1, stretch))
        .collect();

    // Start with the settings of the longest stretch, and go from change to change.
    let longest =
        (0..stretches.len()).max_by_key(|&stretch| (stretches[stretch].len(), Reverse(stretch)));
    let mut light = vec![None; kinds.len()];
    light[kind_of_stretch(longest.expect("there is at least one frame"))] = Some(0.0);
    loop {
        // Looks for two stretches, so many apart, of which only one is known, and returns the other and its light.
        let next = |apart: usize, times: &dyn Fn(usize, usize) -> Option<f64>| {
            (apart..stretches.len()).find_map(|after| {
                let before = after - apart;
                let [known_before, known_after] =
                    [before, after].map(|stretch| light[kind_of_stretch(stretch)]);
                match (known_before, known_after) {
                    (Some(light), None) => Some((after, light + times(before, after)?)),
                    (None, Some(light)) => Some((before, light - times(before, after)?)),
                    _ => None,
                }
            })
        };
        let across = |before, after| Some(together(before, after, compare(before, after)?));
        let found = next(1, &|before, after| {
            Some(together(before, after, next_to_each_other[before]?))
        });
        // Some stretches show too few stars, such as test shots. Then those on both sides of them are compared.
        let found = found
            .or_else(|| next(2, &across))
            .or_else(|| next(3, &across))
            .or_else(|| next(1, &|before, after| Some(by_settings(before, after).ln())));
        let Some((stretch, found)) = found else { break };
        light[kind_of_stretch(stretch)] = Some(found);
    }
    let light: Vec<f64> = (light.into_iter())
        .map(|light| light.expect("changes lead from every stretch to every other"))
        .collect();

    // The fainter frames are made brighter, and not the other way round: stars that were too bright for the camera
    // would become grey. But a few test shots with a high ISO don't make the whole picture brighter: a tenth of the
    // frames at most, or up to five in a shorter sequence. More than that belong to the night, such as its last hour.
    let mut most_light_first = kind_of.clone();
    most_light_first.sort_by(|&a, &b| light[b].total_cmp(&light[a]));
    let others = kind_of.len() - 1;
    let test_shots = (others / 10).max((others / 4).min(5));
    let reference = most_light_first[test_shots];
    let changes = (1..stretches.len()).map(|stretch| SettingsChange {
        between: [stretches[stretch].start - 1, stretches[stretch].start]
            .map(|frame| names[frame].clone()),
        by_settings: by_settings(stretch - 1, stretch),
        by_stars: next_to_each_other[stretch - 1].map(|times| times.log.exp()),
        used: (light[kind_of_stretch(stretch)] - light[kind_of_stretch(stretch - 1)]).exp(),
    });
    Exposures {
        changes: changes.collect(),
        relative: (kind_of.iter())
            .map(|&kind| (light[kind] - light[reference]).exp())
            .collect(),
        seconds: (kind_of.iter())
            .map(|&kind| kinds[kind].seconds.zip(kinds[reference].seconds))
            .collect(),
    }
}

/// Compares the stars of frames.
#[derive(Clone, Copy)]
struct Compared<'a> {
    stars: &'a [&'a [Star]],
    model: &'a SkyModel,
}

impl Compared<'_> {
    /// How many times as much light the camera collected in the second stretch, going by the stars. `None` if they
    /// don't tell.
    fn stretches(&self, before: &Range<usize>, after: &Range<usize>) -> Option<Times> {
        /// How fast stars may change by themselves if there are too few frames to see it, per degree that the sky
        /// turns. That takes four minutes.
        const UNKNOWN: Times = Times {
            log: 0.0,
            error: 0.05,
        };
        let last = |frames: Range<usize>| {
            frames.end.saturating_sub(COMPARED).max(frames.start)..frames.end
        };
        let first = |frames: Range<usize>| frames.start..(frames.start + COMPARED).min(frames.end);
        let (just_before, just_after) = (last(before.clone()), first(after.clone()));
        let times = self.frames(&just_before, &just_after)?;
        let by_themselves = [
            (last(before.start..just_before.start), just_before.clone()),
            (just_after.clone(), first(just_after.end..after.end)),
        ];
        let by_themselves: Vec<_> = (by_themselves.iter())
            .filter_map(|(earlier, later)| {
                let turned = self.turned(earlier, later)?;
                let times = self.frames(earlier, later)?;
                Some(Times {
                    log: times.log / turned,
                    error: times.error / turned,
                })
            })
            .collect();
        let per_degree = match by_themselves[..] {
            [] => UNKNOWN,
            [one] => Times {
                error: one.error.hypot(UNKNOWN.error / 2.0),
                ..one
            },
            [one, other, ..] => Times {
                log: (one.log + other.log) / 2.0,
                error: one
                    .error
                    .hypot(other.error)
                    .max((one.log - other.log).abs())
                    / 2.0,
            },
        };
        let turned = self.turned(&just_before, &just_after)?;
        Some(Times {
            log: times.log - turned * per_degree.log,
            error: times.error.hypot(turned * per_degree.error),
        })
    }

    /// How many degrees the sky turned from the middle of some frames to the middle of others. `None` if it didn't.
    fn turned(&self, before: &Range<usize>, after: &Range<usize>) -> Option<f64> {
        let middle = |frames: &Range<usize>| {
            let turned = &self.model.turned_degrees[frames.clone()];
            turned.iter().sum::<f64>() / turned.len() as f64
        };
        let turned = middle(after) - middle(before);
        (turned > 0.0).then_some(turned)
    }

    /// How many times as much light the same stars have in some frames as in others. `None` if there are too few.
    fn frames(&self, before: &Range<usize>, after: &Range<usize>) -> Option<Times> {
        /// So few could be other stars, or behind the same cloud.
        const FEWEST: usize = 8;
        let pairs = before
            .clone()
            .flat_map(|before| after.clone().map(move |after| (before, after)));
        let mut times = Vec::new();
        let mut most = 0;
        for (before, after) in pairs {
            let found = self.pair(before, after);
            most = most.max(found.len());
            times.extend(found);
        }
        if most < FEWEST {
            return None;
        }
        let log = median(times.iter().copied())?;
        let apart = median(times.iter().map(|times| (times - log).abs()))?;
        // The middle one of n Gaussian numbers is off by about 1.25 sigma / √n, and half of them are within 0.67
        // sigma. The same star in several frames counts once.
        let error = 1.25 * 1.4826 * apart / (most as f64).sqrt();
        Some(Times { log, error })
    }

    /// For each bright star that is in both frames, how many times as much light it has in the second one, as a
    /// logarithm.
    fn pair(&self, before: usize, after: usize) -> Vec<f64> {
        /// So many of the brightest are looked for.
        const BRIGHTEST: usize = 100;
        /// How far, in pixels, the camera may be pushed by whoever changes the settings.
        const PUSHED: f64 = 40.0;
        const CLOSE: f64 = 4.0;
        // The frame that shows more stars says which ones are bright. The other one would choose those that its
        // noise makes brighter.
        let is_from_before = self.stars[before].len() > self.stars[after].len();
        let (from, to) = if is_from_before {
            (before, after)
        } else {
            (after, before)
        };
        let measured = |frame: usize| {
            let stars = self.stars[frame].iter();
            stars.filter_map(|star| Some((star.place, f64::from(star.whole_light?))))
        };
        let expected: Vec<_> = measured(from)
            .take(BRIGHTEST)
            .filter_map(|(place, light)| Some((self.model.way_of(place, from)(to)?, light)))
            .collect();
        let there: Vec<_> = measured(to).collect();
        let apart = |a: [f64; 2], b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
        let length = |step: [f64; 2]| step[0].hypot(step[1]);
        let pushes: Vec<_> = (expected.iter())
            .flat_map(|(expected, _)| there.iter().map(|(place, _)| apart(*expected, *place)))
            .filter(|&push| length(push) < PUSHED)
            .collect();
        let alike = |push: [f64; 2]| {
            let others = pushes.iter().copied();
            others.filter(move |&other| length(apart(push, other)) < CLOSE)
        };
        // The one that most stars share.
        let shared = pushes.iter().max_by_key(|&&push| alike(push).count());
        let Some(&shared) = shared else {
            return Vec::new();
        };
        let count = alike(shared).count() as f64;
        let push = [0, 1].map(|i| alike(shared).map(|push| push[i]).sum::<f64>() / count);
        (expected.iter())
            .filter_map(|(expected, light)| {
                let expected = [0, 1].map(|i| expected[i] + push[i]);
                let distance = |(place, _): &(_, _)| length(apart(expected, *place));
                let (_, other) = (there.iter())
                    .filter(|star| distance(star) < CLOSE)
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
                let times = (other / light).ln();
                Some(if is_from_before { times } else { -times })
            })
            .collect()
    }
}
