//! The kinds of random nights. To add one, write what happens in it as a function, and give it a row in [`KINDS`].

use super::*;

pub struct Kind {
    pub name: &'static str,
    /// What happens in its nights, for those who choose one.
    pub what: &'static str,
    pub tested: Tested,
    /// Makes a clear night one of this kind.
    pub change: fn(&mut RandomNight, &mut Random),
}

/// Whether `cargo test` checks a night of this kind. `scripts/random-nights.sh` can check them all.
#[derive(PartialEq)]
pub enum Tested {
    Always,
    /// A wide search still finds a few wrong steps that aren't listed. The stars alone can't always tell what
    /// happened there. A camera that rolls around the pole, for example, looks like a sky that turns.
    KnownLimit,
    /// Its nights have many frames, or so many stars that they take long to draw.
    Slow,
}

pub const KINDS: &[Kind] = &[
    Kind {
        name: "everything",
        what: "any lens and any trouble, several at once",
        tested: Tested::KnownLimit,
        change: everything,
    },
    Kind {
        name: "ordinary",
        what: "what is usual: breaks, thin clouds, lamps, a lit foreground, dusk",
        tested: Tested::Always,
        change: ordinary,
    },
    Kind {
        name: "raw",
        what: "RAW files with noise, a foreground, dusk, clouds and lamps",
        tested: Tested::Always,
        change: raw,
    },
    Kind {
        name: "uneven-steps",
        what: "the camera needs a little longer now and then",
        tested: Tested::Always,
        change: uneven_steps,
    },
    Kind {
        name: "changed-clock",
        what: "somebody sets the clock, up to four times",
        tested: Tested::Always,
        change: changed_clock,
    },
    Kind {
        name: "hidden-pause",
        what: "the clock is set back by about as long as a pause",
        tested: Tested::KnownLimit,
        change: hidden_pause,
    },
    Kind {
        name: "hour-or-day",
        what: "the clock jumps by hours or a day",
        tested: Tested::Always,
        change: hour_or_day,
    },
    Kind {
        name: "long-pause",
        what: "hours or days between two parts",
        tested: Tested::KnownLimit,
        change: long_pause,
    },
    Kind {
        name: "few-frames",
        what: "3 to 9 frames",
        tested: Tested::KnownLimit,
        change: few_frames,
    },
    Kind {
        name: "missing-times",
        what: "many frames don't say when they were taken",
        tested: Tested::Always,
        change: missing_times,
    },
    Kind {
        name: "few-times",
        what: "only a few frames say when they were taken",
        tested: Tested::Always,
        change: few_times,
    },
    Kind {
        name: "few-stars",
        what: "12 to 45 stars in the picture",
        tested: Tested::KnownLimit,
        change: few_stars,
    },
    Kind {
        name: "many-stars",
        what: "a dense sky, and a clock that was set near the end",
        tested: Tested::Always,
        change: many_stars,
    },
    Kind {
        name: "glitter",
        what: "spots that aren't stars, next to a pause",
        tested: Tested::Always,
        change: glitter,
    },
    Kind {
        name: "murk",
        what: "a long night that ends in clouds, with spots that aren't stars",
        tested: Tested::Slow,
        change: murk,
    },
    Kind {
        name: "battery",
        what: "a pause, a clock that starts again, and a camera that was nudged",
        tested: Tested::KnownLimit,
        change: battery,
    },
    Kind {
        name: "moved-and-clock",
        what: "somebody moves the camera and sets the clock",
        tested: Tested::Always,
        change: moved_and_clock,
    },
    Kind {
        name: "short-and-moved",
        what: "a short sequence with a moved camera",
        tested: Tested::KnownLimit,
        change: short_and_moved,
    },
    Kind {
        name: "rolled",
        what: "the camera rolls around the middle of the picture",
        tested: Tested::Always,
        change: rolled,
    },
    Kind {
        name: "tilted",
        what: "the camera tilts",
        tested: Tested::Always,
        change: tilted,
    },
    Kind {
        name: "sinking",
        what: "the camera sinks slowly",
        tested: Tested::KnownLimit,
        change: sinking,
    },
    Kind {
        name: "trembling",
        what: "a camera that trembles, and frames without a time",
        tested: Tested::KnownLimit,
        change: trembling,
    },
    Kind {
        name: "real-scatter",
        what: "stars scatter as in real photos, with long pauses and a changed clock",
        tested: Tested::KnownLimit,
        change: real_scatter,
    },
    Kind {
        name: "short-exposures",
        what: "short exposures at odd times, in a little wind",
        tested: Tested::Slow,
        change: short_exposures,
    },
    Kind {
        name: "many-changes",
        what: "several clock changes a few frames apart",
        tested: Tested::Always,
        change: many_changes,
    },
    Kind {
        name: "pole-long-lens",
        what: "a long lens that points at the pole",
        tested: Tested::Slow,
        change: pole_long_lens,
    },
    Kind {
        name: "pole-rolled",
        what: "the camera points at the pole and rolls",
        tested: Tested::Always,
        change: pole_rolled,
    },
    Kind {
        name: "pole-clock",
        what: "the camera points at the pole, and somebody sets the clock",
        tested: Tested::Always,
        change: pole_clock,
    },
    Kind {
        name: "pole-battery",
        what: "the camera points at the pole and rolls, and the clock starts again",
        tested: Tested::KnownLimit,
        change: pole_battery,
    },
];

