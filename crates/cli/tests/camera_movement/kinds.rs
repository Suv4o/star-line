//! The kinds of nights with a camera that moves or stands still. To add one, write what happens in it as a function, and
//! give it a row in [`KINDS`].

use made_up_sequences::{Dusk, Fog, LightOnLand, Sea};

use super::*;

pub const KINDS: &[Kind<RandomNight>] = &[
    Kind {
        name: "steady",
        what: "a camera that stands still",
        tested: Tested::Always,
        change: |_, _| {},
    },
    Kind {
        name: "steady-weather",
        what: "a camera that stands still, with clouds, dusk, a torch and headlights",
        tested: Tested::Always,
        change: weather,
    },
    Kind {
        name: "bump",
        what: "one bump of up to 150 pixels",
        tested: Tested::Always,
        change: one_bump,
    },
    Kind {
        name: "bumps",
        what: "two to four bumps of up to 20 pixels",
        tested: Tested::Always,
        change: bumps,
    },
    Kind {
        name: "large-bumps",
        what: "one or two bumps of 20 to 90 pixels, about any axes",
        tested: Tested::Always,
        change: large_bumps,
    },
    Kind {
        name: "tiny-bumps",
        what: "bumps of about half a pixel",
        tested: Tested::Always,
        change: tiny_bumps,
    },
    Kind {
        name: "drift",
        what: "a tripod that sinks, all night or for a while",
        tested: Tested::Always,
        change: drift,
    },
    Kind {
        name: "drift-in-noise",
        what: "a tripod that sinks and may be bumped, in noisy photos, for 8 minutes to an hour and a half",
        tested: Tested::Always,
        change: drift_in_noise,
    },
    Kind {
        name: "drift-and-bumps",
        what: "a tripod that sinks and is bumped too",
        tested: Tested::Always,
        change: drift_and_bumps,
    },
    Kind {
        name: "moves-in-weather",
        what: "the same, with clouds, dusk, a torch and headlights",
        tested: Tested::Always,
        change: |night, random| {
            weather(night, random);
            drift_and_bumps(night, random);
        },
    },
    Kind {
        name: "road",
        what: "cars that light up all of the land in half of the frames, and a camera that moves in some nights",
        tested: Tested::Always,
        change: road,
    },
    Kind {
        name: "dusk-road",
        what: "the same after sunset, with land that hardly has any relief apart from its edge, in noisy photos",
        tested: Tested::Always,
        change: dusk_road,
    },
    Kind {
        name: "moonlight",
        what: "rocks in the moonlight, whose shadows turn slowly, half of the time with a camera that moves",
        tested: Tested::Always,
        change: moonlight,
    },
    Kind {
        name: "noise",
        what: "noisy RAW photos, upright or on their side, and a camera that moves in any way",
        tested: Tested::Always,
        change: noise,
    },
    Kind {
        name: "long-lens",
        what: "a long lens, through which a small turn moves the picture far",
        tested: Tested::Always,
        change: long_lens,
    },
    Kind {
        name: "fisheye",
        what: "a fisheye of any kind",
        tested: Tested::Always,
        change: fisheye,
    },
    Kind {
        name: "pause",
        what: "a pause to change the battery, and a bump in it",
        tested: Tested::Always,
        change: pause,
    },
    Kind {
        name: "few-frames",
        what: "5 to 12 frames, with a bump",
        tested: KNOWN_LIMIT,
        change: few_frames,
    },
    Kind {
        name: "little-land",
        what: "a strip of land that is up to 60 pixels high",
        tested: Tested::Always,
        change: little_land,
    },
    Kind {
        name: "trembles",
        what: "wind that turns the camera a little in some frames, and it comes back each time",
        tested: Tested::Always,
        change: trembles,
    },
    Kind {
        name: "springs-back",
        what: "a bump after which the camera comes back, but not quite",
        tested: Tested::Always,
        change: springs_back,
    },
    Kind {
        name: "pause-only",
        what: "a pause in which nobody bumps the camera",
        tested: Tested::Always,
        change: |night, random| {
            pause_somewhere(night, random);
        },
    },
    Kind {
        name: "hot-pixels",
        what: "land that is almost black, and hot pixels that stay where they are when the camera moves",
        tested: Tested::OnlyInSearches("a movement of about a pixel can stay"),
        change: hot_pixels,
    },
    Kind {
        name: "noisy-land",
        what: "land with little relief in very noisy photos, and a camera that moves in any way",
        tested: Tested::OnlyInSearches("where the camera was is only known to about a pixel"),
        change: noisy_land,
    },
    Kind {
        name: "blurred-land",
        what: "land that is out of focus, at dusk, and a camera that moves in any way",
        tested: Tested::OnlyInSearches("the more light, the further its blurred edge seems to go"),
        change: blurred_land,
    },
    Kind {
        name: "fog",
        what: "a bank of fog that creeps past dark land and changes its shape, half of the time with a camera that moves",
        tested: Tested::OnlyInSearches(
            "in front of almost black land, fog can hide or change a movement",
        ),
        change: fog,
    },
    Kind {
        name: "smooth-land",
        what: "a dune or a field of snow, on which nothing stands out",
        tested: Tested::Always,
        change: smooth_land,
    },
    Kind {
        name: "sea",
        what: "waves beside a headland",
        tested: Tested::Always,
        change: sea,
    },
    Kind {
        name: "tracker",
        what: "a camera on a star tracker that turns half as fast as the sky",
        tested: Tested::Always,
        change: tracker,
    },
    Kind {
        name: "long-night",
        what: "240 frames, in all of which the camera stands still",
        tested: Tested::OnlyInSearches("slow"),
        change: |night, random| {
            night.sequence.frames = 240;
            night.sequence.exposure_seconds = random.between(20.0, 60.0);
            weather(night, random);
        },
    },
];

