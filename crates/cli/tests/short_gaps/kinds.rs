//! The kinds of nights with short gaps. To add one, write what happens in it as a function, and give it a row
//! in [`KINDS`].

use made_up_sequences::Random;

use super::*;

/// Every version so far gets some of these nights wrong.
const KNOWN_LIMIT: Tested = Tested::OnlyInSearches("not all of them are right yet");

pub const KINDS: &[Kind<RandomNight>] = &[
    Kind {
        name: "narrow",
        what: "a wide angle, with gaps that are narrower than the trails",
        tested: Tested::Always,
        change: |_, _| {},
    },
    Kind {
        name: "wide",
        what: "a long lens, with gaps that are mostly wider than the stars",
        tested: Tested::Always,
        change: wide,
    },
    Kind {
        name: "noise",
        what: "noisy RAW photos, with gaps of any width",
        tested: Tested::Always,
        change: noise,
    },
    Kind {
        name: "dark-branches",
        what: "branches that are darker than the sky, with noise and gaps of any width",
        tested: Tested::Always,
        change: dark_branches,
    },
    Kind {
        name: "lit-branches",
        what: "the same with branches in the light of a lamp",
        tested: KNOWN_LIMIT,
        change: lit_branches,
    },
    Kind {
        name: "pale-branches",
        what: "the same with branches that are about as bright as the sky",
        tested: KNOWN_LIMIT,
        change: pale_branches,
    },
    Kind {
        name: "branches-on-land",
        what: "lit branches that begin right at land that is lit as much",
        tested: KNOWN_LIMIT,
        change: branches_on_land,
    },
    Kind {
        name: "lights-in-one-frame",
        what: "satellites and hot pixels in a single frame, many of them on trails",
        tested: Tested::Always,
        change: lights_in_one_frame,
    },
    Kind {
        name: "no-exposure-times",
        what: "photos that don't say how long they were exposed, with a dead time of up to 3 seconds, some of them with branches",
        tested: Tested::Always,
        change: no_exposure_times,
    },
    Kind {
        name: "long-rests",
        what: "a camera that rests nearly as long as it exposes",
        tested: KNOWN_LIMIT,
        change: long_rests,
    },
    Kind {
        name: "unknown-long-rests",
        what: "photos that don't say how long they were exposed, with a dead time of 5 to 20 seconds",
        tested: KNOWN_LIMIT,
        change: unknown_long_rests,
    },
    Kind {
        name: "much-noise",
        what: "photos with so much noise that faint trails drown in it",
        tested: KNOWN_LIMIT,
        change: much_noise,
    },
    Kind {
        name: "bright-land",
        what: "land that is many times as bright as the sky, with gaps of any width right above it",
        tested: KNOWN_LIMIT,
        change: bright_land,
    },
];

/// A sky through a wide angle, with a dead time of a few seconds.
pub fn clear_night(random: &mut Random) -> MadeUpSequence {
    let whole = MadeUpSequence::of_a_whole_sky();
    let view = whole.view.unwrap();
    MadeUpSequence {
        view: Some(View {
            north_pole: [random.between(-0.6, 0.6), random.between(-0.6, 0.2), 0.9],
            lens: Lens {
                focal_length: random.between(450.0, 900.0),
                ..view.lens
            },
        }),
        stars: Star::all_over_the_sky(1_600, 0.1, random.below(1_000_000)),
        frames: 14,
        exposure_seconds: random.between(150.0, 240.0),
        dead_seconds: random.between(2.0, 16.0),
        ..whole
    }
}

fn wide(night: &mut RandomNight, random: &mut Random) {
    let sequence = &mut night.sequence;
    let view = sequence.view.as_mut().unwrap();
    // Far from the pole, where stars move fast.
    view.north_pole = [random.between(0.7, 1.0), random.between(-0.5, 0.5), 0.25];
    let focal_length = random.between(2_500.0, 6_000.0);
    view.lens.focal_length = focal_length;
    // A longer lens sees less of the sky but fainter stars, and spreads their light along longer trails.
    let longer = focal_length / 3_000.0;
    let stars = 24_000.0 * longer.powi(2);
    let light = 0.3 * longer;
    sequence.stars = Star::all_over_the_sky(stars as u32, light, random.below(1_000_000));
    sequence.frames = 10;
    sequence.exposure_seconds = random.between(90.0, 130.0);
    sequence.dead_seconds = sequence.exposure_seconds * random.between(0.05, 0.33);
}

fn wide_or_narrow(night: &mut RandomNight, random: &mut Random) {
    if random.happens(0.7) {
        wide(night, random);
    }
}

fn noise(night: &mut RandomNight, random: &mut Random) {
    wide_or_narrow(night, random);
    night.sequence.camera = Camera {
        noise: random.between(15.0, 70.0),
        noise_of_light: random.between(5_000.0, 40_000.0),
        ..Camera::default()
    };
}