/// A clock that starts again after its battery was changed.
const STARTS_AGAIN: f64 = -3e8;

const WIDE: u32 = 1050;
const HIGH: u32 = 700;
/// The width of a full-frame sensor, for focal lengths in millimetres.
const SENSOR: f64 = 36.0;

fn millimetres(focal_length: f64) -> f64 {
    focal_length / SENSOR * f64::from(WIDE)
}

fn lens(projection: Projection, focal_length: f64, (width, height): (u32, u32)) -> Lens {
    Lens {
        projection,
        focal_length,
        centre: (f64::from(width) / 2.0 + 3.0, f64::from(height) / 2.0 - 4.0),
        distortion: match projection {
            Projection::Rectilinear if focal_length > 1500.0 => [-0.005, 0.0],
            Projection::Rectilinear => [-0.08, 0.04],
            _ => [0.02, -0.03],
        },
    }
}

/// So many stars that about `shown` of them are in the picture.
fn stars(shown: f64, focal_length: f64, faintest: f64, random: &mut Random) -> Vec<Star> {
    let whole_sky = 4.0 * PI * focal_length * focal_length / f64::from(WIDE * HIGH);
    let count = (shown * whole_sky).clamp(300.0, 400_000.0);
    Star::all_over_the_sky(count as u32, faintest, random.below(u32::MAX))
}

/// Clear skies over any lens, looking anywhere.
pub fn clear_night(random: &mut Random) -> MadeUpSequence {
    let long = f64::from(WIDE);
    let size = if random.happens(0.25) {
        (HIGH, WIDE)
    } else {
        (WIDE, HIGH)
    };
    let lens = match random.below(8) {
        0 => {
            let fisheyes = [
                Projection::Equisolid,
                Projection::Equidistant,
                Projection::Stereographic,
            ];
            let kind = random.one_of(&fisheyes);
            lens(kind, random.between(0.3, 0.45) * long, size)
        }
        1..=5 => lens(
            Projection::Rectilinear,
            millimetres(random.between(12.0, 50.0)),
            size,
        ),
        _ => lens(
            Projection::Rectilinear,
            millimetres(random.between(70.0, 200.0)),
            size,
        ),
    };
    let shown = random.one_of(&[60.0, 150.0, 400.0, 1500.0]);
    let faintest = if shown < 200.0 { 0.08 } else { 0.02 };
    let reach = 0.45 * long / lens.focal_length;
    let north_pole = if random.happens(0.45) {
        let [right, down] = [(); 2].map(|()| random.between(-reach, reach));
        [right, down, random.one_of(&[1.0, -1.0])]
    } else {
        [(); 3].map(|()| random.between(-1.0, 1.0))
    };
    MadeUpSequence {
        width: size.0,
        height: size.1,
        view: Some(View { north_pole, lens }),
        stars: stars(shown, lens.focal_length, faintest, random),
        frames: 12 + random.below(40),
        exposure_seconds: random.one_of(&[10.0, 20.0, 30.0, 60.0, 120.0]),
        dead_seconds: random.between(0.3, 4.0),
        ..Default::default()
    }
}