/// So few frames don't show exactly what the lens does.
const KNOWN_LIMIT: Tested = Tested::OnlyInSearches("after a large bump, a pixel or two can stay");

const SKY: [f64; 3] = [0.010, 0.012, 0.020];

/// A clear night above rough hills, through a wide lens.
pub fn steady_night(random: &mut Random) -> RandomNight {
    let focal_length = random.between(400.0, 900.0);
    let frames = random.one_of(&[16, 24, 40, 60]);
    let mut night = RandomNight {
        sequence: MadeUpSequence {
            width: WIDTH,
            height: HEIGHT,
            view: Some(View {
                north_pole: [
                    random.between(-1.0, 1.0),
                    random.between(-1.0, 0.3),
                    random.between(-1.0, 1.0),
                ],
                lens: Lens {
                    projection: Projection::Rectilinear,
                    focal_length,
                    centre: (
                        450.0 + random.between(-4.0, 4.0),
                        300.0 + random.between(-4.0, 4.0),
                    ),
                    distortion: [random.between(-0.08, 0.08), random.between(-0.03, 0.03)],
                },
            }),
            sky: SKY,
            stars: stars(focal_length, random),
            frames,
            // An hour to an hour and a half
            exposure_seconds: random.between(3600.0, 5400.0) / f64::from(frames),
            dead_seconds: random.between(1.0, 5.0),
            ..Default::default()
        },
        file_type: FileType::Tiff16,
        may_be_unknown: false,
        said: Vec::new(),
    };
    let top = random.between(330.0, 500.0);
    paint_land(&mut night, top, random);
    night
}

/// About as many in the picture through any lens.
fn stars(focal_length: f64, random: &mut Random) -> Vec<Star> {
    let count = 2500.0 * (focal_length / 430.0).powi(2);
    Star::all_over_the_sky(count as u32, 0.02, random.below(1_000_000))
}