/// Land far below, and branches in front of the sky that have its light.
fn branches(night: &mut RandomNight, random: &mut Random, bright: f64) {
    const LAND: u32 = 700;
    const ABOVE_LAND: u32 = 60;
    noise(night, random);
    let sequence = &mut night.sequence;
    sequence.foreground = Some(Foreground {
        top: LAND,
        light: sequence.sky.map(|light| bright * light),
        rocks: 0.0,
    });
    let bottom = LAND - ABOVE_LAND;
    let apart = random.between(50.0, 110.0) as u32;
    let mut width = || 1 + random.below(4);
    let upright = (60..1140).step_by(apart as usize).map(|x| (x, width()));
    let mut walls: Vec<_> = upright
        .map(|(x, width)| Wall {
            columns: x..x + width,
            rows: 40..bottom,
            hole: None,
        })
        .collect();
    let level = (60..bottom).step_by(apart as usize).map(|y| (y, width()));
    walls.extend(level.map(|(y, width)| Wall {
        columns: 40..1160,
        rows: y..y + width,
        hole: None,
    }));
    sequence.walls = walls;
}

fn dark_branches(night: &mut RandomNight, random: &mut Random) {
    let bright = random.between(0.1, 0.65);
    branches(night, random, bright);
}

fn pale_branches(night: &mut RandomNight, random: &mut Random) {
    let bright = random.between(0.8, 1.5);
    branches(night, random, bright);
}

fn lit_branches(night: &mut RandomNight, random: &mut Random) {
    let bright = random.between(2.2, 5.0);
    branches(night, random, bright);
}

fn branches_on_land(night: &mut RandomNight, random: &mut Random) {
    lit_branches(night, random);
    let sequence = &mut night.sequence;
    let top = 300 + random.below(200);
    sequence.foreground.as_mut().unwrap().top = top;
    // Right above the land, and many of them, because few trails pass there.
    let branches = (60..1140).step_by(12);
    let branches = branches.map(|x| Wall {
        columns: x..x + 1 + random.below(4),
        rows: top - 40..top,
        hole: None,
    });
    sequence.walls = branches.collect();
}

fn lights_in_one_frame(night: &mut RandomNight, random: &mut Random) {
    wide(night, random);
    let sequence = &mut night.sequence;
    let frame = 1 + random.below(sequence.frames - 2);
    let middle = sequence.middle(frame);
    let mut lamps = Vec::new();
    for star in &sequence.stars {
        let moment = middle + random.between(-0.5, 0.5) * sequence.exposure_seconds;
        let (x, y) = sequence.star_position(star, moment);
        let is_inside = (0.0..f64::from(sequence.width)).contains(&x)
            && (0.0..f64::from(sequence.height)).contains(&y);
        if is_inside && random.happens(0.15) {
            let mut light = [0.0; 3];
            light[random.below(3) as usize] = random.between(0.05, 0.6);
            let light = if random.happens(0.3) { [0.6; 3] } else { light };
            lamps.push(Lamp {
                place: (x, y),
                light,
            });
        }
    }
    let (x, y) = (random.between(50.0, 400.0), random.between(50.0, 300.0));
    let steep = random.between(0.2, 1.0);
    lamps.extend((0..500).map(|step| Lamp {
        place: (x + 1.4 * f64::from(step), y + steep * f64::from(step)),
        light: [0.3; 3],
    }));
    sequence.lamps = lamps;
    sequence.lamps_lit = frame..frame + 1;
}

fn no_exposure_times(night: &mut RandomNight, random: &mut Random) {
    if random.happens(0.5) {
        dark_branches(night, random);
    } else {
        wide_or_narrow(night, random);
    }
    night.exposure_is_known = false;
    night.sequence.dead_seconds = random.between(1.0, 3.0);
}

fn long_rests(night: &mut RandomNight, random: &mut Random) {
    wide_or_narrow(night, random);
    let sequence = &mut night.sequence;
    sequence.dead_seconds = sequence.exposure_seconds * random.between(0.6, 0.95);
}

fn unknown_long_rests(night: &mut RandomNight, random: &mut Random) {
    wide_or_narrow(night, random);
    night.exposure_is_known = false;
    night.sequence.dead_seconds = random.between(5.0, 20.0);
}

fn much_noise(night: &mut RandomNight, random: &mut Random) {
    noise(night, random);
    night.sequence.camera.noise = random.between(150.0, 400.0);
}

fn bright_land(night: &mut RandomNight, random: &mut Random) {
    noise(night, random);
    let sequence = &mut night.sequence;
    let bright = random.between(8.0, 40.0);
    sequence.foreground = Some(Foreground {
        top: 300 + random.below(200),
        light: sequence.sky.map(|light| bright * light),
        rocks: 0.0,
    });
}