/// The first frame after something happened. That can't be the first of all.
fn any_but_the_first(frames: u32, random: &mut Random) -> u32 {
    1 + random.below(frames - 1)
}

/// So many pauses or changed clocks, each before any frame but the first, and how many seconds they add.
fn at_any_time(
    count: u32,
    seconds: Range<f64>,
    frames: u32,
    random: &mut Random,
) -> Vec<(u32, f64)> {
    let one = |_| {
        let first = any_but_the_first(frames, random);
        (first, random.between(seconds.start, seconds.end))
    };
    (0..count).map(one).collect()
}

/// In any direction, by so many pixels.
fn anywhere(random: &mut Random, by: f64) -> (f64, f64) {
    let (sin, cos) = random.between(0.0, TAU).sin_cos();
    (by * cos, by * sin)
}

fn thin_or_thick(random: &mut Random, frames: Range<u32>, cover: Range<f64>) -> Clouds {
    Clouds {
        cover: random.between(cover.start, cover.end),
        ..all_covered(frames)
    }
}

fn lamps(random: &mut Random, count: u32, night: &MadeUpSequence) -> Vec<Lamp> {
    let lamp = |_| Lamp {
        place: (
            random.between(10.0, f64::from(night.width) - 10.0),
            random.between(10.0, f64::from(night.height) - 10.0),
        ),
        light: [random.between(0.1, 0.6); 3],
    };
    (0..count).map(lamp).collect()
}

fn everything(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let at = any_but_the_first(frames, random);
    // Most of it happens around the same moment, because that is the hardest.
    let near = |random: &mut Random| match random.happens(0.6) {
        true => (at + random.below(4)).min(frames - 1),
        false => any_but_the_first(frames, random),
    };
    let longest = random.one_of(&[60.0, 900.0, 8000.0]);
    night.sequence.pauses = (0..random.below(4))
        .map(|_| (near(random), random.between(1.0, longest)))
        .collect();
    let most = random.one_of(&[100.0, 1000.0, 6000.0]);
    night.clock_changes = (0..random.below(4))
        .map(|_| (near(random), random.between(-most, most)))
        .collect();
    if random.happens(0.35) {
        let by = random.one_of(&[1.0, 6.0, 30.0]) * random.between(0.3, 2.0);
        night.sequence.moved = Some((near(random), anywhere(random, by)));
    }
    if random.happens(0.25) {
        night.sequence.trembling = random.between(0.1, 1.5);
    }
    if random.happens(0.25) {
        let seconds = night.sequence.exposure_seconds * random.between(0.3, 3.0);
        night.sequence.later_exposures = Some((near(random), seconds));
    }
    if random.happens(0.35) {
        let first = near(random) - 1;
        let length = 2 + random.below(6);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.5..1.0)];
    }
    if random.happens(0.3) {
        let first = near(random).saturating_sub(2);
        night.sequence.lamps_lit = first..first + 2 + random.below(7);
        let count = 10 + random.below(60);
        night.sequence.lamps = lamps(random, count, &night.sequence);
    }
    if random.happens(0.3) {
        night.without_time = (0..frames).filter(|_| random.happens(0.3)).collect();
    }
    if random.happens(0.2) {
        night.deleted = (0..frames).filter(|_| random.happens(0.1)).collect();
    }
    night.in_whole_seconds = random.happens(0.35);
}