fn paint_land(night: &mut RandomNight, top: f64, random: &mut Random) {
    let bright = 10_f64.powf(random.between(-1.0, 0.2));
    let light = SKY.map(|light| bright * light);
    let waves = [random.between(40.0, 120.0), random.between(15.0, 40.0)];
    let (rough, size) = (random.between(0.2, 0.7), random.between(4.0, 15.0));
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint(light, 2.0, |x, y| {
        top + 15.0 * (x / waves[0]).sin() + 8.0 * (x / waves[1]).cos() - y
    });
    let trees = random.below(4);
    for _ in 0..trees {
        let foot = random.between(50.0, 850.0);
        let tip = (
            foot + random.between(-40.0, 40.0),
            top - random.between(30.0, 200.0),
        );
        land.stick(
            light,
            (foot, top + 20.0),
            tip,
            (random.between(3.0, 12.0), 2.0),
        );
    }
    land.roughen(rough, size, random);
    night.sequence.painted_land = Some(land);
    night.say(format!(
        "land {bright:.2} times the sky from row {top:.0}, {trees} trees, rough by {rough:.2} every {size:.0} px"
    ));
}

/// After it moved further than this, in pixels, a camera points at something else, and the engine may give up.
const FAR: f64 = 30.0;

/// Turns the camera about any axis so that the picture moves by so many pixels at its worst place.
fn turn(night: &mut RandomNight, between: [u32; 2], pixels: f64, random: &mut Random) {
    const SMALL: f64 = 0.01;
    let mut turn = CameraTurn {
        between,
        rotation: Rotation {
            axis: [0, 1, 2].map(|_| random.gaussian()),
            degrees: SMALL,
        },
    };
    let alone = MadeUpSequence {
        camera_turns: vec![turn],
        painted_land: None,
        stars: Vec::new(),
        ..night.sequence.clone()
    };
    turn.rotation.degrees = SMALL * pixels / moved(&alone, between[0], between[1]);
    night.may_be_unknown |= pixels > FAR;
    night.sequence.camera_turns.push(turn);
}

fn bump_somewhere(night: &mut RandomNight, pixels: f64, random: &mut Random) {
    let before = 1 + random.below(night.sequence.frames - 1);
    turn(night, [before - 1, before], pixels, random);
}

/// Small ones are as likely as large ones.
fn any_size(least: f64, most: f64, random: &mut Random) -> f64 {
    least * (most / least).powf(random.uniform())
}

fn one_bump(night: &mut RandomNight, random: &mut Random) {
    let pixels = any_size(1.0, 150.0, random);
    bump_somewhere(night, pixels, random);
}

fn bumps(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..2 + random.below(3) {
        let pixels = any_size(0.3, 20.0, random);
        bump_somewhere(night, pixels, random);
    }
}

fn large_bumps(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..1 + random.below(2) {
        let pixels = any_size(20.0, 90.0, random);
        bump_somewhere(night, pixels, random);
    }
}

fn tiny_bumps(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..1 + random.below(3) {
        let pixels = random.between(0.2, 1.2);
        bump_somewhere(night, pixels, random);
    }
}

fn drift(night: &mut RandomNight, random: &mut Random) {
    let last = night.sequence.frames - 1;
    let between = if random.happens(0.5) {
        [0, last]
    } else {
        let start = random.below(last / 2);
        [start, start + last / 2]
    };
    // Faster ones have tests of their own.
    let most = 0.35 * f64::from(between[1] - between[0]);
    let pixels = any_size(0.5, most, random);
    turn(night, between, pixels, random);
}