fn ordinary(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    if random.happens(0.5) {
        night.sequence.pauses = at_any_time(1 + random.below(3), 20.0..600.0, frames, random);
    }
    if random.happens(0.4) {
        let first = random.below(frames);
        let length = 2 + random.below(12);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.2..0.75)];
    }
    if random.happens(0.3) {
        night.sequence.trembling = random.between(0.05, 0.4);
    }
    if random.happens(0.4) {
        let first = random.below(frames);
        night.sequence.lamps_lit = first..first + 1 + random.below(8);
        let count = 5 + random.below(40);
        night.sequence.lamps = lamps(random, count, &night.sequence);
    }
    if random.happens(0.3) {
        night.sequence.foreground = Some(Foreground {
            top: night.sequence.height * 7 / 10,
            light: [0.004, 0.004, 0.006],
            rocks: 0.0,
        });
        let first = random.below(frames);
        night.sequence.lit_frames = (first..first + random.below(5)).collect();
    }
    if random.happens(0.3) {
        night.sequence.dusk = Some(Dusk {
            light: [random.between(0.05, 0.6); 3],
            halves_after: random.between(1.0, 5.0),
        });
    }
    night.in_whole_seconds = random.happens(0.4);
}

fn raw(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    night.sequence.camera.noise = random.one_of(&[5.0, 20.0, 60.0]);
    let top = f64::from(night.sequence.height) * random.between(0.4, 0.95);
    night.sequence.foreground = Some(Foreground {
        top: top as u32,
        light: [0.004, 0.004, 0.006],
        rocks: 0.0,
    });
    night.sequence.lit_frames = (0..frames).filter(|_| random.happens(0.2)).collect();
    if random.happens(0.4) {
        night.sequence.dusk = Some(Dusk {
            light: [random.between(0.05, 3.0); 3],
            halves_after: random.between(1.0, f64::from(frames) / 3.0),
        });
    }
    if random.happens(0.5) {
        let first = random.below(frames);
        let length = 1 + random.below(frames);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.3..1.0)];
    }
    if random.happens(0.3) {
        night.sequence.lamps = lamps(random, 40, &night.sequence);
    }
}

fn uneven_steps(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    night.sequence.pauses = (1..frames)
        .map(|frame| (frame, random.uniform().powi(3) * 6.0))
        .collect();
    night.in_whole_seconds = random.happens(0.5);
}

fn changed_clock(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let most = random.one_of(&[30.0, 100.0, 1000.0, 4000.0]);
    night.clock_changes = at_any_time(1 + random.below(4), -most..most, frames, random);
    if random.happens(0.5) {
        night.sequence.pauses = at_any_time(1 + random.below(3), 20.0..3000.0, frames, random);
    }
    night.in_whole_seconds = random.happens(0.3);
}

fn hidden_pause(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let seconds = random.between(10.0, 3000.0);
    night.sequence.pauses = vec![(at, seconds)];
    night.clock_changes = vec![(at, random.between(-1.4, 1.4) - seconds)];
    if random.happens(0.6) {
        let first = at.saturating_sub(random.below(4));
        let length = 1 + random.below(6);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.6..1.0)];
    }
    if random.happens(0.2) {
        night.sequence.lamps_lit = at.saturating_sub(3)..at + 4;
        let count = 20 + random.below(40);
        night.sequence.lamps = lamps(random, count, &night.sequence);
    }
}

fn hour_or_day(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    const HOUR: f64 = 3600.0;
    let by = random.one_of(&[1.0, -1.0, 24.0, -24.0, 2.0, 25.0]) * HOUR;
    night.clock_changes = vec![(at, by)];
    if random.happens(0.5) {
        let seconds = [60.0, 600.0, 3600.0, 80_000.0, 86_000.0, 90_000.0];
        night.sequence.pauses = vec![(at, random.one_of(&seconds))];
    }
    if random.happens(0.3) {
        night.sequence.clouds = vec![all_covered(at - 1..at + random.below(4))];
    }
}

fn long_pause(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    night.sequence.pauses = vec![(at, random.between(10_000.0, 200_000.0))];
}

fn few_frames(night: &mut RandomNight, random: &mut Random) {
    night.sequence.frames = 3 + random.below(7);
    let frames = night.sequence.frames;
    if random.happens(0.5) {
        night.sequence.pauses = vec![(
            any_but_the_first(frames, random),
            random.between(5.0, 2000.0),
        )];
    }
    if random.happens(0.5) {
        night.clock_changes = vec![(
            any_but_the_first(frames, random),
            random.between(-1000.0, 1000.0),
        )];
    }
    if random.happens(0.3) {
        let by = random.between(0.0, 14.0);
        night.sequence.moved = Some((any_but_the_first(frames, random), anywhere(random, by)));
    }
    if random.happens(0.3) {
        night.without_time = (0..frames).filter(|_| random.happens(0.25)).collect();
    }
}

fn missing_times(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let at = any_but_the_first(frames, random);
    let share = random.between(0.05, 0.8);
    night.without_time = (0..frames).filter(|_| random.happens(share)).collect();
    if random.happens(0.6) {
        night.sequence.pauses = at_any_time(1 + random.below(3), 20.0..1500.0, frames, random);
    }
    if random.happens(0.3) {
        night.clock_changes = vec![(at, random.between(-1000.0, 1000.0))];
    }
    if random.happens(0.3) {
        let by = random.between(0.0, 11.0);
        night.sequence.moved = Some((at, anywhere(random, by)));
    }
    if random.happens(0.3) {
        let first = random.below(frames);
        let length = 1 + random.below(8);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.6..1.0)];
    }
}

fn few_times(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let count = 3 + random.below(4);
    let first = random.below(frames - count);
    let with_time = first..first + count;
    night.without_time = (0..frames)
        .filter(|frame| !with_time.contains(frame))
        .collect();
}

fn few_stars(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let focal_length = night.focal_length();
    night.sequence.stars = stars(random.between(12.0, 45.0), focal_length, 0.1, random);
    let seconds = random.between(100.0, 2000.0);
    if random.happens(0.67) {
        night.sequence.pauses = vec![(at, seconds)];
        let any_change = random.between(-2000.0, 2000.0);
        night.clock_changes = vec![(at, random.one_of(&[-seconds, any_change]))];
    } else {
        let by = random.between(0.0, 28.0);
        night.sequence.moved = Some((at, anywhere(random, by)));
    }
}

fn many_stars(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let focal_length = night.focal_length();
    let shown = random.one_of(&[1200.0, 2500.0]);
    night.sequence.stars = stars(shown, focal_length.min(3000.0), 0.1, random);
    night.sequence.exposure_seconds = random.one_of(&[8.0, 15.0, 30.0]);
    let late = frames - 1 - random.below(8);
    night.clock_changes = vec![(late, random.between(60.0, 4000.0))];
    if random.happens(0.5) {
        night.sequence.pauses = vec![(late, random.between(20.0, 1500.0))];
    }
}

fn glitter(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let at = any_but_the_first(frames, random);
    let spots = random.one_of(&[20, 60, 200, 500]);
    let first = at.saturating_sub(random.below(6));
    let some = first..first + 1 + random.below(10);
    let when = if random.happens(0.5) { 0..frames } else { some };
    night.sequence.glitter = Some((when, spots));
    if random.happens(0.6) {
        night.sequence.pauses = vec![(at, random.between(20.0, 2000.0))];
    }
    if random.happens(0.5) {
        night.clock_changes = vec![(at, random.between(-2000.0, 2000.0))];
    }
    if random.happens(0.4) {
        let first = at.saturating_sub(random.below(4));
        let length = 1 + random.below(6);
        night.sequence.clouds = vec![thin_or_thick(random, first..first + length, 0.6..1.0)];
    }
}

fn murk(night: &mut RandomNight, random: &mut Random) {
    night.sequence.frames = 100 + random.below(160);
    let frames = night.sequence.frames;
    let first = 8 + random.below(30);
    night.sequence.clouds = vec![thin_or_thick(random, first..frames, 0.8..1.0)];
    night.sequence.glitter = Some((first..frames, random.one_of(&[25, 60, 150])));
    if random.happens(0.5) {
        night.sequence.pauses = at_any_time(4, 20.0..2000.0, frames, random);
    }
}