/// The stars hardly show such a movement from one frame to the next, least of all with the pole in the picture.
fn drift_in_noise(night: &mut RandomNight, random: &mut Random) {
    night.file_type = FileType::Raw;
    night.sequence.camera.noise = random.between(10.0, 40.0);
    night.sequence.camera.noise_of_light = 20_000.0;
    let seconds = 60.0 * any_size(8.0, 90.0, random);
    let every = 60.0_f64.min(seconds / f64::from(night.sequence.frames));
    night.sequence.frames = (seconds / every).min(70.0) as u32;
    night.sequence.exposure_seconds = seconds / f64::from(night.sequence.frames) - 2.0;
    night.sequence.dead_seconds = 2.0;
    if random.happens(0.5) {
        let [across, down] = [random.between(-0.4, 0.4), random.between(-0.4, 0.2)];
        let north_pole = [across, down, random.one_of(&[-1.0, 1.0])];
        night.sequence.view.as_mut().unwrap().north_pole = north_pole;
        night.say(format!("pole in the picture, {north_pole:.2?}"));
    }
    drift(night, random);
    if random.happens(0.3) {
        bump_somewhere(night, any_size(0.5, 20.0, random), random);
    }
}

fn drift_and_bumps(night: &mut RandomNight, random: &mut Random) {
    drift(night, random);
    for _ in 0..1 + random.below(2) {
        let pixels = any_size(0.5, 20.0, random);
        bump_somewhere(night, pixels, random);
    }
}

/// Stands still, or moves in any way.
fn any_movement(night: &mut RandomNight, random: &mut Random) {
    match random.below(4) {
        0 => {}
        1 => bumps(night, random),
        2 => drift(night, random),
        _ => drift_and_bumps(night, random),
    }
}

fn dusk(night: &mut RandomNight, random: &mut Random) {
    let halves_after = random.between(0.7, 5.0);
    let times = random.between(0.5, 30.0);
    night.say(format!(
        "dusk {times:.1} times the sky, halves after {halves_after:.1}"
    ));
    night.sequence.dusk = Some(Dusk {
        light: SKY.map(|light| times * light),
        halves_after,
    });
}

fn weather(night: &mut RandomNight, random: &mut Random) {
    let frames = night.sequence.frames;
    let some = |random: &mut Random| {
        let start = random.below(frames);
        start..(start + 1 + random.below(frames / 4)).min(frames)
    };
    for _ in 0..random.below(3) {
        let (frames, cover) = (some(random), random.between(0.2, 1.0));
        night.say(format!("clouds {cover:.1} in {frames:?}"));
        night.sequence.clouds.push(Clouds {
            frames,
            cover,
            light: [0.03, 0.025, 0.02],
        });
    }
    if random.happens(0.5) {
        dusk(night, random);
    }
    for _ in 0..random.below(3) {
        // A torch, or the headlights of a car far away
        let reach = if random.happens(0.5) {
            1e6
        } else {
            random.between(60.0, 500.0)
        };
        let place = (random.between(0.0, 900.0), random.between(400.0, 600.0));
        let times = any_size(0.3, 20.0, random);
        let frames: Vec<_> = (0..frames).filter(|_| random.happens(0.2)).collect();
        night.say(format!(
            "light {times:.1} times the sky at {:.0},{:.0} as far as {reach:.0} in {frames:?}",
            place.0, place.1
        ));
        let land = night.sequence.painted_land.as_mut().unwrap();
        land.lights.push(LightOnLand {
            frames,
            place,
            reach,
            light: SKY.map(|light| times * light),
        });
    }
}

/// Such light can be so much stronger than that of the sky that hardly anything of the land's relief is left.
fn road(night: &mut RandomNight, random: &mut Random) {
    let part = random.between(0.4, 0.7);
    let frames: Vec<_> = (0..night.sequence.frames)
        .filter(|_| random.happens(part))
        .collect();
    let times = any_size(3.0, 60.0, random);
    night.say(format!("cars {times:.0} times the sky in {frames:?}"));
    // Then fewer than half of the frames show the land as it usually is.
    night.may_be_unknown |= 2 * frames.len() > night.sequence.frames as usize;
    let land = night.sequence.painted_land.as_mut().unwrap();
    land.lights.push(LightOnLand {
        frames,
        place: (0.0, 0.0),
        reach: 1e6,
        light: SKY.map(|light| times * light),
    });
    if random.happens(0.5) {
        drift_and_bumps(night, random);
    }
}

/// In the headlights the land is brighter than the sky, and otherwise darker. So its edge is the other way around, and can
/// look as if it was somewhere else.
fn dusk_road(night: &mut RandomNight, random: &mut Random) {
    let bright = random.between(0.2, 0.6);
    let waves = [random.between(40.0, 120.0), random.between(8.0, 40.0)];
    let top = random.between(330.0, 500.0);
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint(SKY.map(|light| bright * light), 2.0, |x, y| {
        top + 8.0 * (x / waves[0]).sin() + 5.0 * (x / waves[1]).cos() - y
    });
    land.roughen(random.between(0.0, 0.1), random.between(4.0, 15.0), random);
    night.sequence.painted_land = Some(land);
    night.file_type = FileType::Raw;
    night.sequence.camera.noise = random.between(5.0, 30.0);
    night.sequence.camera.noise_of_light = random.between(5_000.0, 40_000.0);
    night.say(format!("land {bright:.2} times the sky from row {top:.0}"));
    dusk(night, random);
    road(night, random);
    // The land shows too little for more.
    night.may_be_unknown = true;
}

fn moonlight(night: &mut RandomNight, random: &mut Random) {
    let rocks = 10 + random.below(90);
    let (length, leaves) = (any_size(10.0, 100.0, random), random.between(0.2, 0.7));
    let minutes = (night.sequence.exposure_seconds + night.sequence.dead_seconds) / 60.0;
    let degrees = random.between(20.0, 160.0);
    let mut land = night.sequence.painted_land.take().unwrap();
    for _ in 0..rocks {
        let x = random.between(0.0, 900.0);
        let top = land.top_at(x);
        let foot = (x, random.between(top + 10.0, 600.0_f64.max(top + 11.0)));
        let size = any_size(3.0, 15.0, random);
        let light = SKY.map(|light| random.between(0.8, 2.5) * light);
        land.paint(light, 2.0, |x, y| {
            (x - foot.0).hypot((y - foot.1 + 0.6 * size) / 1.2) - size
        });
        land.shadows.push(Shadow {
            foot,
            degrees,
            // The moon goes on by a quarter of a degree in a minute.
            degrees_per_frame: 0.25 * minutes,
            length: length * size / 8.0,
            width: 1.3 * size,
            leaves,
        });
    }
    night.sequence.painted_land = Some(land);
    night.say(format!(
        "{rocks} rocks, shadows of about {length:.0} px that leave {leaves:.1} of the light, at {degrees:.0} degrees"
    ));
    if random.happens(0.5) {
        drift_and_bumps(night, random);
    }
}

fn noise(night: &mut RandomNight, random: &mut Random) {
    night.file_type = FileType::Raw;
    let camera = Camera {
        mosaic: random.one_of(&[Mosaic::Bayer, Mosaic::XTrans]),
        noise: random.between(5.0, 60.0),
        noise_of_light: random.between(5_000.0, 40_000.0),
        turned: vec![random.one_of(&[Turned::No, Turned::Left, Turned::Right, Turned::UpsideDown])],
        ..Camera::default()
    };
    night.say(format!(
        "{:?}, turned {:?}, noise {:.0}",
        camera.mosaic, camera.turned[0], camera.noise
    ));
    night.sequence.camera = camera;
    any_movement(night, random);
}

fn long_lens(night: &mut RandomNight, random: &mut Random) {
    let focal_length = random.between(1_500.0, 4_000.0);
    night.sequence.stars = stars(focal_length, random);
    let sequence = &mut night.sequence;
    sequence.view.as_mut().unwrap().lens.focal_length = focal_length;
    sequence.frames = 40;
    sequence.exposure_seconds = random.between(10.0, 40.0);
    sequence.dead_seconds = 1.0;
    any_movement(night, random);
}