fn battery(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let focal_length = night.focal_length();
    night.sequence.pauses = vec![(at, random.between(40.0, 400.0))];
    let any_change = random.between(-300.0, 300.0);
    night.clock_changes = vec![(at, random.one_of(&[STARTS_AGAIN, any_change]))];
    let by = random.between(0.5, 8.0);
    if random.happens(0.7) {
        night.sequence.moved = Some((at, anywhere(random, by)));
    } else {
        let axis = [(); 3].map(|()| random.between(-1.0, 1.0));
        let degrees = (by / focal_length).to_degrees();
        night.sequence.rotated = Some((at, Rotation { axis, degrees }));
    }
}

fn moved_and_clock(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let by = random.one_of(&[0.5, 1.5, 4.0, 15.0]) * random.between(0.6, 1.4);
    night.sequence.moved = Some((at, anywhere(random, by)));
    night.clock_changes = vec![(at, random.between(-300.0, 300.0))];
    if random.happens(0.4) {
        night.sequence.pauses = vec![(at, random.between(20.0, 900.0))];
    }
}

fn short_and_moved(night: &mut RandomNight, random: &mut Random) {
    night.sequence.frames = 6 + random.below(15);
    night.sequence.exposure_seconds = random.one_of(&[10.0, 15.0, 20.0, 30.0]);
    let at = 2 + random.below(night.sequence.frames - 3);
    let by = random.between(1.5, 12.0);
    night.sequence.moved = Some((at, anywhere(random, by)));
}

fn rolled(night: &mut RandomNight, random: &mut Random) {
    turned_around([0.0, 0.0, 1.0], night, random);
}

fn tilted(night: &mut RandomNight, random: &mut Random) {
    let (right, down) = anywhere(random, 1.0);
    let ahead = random.between(-0.5, 0.5);
    turned_around([right, down, ahead], night, random);
}

fn turned_around(axis: [f64; 3], night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let degrees = random.one_of(&[0.1, 0.3, 1.0, 3.0]) * random.between(0.5, 1.5);
    let degrees = degrees * random.one_of(&[1.0, -1.0]);
    night.sequence.rotated = Some((at, Rotation { axis, degrees }));
    if random.happens(0.4) {
        night.sequence.pauses = vec![(at, random.between(60.0, 900.0))];
    }
}

fn sinking(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    let by = random.one_of(&[0.05, 0.15, 0.3, 0.6]);
    night.sequence.drift = anywhere(random, by);
    if random.happens(0.5) {
        night.sequence.pauses = vec![(at, random.between(60.0, 900.0))];
    }
    if random.happens(0.3) {
        night.clock_changes = vec![(at, random.between(-900.0, 900.0))];
    }
}

fn trembling(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let share = random.between(0.1, 0.6);
    night.without_time = (1..frames).filter(|_| random.happens(share)).collect();
    night.sequence.trembling = random.one_of(&[0.2, 0.4, 0.7, 1.0, 1.4]);
}

fn real_scatter(night: &mut RandomNight, random: &mut Random) {
    let at = any_but_the_first(night.sequence.frames, random);
    night.sequence.scatter = random.between(0.05, 0.4);
    night.sequence.wind = random.one_of(&[0.0, 0.0, 0.1, 0.25]);
    let usual = random.one_of(&[60.0, 300.0, 1200.0, 3600.0]);
    night.sequence.pauses = vec![(at, usual * random.between(0.6, 1.9))];
    let any_change = random.between(-600.0, 3600.0);
    night.clock_changes = vec![(at, random.one_of(&[0.0, STARTS_AGAIN, any_change]))];
}

fn short_exposures(night: &mut RandomNight, random: &mut Random) {
    night.sequence.exposure_seconds = random.one_of(&[2.0, 5.0, 8.0, 13.0]);
    night.sequence.frames = 40 + random.below(60);
    let frames = night.sequence.frames;
    night.sequence.scatter = random.between(0.05, 0.3);
    night.sequence.wind = random.one_of(&[0.0, 0.1, 0.2, 0.4]);
    night.sequence.pauses = if random.happens(0.5) {
        let longer = |frame| (frame, random.uniform().powi(3) * 6.0);
        (1..frames).map(longer).collect()
    } else {
        at_any_time(3, 2.0..30.0, frames, random)
    };
    night.in_whole_seconds = random.happens(0.5);
}