fn fisheye(night: &mut RandomNight, random: &mut Random) {
    let focal_length = random.between(300.0, 500.0);
    night.sequence.stars = stars(focal_length, random);
    let lens = &mut night.sequence.view.as_mut().unwrap().lens;
    lens.focal_length = focal_length;
    lens.projection = random.one_of(&[
        Projection::Stereographic,
        Projection::Equidistant,
        Projection::Equisolid,
    ]);
    any_movement(night, random);
}

/// The frame after it.
fn pause_somewhere(night: &mut RandomNight, random: &mut Random) -> u32 {
    let frames = night.sequence.frames;
    let before = frames / 4 + random.below(frames / 2);
    let minutes = random.between(2.0, 20.0);
    night.say(format!("pause of {minutes:.0} min before frame {before}"));
    night.sequence.pauses = vec![(before, 60.0 * minutes)];
    before
}

fn pause(night: &mut RandomNight, random: &mut Random) {
    let before = pause_somewhere(night, random);
    let pixels = any_size(1.0, 60.0, random);
    turn(night, [before - 1, before], pixels, random);
}

fn few_frames(night: &mut RandomNight, random: &mut Random) {
    night.sequence.frames = 5 + random.below(8);
    night.sequence.exposure_seconds = random.between(100.0, 290.0);
    one_bump(night, random);
}

fn little_land(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    let top = f64::from(HEIGHT) - random.between(20.0, 60.0);
    paint_land(night, top, random);
    any_movement(night, random);
}

/// Turns the camera before a frame, and turns so large a part of that back before a later one.
fn turn_and_back(
    night: &mut RandomNight,
    [frame, later]: [u32; 2],
    pixels: f64,
    part: f64,
    random: &mut Random,
) {
    turn(night, [frame - 1, frame], pixels, random);
    let mut back = *night.sequence.camera_turns.last().unwrap();
    back.between = [later - 1, later];
    back.rotation.degrees *= -part;
    night.sequence.camera_turns.push(back);
}

fn trembles(night: &mut RandomNight, random: &mut Random) {
    let pixels = any_size(0.3, 5.0, random);
    let mut frame = 1 + random.below(3);
    while frame + 1 < night.sequence.frames {
        let pixels = pixels * random.between(0.3, 1.0);
        turn_and_back(night, [frame, frame + 1], pixels, 1.0, random);
        frame += 2 + random.below(6);
    }
}

fn springs_back(night: &mut RandomNight, random: &mut Random) {
    let frame = 1 + random.below(night.sequence.frames - 5);
    let later = frame + 1 + random.below(3);
    let (pixels, part) = (any_size(2.0, 25.0, random), random.between(0.7, 0.98));
    turn_and_back(night, [frame, later], pixels, part, random);
}

fn hot_pixels(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    night.file_type = FileType::Raw;
    let count = 200 + random.below(2_000);
    night.say(format!("{count} hot pixels on dark land"));
    night.sequence.hot_pixels = Some((count, random.between(0.05, 0.5)));
    night.sequence.camera.noise = random.between(5.0, 30.0);
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    let top = random.between(330.0, 500.0);
    land.paint(SKY.map(|light| 0.02 * light), 2.0, |x, y| {
        top + 15.0 * (x / 80.0).sin() - y
    });
    land.roughen(0.3, 8.0, random);
    night.sequence.painted_land = Some(land);
    any_movement(night, random);
}

/// Hills that are so many times as bright as the sky, with an edge that is blurred over so many pixels.
fn hills_with([bright, blurred, relief]: [f64; 3], night: &mut RandomNight, random: &mut Random) {
    let top = random.between(330.0, 500.0);
    let waves = random.between(50.0, 120.0);
    night.say(format!(
        "hills from row {top:.0}, {bright:.2} times the sky, blurred over {blurred:.0} px, relief {relief:.2}"
    ));
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint(SKY.map(|light| bright * light), blurred, |x, y| {
        top + 15.0 * (x / waves).sin() - y
    });
    land.roughen(relief, random.between(6.0, 12.0), random);
    night.sequence.painted_land = Some(land);
    night.file_type = FileType::Raw;
}