fn many_changes(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let focal_length = night.focal_length();
    let shown = random.one_of(&[30.0, 60.0, 300.0, 1500.0, 3000.0]);
    night.sequence.stars = stars(shown, focal_length, 0.05, random);
    night.sequence.exposure_seconds = random.one_of(&[8.0, 15.0, 30.0, 60.0]);
    let first = 1 + random.below(frames - 4);
    let mut at = first;
    while at < frames && night.clock_changes.len() < 4 {
        night.clock_changes.push((at, random.between(60.0, 4000.0)));
        if random.happens(0.5) {
            night
                .sequence
                .pauses
                .push((at, random.between(20.0, 1500.0)));
        }
        at += 1 + random.below(6);
    }
    if random.happens(0.4) {
        night.sequence.lamps_lit = first..first + 2 + random.below(8);
        let count = 20 + random.below(100);
        night.sequence.lamps = lamps(random, count, &night.sequence);
    }
}

fn pole_long_lens(night: &mut RandomNight, random: &mut Random) {
    let focal_length = millimetres(random.between(80.0, 300.0));
    let far = 0.35 * f64::from(WIDE) / focal_length;
    let [right, down] = [(); 2].map(|()| random.between(-far, far));
    night.sequence.view = Some(View {
        north_pole: [right, down, random.one_of(&[1.0, -1.0])],
        lens: lens(
            Projection::Rectilinear,
            focal_length,
            (night.sequence.width, night.sequence.height),
        ),
    });
    night.sequence.stars = stars(random.one_of(&[100.0, 400.0]), focal_length, 0.02, random);
    night.sequence.frames = 30 + random.below(60);
    let at = any_but_the_first(night.sequence.frames, random);
    if random.happens(0.5) {
        night.sequence.pauses = vec![(at, random.between(30.0, 3000.0))];
    }
    if random.happens(0.5) {
        night.clock_changes = vec![(at, random.between(-2000.0, 2000.0))];
    }
}

fn pole_rolled(night: &mut RandomNight, random: &mut Random) {
    let at = look_at_the_pole(night, random);
    let degrees = random.one_of(&[0.3, 0.5, 1.0, 3.0]) * random.one_of(&[1.0, -1.0]);
    let axis = [0.0, 0.0, 1.0];
    night.sequence.rotated = Some((at, Rotation { axis, degrees }));
    if random.happens(0.5) {
        night.sequence.pauses = vec![(at, random.between(40.0, 400.0))];
    }
}

fn pole_clock(night: &mut RandomNight, random: &mut Random) {
    let at = look_at_the_pole(night, random);
    night.sequence.pauses = vec![(at, random.between(40.0, 400.0))];
    night.clock_changes = vec![(at, random.one_of(&[60.0, 300.0, 3600.0]))];
}

fn pole_battery(night: &mut RandomNight, random: &mut Random) {
    pole_rolled(night, random);
    let (at, _) = night.sequence.rotated.unwrap();
    night.clock_changes = vec![(at, STARTS_AGAIN)];
}

/// Takes an ordinary lens with the pole in the picture or near it, and draws the frame that things happen before.
fn look_at_the_pole(night: &mut RandomNight, random: &mut Random) -> u32 {
    let sequence = &mut night.sequence;
    let focal_length = millimetres(random.one_of(&[14.0, 17.0, 24.0, 35.0, 50.0]));
    let far = random.one_of(&[0.0, 30.0, 60.0, 100.0, 200.0, 300.0]);
    let (right, down) = anywhere(random, far / focal_length);
    let size = (sequence.width, sequence.height);
    sequence.view = Some(View {
        north_pole: [right, down, 1.0],
        lens: lens(Projection::Rectilinear, focal_length, size),
    });
    sequence.stars = stars(300.0, focal_length, 0.02, random);
    any_but_the_first(sequence.frames, random)
}