fn noisy_land(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    let bright = random.between(0.4, 1.2);
    let relief = random.between(0.05, 0.3);
    hills_with([bright, 2.0, relief], night, random);
    night.sequence.camera.noise = random.between(30.0, 120.0);
    night.sequence.camera.noise_of_light = 20_000.0;
    any_movement(night, random);
}

fn blurred_land(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    let blurred = random.between(3.0, 12.0);
    let relief = random.between(0.05, 0.3);
    hills_with([0.5, blurred, relief], night, random);
    night.sequence.camera.noise = 10.0;
    dusk(night, random);
    any_movement(night, random);
}

fn fog(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    let bright = random.between(0.02, 0.2);
    let relief = random.between(0.2, 0.5);
    hills_with([bright, 2.0, relief], night, random);
    night.sequence.camera.noise = random.between(2.0, 20.0);
    let height = f64::from(night.sequence.height);
    let times = random.between(0.5, 2.0);
    let minutes = any_size(2.0, 60.0, random);
    let seconds = night.sequence.exposure_seconds + night.sequence.dead_seconds;
    let fog = Fog {
        rows: height - random.between(60.0, 160.0)..height,
        step: any_size(0.1, 3.0, random) * random.one_of(&[-1.0, 1.0]),
        light: SKY.map(|light| times * light),
        wisps: random.between(8.0, 30.0),
        lives: 60.0 * minutes / seconds,
    };
    night.say(format!(
        "fog from row {:.0}, {times:.2} times the sky, wisps of {:.0} px that creep by {:.2} px a frame and live for {minutes:.0} minutes",
        fog.rows.start, fog.wisps, fog.step
    ));
    night.sequence.fog = Some(fog);
    if random.happens(0.5) {
        any_movement(night, random);
    }
}

fn smooth_land(night: &mut RandomNight, random: &mut Random) {
    night.may_be_unknown = true;
    let top = random.between(330.0, 500.0);
    let slope = random.between(-0.1, 0.1);
    let bright = random.between(0.1, 0.6);
    night.say(format!("smooth land, sloping by {slope:.2}"));
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint(SKY.map(|light| bright * light), 2.0, |x, y| {
        top + slope * (x - 450.0) - y
    });
    night.sequence.painted_land = Some(land);
    any_movement(night, random);
}

fn sea(night: &mut RandomNight, random: &mut Random) {
    let top = random.between(360.0, 460.0);
    let (shore, waves) = (random.between(250.0, 650.0), random.between(0.1, 0.6));
    night.say(format!(
        "sea right of column {shore:.0}, waves of {waves:.2}"
    ));
    night.sequence.sea = Some(Sea {
        top: top as u32 + 20,
        waves,
    });
    let bright = random.between(0.1, 0.8);
    let mut land = PaintedLand::new(WIDTH, HEIGHT);
    land.paint(SKY.map(|light| bright * light), 2.0, |x, y| {
        let ridge = top + 15.0 * (x / 60.0).sin() - y;
        ridge.min(shore + 20.0 * (y / 25.0).sin() - x)
    });
    land.roughen(random.between(0.2, 0.7), random.between(4.0, 15.0), random);
    night.sequence.painted_land = Some(land);
    any_movement(night, random);
}

/// If it turned as fast as the sky, there would be no trails, and nothing to stack.
fn tracker(night: &mut RandomNight, _: &mut Random) {
    night.may_be_unknown = true;
    let sequence = &mut night.sequence;
    let seconds =
        f64::from(sequence.frames - 1) * (sequence.exposure_seconds + sequence.dead_seconds);
    let turn = CameraTurn {
        between: [0, sequence.frames - 1],
        rotation: Rotation {
            axis: sequence.view.as_ref().unwrap().north_pole,
            degrees: 0.5 * 360.0 / 86_164.0 * seconds,
        },
    };
    sequence.camera_turns.push(turn);
    night.say("turns half as fast as the sky".to_owned());
}
