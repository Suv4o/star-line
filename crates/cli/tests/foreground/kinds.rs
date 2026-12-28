//! The kinds of nights with land. To add one, write what happens in it as a function, and give it a row in [`KINDS`].

use std::f64::consts::{FRAC_PI_2, TAU};

use made_up_sequences::{Clouds, LightOnLand, MovingGlow};

use super::*;

/// Every version so far gets some of these nights wrong.
const KNOWN_LIMIT: Tested = Tested::OnlyInSearches("not all of them are right yet");

pub const KINDS: &[Kind<RandomNight>] = &[
    Kind {
        name: "masts",
        what: "thin and thick masts that lean, darker than the sky or nearly as bright",
        tested: Tested::Always,
        change: masts,
    },
    Kind {
        name: "wires",
        what: "wires that hang between masts",
        tested: Tested::Always,
        change: wires,
    },
    Kind {
        name: "trees",
        what: "bare trees with branches down to a pixel and a half",
        tested: Tested::Always,
        change: trees,
    },
    Kind {
        name: "windows",
        what: "houses with windows of all sizes through which the sky shows",
        tested: KNOWN_LIMIT,
        change: windows,
    },
    Kind {
        name: "ruin",
        what: "windows deep inside a wide ruin",
        tested: Tested::Always,
        change: ruin,
    },
    Kind {
        name: "pale-stones",
        what: "stones as bright as the sky, on dark land or in the shade",
        tested: KNOWN_LIMIT,
        change: pale_stones,
    },
    Kind {
        name: "sea",
        what: "a sea with the light of the sky, and a shore in front of it",
        tested: KNOWN_LIMIT,
        change: sea,
    },
    Kind {
        name: "dark-sea",
        what: "the same in a very dark night",
        tested: KNOWN_LIMIT,
        change: dark_sea,
    },
    Kind {
        name: "soft-land",
        what: "land so far out of focus that its border is up to 50 pixels wide",
        tested: Tested::Always,
        change: soft_land,
    },
    Kind {
        name: "glows",
        what: "towns and pieces of the Milky Way",
        tested: Tested::Always,
        change: glows,
    },
    Kind {
        name: "gaps",
        what: "dark sky between bright glows, sometimes with a mast in it",
        tested: Tested::Always,
        change: gaps,
    },
    Kind {
        name: "dark-clouds",
        what: "small dark clouds that stay where they are",
        tested: Tested::Always,
        change: dark_clouds,
    },
    Kind {
        name: "moon",
        what: "the light around the moon, which moves past masts",
        tested: KNOWN_LIMIT,
        change: moon,
    },
    Kind {
        name: "lamps-on-masts",
        what: "masts with bright lamps on them",
        tested: KNOWN_LIMIT,
        change: lamps_on_masts,
    },
    Kind {
        name: "far-lamps",
        what: "small bright lamps, far away or on masts too thin to see",
        tested: Tested::Always,
        change: far_lamps,
    },
    Kind {
        name: "lit-walls",
        what: "walls with windows, and lamps that shine on the wall beside them",
        tested: KNOWN_LIMIT,
        change: lit_walls,
    },
    Kind {
        name: "lit-land",
        what: "lamps that light up the land a little below the skyline",
        tested: Tested::Always,
        change: lit_land,
    },
    Kind {
        name: "torch",
        what: "a torch that lights up a part of the land in some frames",
        tested: Tested::Always,
        change: torch,
    },
    Kind {
        name: "road",
        what: "headlights on all of the land, in up to 72% of the frames",
        tested: Tested::Always,
        change: road,
    },
    Kind {
        name: "short-road",
        what: "the same in a night of 3 to 12 frames",
        tested: Tested::Always,
        change: short_road,
    },
    Kind {
        name: "many-strengths",
        what: "light on the land that is as strong as it likes in each frame",
        tested: Tested::Always,
        change: many_strengths,
    },
    Kind {
        name: "dusk",
        what: "a sequence that starts in the dusk, short or long",
        tested: Tested::Always,
        change: dusk,
    },
    Kind {
        name: "dusk-road",
        what: "dusk, and headlights on the land",
        tested: KNOWN_LIMIT,
        change: dusk_road,
    },
    Kind {
        name: "veiled-town",
        what: "the glow of a town that thin clouds make brighter in some frames",
        tested: Tested::Always,
        change: veiled_town,
    },
    Kind {
        name: "dim-frame",
        what: "3 to 6 frames, one of them through thin clouds",
        tested: KNOWN_LIMIT,
        change: dim_frame,
    },
    Kind {
        name: "settings",
        what: "nearly black land, another ISO partway, and a camera that is a little off about black",
        tested: KNOWN_LIMIT,
        change: settings,
    },
    Kind {
        name: "moonrise",
        what: "the moon rises, and the photographer changes the ISO",
        tested: Tested::Always,
        change: moonrise,
    },
    Kind {
        name: "notches",
        what: "deep notches in the land, and a sky that is brighter in some frames",
        tested: KNOWN_LIMIT,
        change: notches,
    },
    Kind {
        name: "bright-windows",
        what: "windows deep inside a ruin, and a sky that is brighter in some frames",
        tested: KNOWN_LIMIT,
        change: bright_windows,
    },
    Kind {
        name: "pale-ruin",
        what: "the same in walls that are about as bright as the sky",
        tested: KNOWN_LIMIT,
        change: pale_ruin,
    },
    Kind {
        name: "moonlit-clouds",
        what: "clouds that pass after the moon has risen",
        tested: KNOWN_LIMIT,
        change: moonlit_clouds,
    },
    Kind {
        name: "hazy-clouds",
        what: "such clouds between towers, where haze makes the sky darker or brighter",
        tested: KNOWN_LIMIT,
        change: hazy_clouds,
    },
    Kind {
        name: "ship",
        what: "a ship that passes behind walls after the moon has risen",
        tested: KNOWN_LIMIT,
        change: ship,
    },
    Kind {
        name: "everything",
        what: "several of these at once",
        tested: KNOWN_LIMIT,
        change: everything,
    },
];

const WIDTH: f64 = 1200.0;

/// Land with rocks below a sky full of stars, and a camera with as much noise as a real one.
pub fn clear_night(random: &mut Random) -> RandomNight {
    // A sky far from any town is several times as dark as one near a town.
    let darker = if random.happens(0.4) {
        random.between(1.0, 4.0)
    } else {
        1.0
    };
    let sky = [(0.008, 0.014), (0.010, 0.014), (0.012, 0.022)]
        .map(|(least, most)| random.between(least, most) / darker);
    let stars = random.one_of(&[2000, 3000, 6000]);
    let faintest = random.between(0.012, 0.03) / darker.sqrt();
    let night = MadeUpSequence {
        sky,
        frames: 10 + random.below(30),
        stars: Star::all_over_the_sky(stars, faintest, random.below(1000)),
        camera: Camera {
            noise: random.between(8.0, 22.0),
            noise_of_light: random.between(50_000.0, 120_000.0),
            ..Default::default()
        },
        painted_land: Some(PaintedLand::new(1200, 800)),
        ..MadeUpSequence::of_a_whole_sky()
    };
    let mut night = RandomNight {
        said: vec![format!(
            "{} frames, {stars} stars, sky {:.4}",
            night.frames,
            sky.iter().sum::<f64>() / 3.0
        )],
        sequence: night,
    };
    let light = random.between(0.15, 0.6);
    night.paint_land(light, random.between(480.0, 680.0), 1.0, random);
    night
}

impl RandomNight {
    /// How bright the sky is, all colours together.
    fn brightness(&self) -> f64 {
        self.sequence.sky.iter().sum::<f64>() / 3.0
    }

    /// The light of something without a colour of its own, as a part of the sky's.
    fn like_the_sky(&self, part: f64) -> [f64; 3] {
        self.sequence.sky.map(|light| part * light)
    }

    /// The yellow light of a lamp, so many times as bright as the sky.
    fn lamp_light(&self, times: f64) -> [f64; 3] {
        [1.0, 0.85, 0.65].map(|part| part * times * self.brightness())
    }

    /// Paints new land, with rocks along its top, over nothing.
    fn paint_land(&mut self, light: f64, top: f64, soft: f64, random: &mut Random) {
        let tint = [random.between(0.8, 1.3), 1.0, random.between(0.5, 1.0)];
        let own = tint.map(|tint| tint * light * self.brightness());
        let rocks = random.between(0.0, 110.0);
        let waves: Vec<_> = (0..7)
            .map(|number| {
                let height = random.between(0.3, 0.55) * 0.55_f64.powi(number);
                let length = 900.0 * 0.45_f64.powi(number) * random.between(0.8, 1.2);
                (height, length, random.between(0.0, TAU))
            })
            .collect();
        let ridge = move |x: f64| {
            let wave = |(height, length, start): &(f64, f64, f64)| {
                height * (x * TAU / length + start).sin().abs()
            };
            top - rocks * waves.iter().map(wave).sum::<f64>()
        };
        let mut painted_land = PaintedLand::new(1200, 800);
        painted_land.paint(own, soft, move |x, y| ridge(x) - y);
        self.sequence.painted_land = Some(painted_land);
        self.say(format!(
            "land {light:.2} from row {top:.0}, rocks {rocks:.0}"
        ));
    }

    fn top_of_land(&mut self, x: f64) -> f64 {
        self.land().top_at(x)
    }

    /// Puts up a mast, and says where its top is.
    fn put_up_mast(
        &mut self,
        x: f64,
        height: f64,
        lean: f64,
        width: f64,
        light: f64,
    ) -> (f64, f64) {
        let land = self.top_of_land(x);
        let height = height.min(land - 20.0);
        let top = (x + lean * height, land - height);
        let own = self.like_the_sky(light);
        let foot = (x, land + 10.0);
        self.land().stick(own, foot, top, (width, 0.8 * width));
        self.say(format!(
            "mast at {x:.0} to {:.0},{:.0}, {width:.1} wide, light {light:.2}",
            top.0, top.1
        ));
        top
    }

    /// Builds a wall that stands on the land with its whole foot, and says where the land is in its middle.
    fn build_wall(&mut self, x: f64, half: f64, height: f64, light: [f64; 3]) -> f64 {
        let land = self.top_of_land(x);
        let below = (-10..=10).map(|part| self.top_of_land(x + f64::from(part) / 10.0 * half));
        let foot = below.fold(land, f64::max) + 5.0;
        self.land().paint(light, 1.0, |right, down| {
            let beside = (right - x).abs() - half;
            beside.max(land - height - down).max(down - foot)
        });
        self.say(format!("wall at {x:.0}, {:.0} x {height:.0}", 2.0 * half));
        land
    }

    /// Cuts a window into the land: a round one, an arch, a crack or a rectangle.
    fn cut_window(&mut self, middle: (f64, f64), half: (f64, f64), random: &mut Random) {
        #[derive(Clone, Copy, Debug)]
        enum Shape {
            Round,
            Arched,
            Narrow,
            Square,
        }
        let shapes = [Shape::Round, Shape::Arched, Shape::Narrow, Shape::Square];
        let shape = random.one_of(&shapes);
        self.land().cut(|x, y| {
            let (right, down) = (x - middle.0, y - middle.1);
            let round = ((right / half.0).hypot(down / half.1) - 1.0) * half.0.min(half.1);
            let square = (right.abs() - half.0).max(down.abs() - half.1);
            match shape {
                Shape::Round => round,
                Shape::Arched if down < 0.0 => round,
                Shape::Narrow => {
                    let half_there = 0.35 * half.0 * (1.0 - (down / half.1).abs());
                    (right.abs() - half_there).max(square)
                }
                Shape::Arched | Shape::Square => square,
            }
        });
        let (wide, high) = (2.0 * half.0, 2.0 * half.1);
        self.say(format!(
            "{shape:?} window at {:.0},{:.0}, {wide:.0} x {high:.0}",
            middle.0, middle.1
        ));
    }

    fn glow(&mut self, place: (f64, f64), reach: (f64, f64), times: f64) {
        let light = self.lamp_light(times);
        self.sequence.glows.push(Glow {
            place,
            reach,
            light,
            turns: false,
        });
        self.say(format!(
            "glow at {:.0},{:.0}, {:.0} x {:.0}, {times:.1} times the sky",
            place.0, place.1, reach.0, reach.1
        ));
    }

    /// Lights up the land in some frames: `strengths` has a frame and how many times the sky's light it is.
    fn light_up_in(&mut self, place: (f64, f64), reach: f64, strengths: &[(u32, f64)]) {
        for (frame, times) in strengths {
            let light = self.lamp_light(*times);
            let frames = vec![*frame];
            self.land().lights.push(LightOnLand {
                frames,
                place,
                reach,
                light,
            });
        }
        let said: Vec<_> = strengths
            .iter()
            .map(|(frame, times)| format!("{frame}: {times:.1}"))
            .collect();
        self.say(format!(
            "lit around {:.0},{:.0}, {reach:.0}, in {}",
            place.0,
            place.1,
            said.join(" ")
        ));
    }

    fn set_frames(&mut self, frames: u32) {
        self.sequence.frames = frames;
        self.say(format!("{frames} frames instead"));
    }

    /// Some of the frames, spread over the night by chance. At least one stays out.
    fn some_frames(&self, part: f64, random: &mut Random) -> Vec<u32> {
        let mut all: Vec<_> = (0..self.sequence.frames).collect();
        for last in (1..all.len()).rev() {
            all.swap(last, random.below(last as u32 + 1) as usize);
        }
        all.truncate((part * all.len() as f64) as usize);
        all
    }
}

fn masts(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..3 + random.below(4) {
        let width = if random.happens(0.5) {
            random.between(2.0, 6.0)
        } else {
            random.between(6.0, 24.0)
        };
        let (x, height) = (random.between(30.0, 1170.0), random.between(60.0, 380.0));
        let (lean, light) = (random.between(-0.3, 0.3), random.between(0.15, 0.7));
        night.put_up_mast(x, height, lean, width, light);
    }
}

fn wires(night: &mut RandomNight, random: &mut Random) {
    let mut last: Option<(f64, f64)> = None;
    for number in 0..4 {
        let x = 80.0 + 340.0 * f64::from(number) + random.between(-50.0, 50.0);
        let top = night.put_up_mast(x, random.between(120.0, 330.0), 0.0, 6.0, 0.3);
        if let Some(from) = last {
            const PIECES: u32 = 12;
            let (width, hangs) = (random.between(1.0, 3.5), random.between(5.0, 60.0));
            let place = |piece: u32| {
                let part = f64::from(piece) / f64::from(PIECES);
                let down = hangs * 4.0 * part * (1.0 - part);
                (
                    from.0 + part * (top.0 - from.0),
                    from.1 + part * (top.1 - from.1) + down,
                )
            };
            let own = night.like_the_sky(0.3);
            for piece in 0..PIECES {
                night
                    .land()
                    .stick(own, place(piece), place(piece + 1), (width, width));
            }
            night.say(format!("wire {width:.1} wide"));
        }
        last = Some(top);
    }
}

fn trees(night: &mut RandomNight, random: &mut Random) {
    /// One branch and all that grows out of it.
    fn grow(
        branches: &mut Vec<[(f64, f64); 3]>,
        random: &mut Random,
        from: (f64, f64),
        angle: f64,
        (length, width): (f64, f64),
    ) {
        const THINNEST: f64 = 1.5;
        if width < THINNEST || length < 6.0 {
            return;
        }
        let to = (from.0 + length * angle.cos(), from.1 - length * angle.sin());
        branches.push([from, to, (width, 0.75 * width)]);
        for _ in 0..2 + random.below(2) {
            let angle = angle + random.between(-0.8, 0.8);
            let size = (
                length * random.between(0.6, 0.85),
                width * random.between(0.5, 0.7),
            );
            grow(branches, random, to, angle, size);
        }
    }
    for _ in 0..1 + random.below(2) {
        let (x, light) = (random.between(150.0, 1050.0), random.between(0.15, 0.6));
        let size = (random.between(60.0, 140.0), random.between(8.0, 20.0));
        let foot = (x, night.top_of_land(x) + 5.0);
        let mut branches = Vec::new();
        grow(&mut branches, random, foot, FRAC_PI_2, size);
        let own = night.like_the_sky(light);
        for [from, to, widths] in &branches {
            night.land().stick(own, *from, *to, *widths);
        }
        night.say(format!(
            "tree at {x:.0} with {} branches, light {light:.2}",
            branches.len()
        ));
    }
}

fn windows(night: &mut RandomNight, random: &mut Random) {
    for number in 0..3 {
        let x = 200.0 + 400.0 * f64::from(number) + random.between(-40.0, 40.0);
        let (half, height) = (random.between(60.0, 150.0), random.between(100.0, 250.0));
        let own = night.like_the_sky(random.between(0.15, 0.6));
        let land = night.build_wall(x, half, height, own);
        for side in [-0.5, 0.5] {
            let place = (x + side * half, land - random.between(0.3, 0.7) * height);
            let size = (random.between(4.0, 0.4 * half), random.between(4.0, 35.0));
            night.cut_window(place, size, random);
        }
    }
}

fn ruin(night: &mut RandomNight, random: &mut Random) {
    ruin_as_bright(night, 0.15..0.5, random);
}

/// `light` is that of the walls, as parts of the sky's.
fn ruin_as_bright(night: &mut RandomNight, light: Range<f64>, random: &mut Random) {
    let (x, half) = (random.between(450.0, 750.0), random.between(230.0, 400.0));
    let height = random.between(250.0, 400.0);
    let own = night.like_the_sky(random.between(light.start, light.end));
    let land = night.build_wall(x, half, height, own);
    for number in 0..5 {
        let side = -0.7 + 0.35 * f64::from(number) + random.between(-0.05, 0.05);
        let place = (x + side * half, land - random.between(0.4, 0.8) * height);
        let size = (random.between(4.0, 32.0), random.between(4.0, 32.0));
        night.cut_window(place, size, random);
    }
}

fn pale_stones(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..3 + random.below(5) {
        let x = random.between(60.0, 1140.0);
        let (wide, high) = (random.between(5.0, 45.0), random.between(4.0, 25.0));
        let y = night.top_of_land(x) + random.between(20.0, 120.0);
        let light = random.between(0.85, 1.3);
        let is_outside = |x: f64, y: f64, more: f64| {
            move |right: f64, down: f64| {
                ((right - x).abs() - wide - more).max((down - y).abs() - high - more)
            }
        };
        if random.happens(0.5) {
            let shade = night.like_the_sky(0.15);
            night.land().paint(shade, 1.0, is_outside(x - 6.0, y, 6.0));
        }
        let own = night.like_the_sky(light);
        night.land().paint(own, 1.0, is_outside(x, y, 0.0));
        night.say(format!(
            "stone at {x:.0},{y:.0}, {:.0} x {:.0}, light {light:.2}",
            2.0 * wide,
            2.0 * high
        ));
    }
}

fn sea(night: &mut RandomNight, random: &mut Random) {
    let (horizon, shore) = (random.between(430.0, 560.0), random.between(60.0, 180.0));
    let waves = random.between(0.25, 0.6);
    night.paint_land(random.between(0.15, 0.6), horizon + shore, 1.0, random);
    night.sequence.sea = Some(Sea {
        top: horizon as u32,
        waves,
    });
    night.say(format!("sea from row {horizon:.0}, waves {waves:.2}"));
    if random.happens(0.6) {
        let (x, half) = (random.between(100.0, 1000.0), random.between(30.0, 200.0));
        let height = random.between(10.0, 80.0);
        let own = night.like_the_sky(0.3);
        night.land().paint(own, 1.0, |right, down| {
            let part = (right - x) / half;
            let top = horizon - height * (1.0 - part * part).max(0.0);
            (top - down)
                .max((right - x).abs() - half)
                .max(down - horizon - 4.0)
        });
        night.say(format!("island at {x:.0}, {:.0} x {height:.0}", 2.0 * half));
    }
}

fn dark_sea(night: &mut RandomNight, random: &mut Random) {
    let darker = random.between(1.5, 5.0);
    night.sequence.sky = night.sequence.sky.map(|light| light / darker);
    night.say(format!("{darker:.1} times as dark"));
    sea(night, random);
}

fn soft_land(night: &mut RandomNight, random: &mut Random) {
    let soft = random.between(6.0, 50.0);
    let top = random.between(480.0, 650.0);
    night.paint_land(random.between(0.15, 0.6), top, soft, random);
    night.say(format!("its border is {soft:.0} wide"));
}

fn glows(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..1 + random.below(3) {
        let x = random.between(0.0, WIDTH);
        let times = random.between(0.3, 4.0);
        if random.happens(0.5) {
            let reach = (random.between(60.0, 400.0), random.between(30.0, 130.0));
            let y = night.top_of_land(x) - random.between(-40.0, 40.0);
            night.glow((x, y), reach, times);
        } else {
            let reach = (random.between(60.0, 250.0), random.between(60.0, 250.0));
            night.glow((x, random.between(0.0, 400.0)), reach, times);
        }
    }
}

fn gaps(night: &mut RandomNight, random: &mut Random) {
    let reach = random.between(50.0, 130.0);
    let step = reach * random.between(2.6, 4.2);
    let first = random.between(100.0, 1100.0 - step);
    let y = night.top_of_land(first) - random.between(60.0, 300.0);
    let times = random.between(0.6, 5.0);
    for x in [first, first + step] {
        let times = times * random.between(0.8, 1.25);
        night.glow((x, y), (reach, random.between(120.0, 300.0)), times);
    }
    if random.happens(0.5) {
        let x = first + step * random.between(0.35, 0.65);
        let (height, width) = (random.between(150.0, 380.0), random.between(3.0, 12.0));
        night.put_up_mast(x, height, 0.0, width, random.between(0.2, 0.6));
    }
}

fn dark_clouds(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..1 + random.below(4) {
        let place = (random.between(100.0, 1100.0), random.between(80.0, 330.0));
        let reach = (random.between(20.0, 130.0), random.between(9.0, 40.0));
        let takes = random.between(0.1, 0.6);
        let light = night.like_the_sky(-takes);
        night.sequence.glows.push(Glow {
            place,
            reach,
            light,
            turns: false,
        });
        night.say(format!(
            "cloud at {:.0},{:.0}, {:.0} x {:.0}, takes {takes:.2} of the light",
            place.0, place.1, reach.0, reach.1
        ));
    }
}

fn moon(night: &mut RandomNight, random: &mut Random) {
    let reach = random.between(30.0, 160.0);
    let times = 10_f64.powf(random.between(0.0, 1.5));
    let frames = night.sequence.frames;
    let moves = random.between(50.0, 500.0);
    let place = (
        random.between(100.0, 1100.0) - moves / 2.0,
        random.between(60.0, 450.0),
    );
    let glow = Glow {
        place,
        reach: (reach, reach),
        light: night.like_the_sky(times),
        turns: false,
    };
    let step = (moves / f64::from(frames), 0.0);
    let strengths = vec![1.0; frames as usize];
    night.sequence.moving_glows.push(MovingGlow {
        glow,
        step,
        strengths,
    });
    night.say(format!(
        "moon at {:.0},{:.0}, reaches {reach:.0}, {times:.1} times the sky, moves {moves:.0}",
        place.0, place.1
    ));
    for x in [250.0, 600.0, 950.0] {
        let (height, lean) = (random.between(100.0, 330.0), random.between(-0.2, 0.2));
        night.put_up_mast(
            x,
            height,
            lean,
            random.between(3.0, 18.0),
            random.between(0.2, 0.6),
        );
    }
}

fn lamps_on_masts(night: &mut RandomNight, random: &mut Random) {
    for number in 0..5 {
        let x = 130.0 + 230.0 * f64::from(number);
        let (height, lean) = (random.between(100.0, 330.0), random.between(-0.2, 0.2));
        let (width, light) = (random.between(3.0, 18.0), random.between(0.2, 0.7));
        let top = night.put_up_mast(x, height, lean, width, light);
        if random.happens(0.7) {
            let (reach, times) = (
                random.between(2.0, 14.0),
                10_f64.powf(random.between(0.0, 2.0)),
            );
            let light = night.lamp_light(times);
            night.land().light_up(top, reach, light);
            night.glow(top, (reach, reach), times);
        }
    }
}

fn far_lamps(night: &mut RandomNight, random: &mut Random) {
    for number in 0..6 {
        let x = 100.0 + 200.0 * f64::from(number) + random.between(-60.0, 60.0);
        let y = night.top_of_land(x) - random.between(50.0, 400.0);
        let (reach, times) = (
            random.between(3.0, 16.0),
            10_f64.powf(random.between(1.0, 2.0)),
        );
        night.glow((x, y), (reach, reach), times);
    }
}

fn lit_walls(night: &mut RandomNight, random: &mut Random) {
    for number in 0..3 {
        let x = 200.0 + 400.0 * f64::from(number);
        let (half, height) = (random.between(80.0, 150.0), random.between(140.0, 260.0));
        let own = night.like_the_sky(random.between(0.15, 0.6));
        let land = night.build_wall(x, half, height, own);
        for _ in 0..1 + random.below(2) {
            let side = random.between(-1.0, 1.0);
            let place = (x + side * half, land - random.between(0.0, 0.9) * height);
            let (reach, times) = (
                random.between(8.0, 60.0),
                10_f64.powf(random.between(0.0, 1.5)),
            );
            let light = night.lamp_light(times);
            night.land().light_up(place, reach, light);
            night.say(format!(
                "lamp at {:.0},{:.0}, {reach:.0}, {times:.1} times the sky",
                place.0, place.1
            ));
        }
        for side in [-0.5, 0.5] {
            let place = (x + side * half, land - random.between(0.3, 0.7) * height);
            let size = (random.between(5.0, 30.0), random.between(6.0, 36.0));
            night.cut_window(place, size, random);
        }
    }
}

fn lit_land(night: &mut RandomNight, random: &mut Random) {
    for _ in 0..3 + random.below(4) {
        let x = random.between(60.0, 1140.0);
        let place = (x, night.top_of_land(x) + random.between(20.0, 110.0));
        let (reach, times) = (
            random.between(5.0, 40.0),
            10_f64.powf(random.between(0.3, 2.0)),
        );
        let light = night.lamp_light(times);
        night.land().light_up(place, reach, light);
        night.say(format!(
            "lamp at {x:.0},{:.0}, {reach:.0}, {times:.1} times the sky",
            place.1
        ));
    }
}

/// Everything is as bright this far from the light.
const ALL_OF_THE_LAND: f64 = 1e6;

fn torch(night: &mut RandomNight, random: &mut Random) {
    let place = (random.between(0.0, WIDTH), random.between(550.0, 800.0));
    let times = 10_f64.powf(random.between(-0.7, 1.2));
    let frames = night.some_frames(random.between(0.1, 0.6), random);
    let strengths: Vec<_> = frames.into_iter().map(|frame| (frame, times)).collect();
    night.light_up_in(place, random.between(60.0, 700.0), &strengths);
}

fn road(night: &mut RandomNight, random: &mut Random) {
    let times = random.between(0.2, 10.0);
    let frames = night.some_frames(random.between(0.4, 0.72), random);
    let strengths: Vec<_> = frames.into_iter().map(|frame| (frame, times)).collect();
    night.light_up_in((0.0, 0.0), ALL_OF_THE_LAND, &strengths);
}

fn short_road(night: &mut RandomNight, random: &mut Random) {
    night.set_frames(3 + random.below(10));
    road(night, random);
}

fn many_strengths(night: &mut RandomNight, random: &mut Random) {
    night.set_frames(random.one_of(&[5, 8, 16, 24, 40]));
    let (least, most) = (random.between(0.02, 0.2), random.between(0.4, 5.0));
    let frames = night.some_frames(random.between(0.4, 0.72), random);
    let strengths: Vec<_> = frames
        .into_iter()
        .map(|frame| (frame, least * (most / least).powf(random.uniform())))
        .collect();
    let place = (random.between(0.0, WIDTH), random.between(550.0, 800.0));
    let reach = if random.happens(0.5) {
        ALL_OF_THE_LAND
    } else {
        random.between(150.0, 700.0)
    };
    night.light_up_in(place, reach, &strengths);
}

fn dusk(night: &mut RandomNight, random: &mut Random) {
    night.set_frames(random.one_of(&[5, 6, 8, 12, 16, 24, 40]));
    let halves_after = random.between(0.7, 5.0);
    let times = random.between(0.5, 30.0);
    let light = night.like_the_sky(times);
    night.sequence.dusk = Some(Dusk {
        light,
        halves_after,
    });
    night.say(format!(
        "dusk {times:.1} times the sky, halves after {halves_after:.1}"
    ));
}

fn dusk_road(night: &mut RandomNight, random: &mut Random) {
    dusk(night, random);
    road(night, random);
}

fn veiled_town(night: &mut RandomNight, random: &mut Random) {
    let x = random.between(100.0, 1100.0);
    let place = (x, night.top_of_land(x) - random.between(0.0, 80.0));
    let reach = (random.between(100.0, 500.0), random.between(60.0, 200.0));
    let times = random.between(1.0, 4.0);
    night.glow(place, reach, times);
    let brighter = random.between(0.05, 0.3);
    let veiled = night.some_frames(random.between(0.4, 0.75), random);
    let strengths = (0..night.sequence.frames)
        .map(|frame| f64::from(u8::from(veiled.contains(&frame))))
        .collect();
    let light = night.lamp_light(brighter * times);
    let glow = Glow {
        place,
        reach,
        light,
        turns: false,
    };
    let step = (0.0, 0.0);
    night.sequence.moving_glows.push(MovingGlow {
        glow,
        step,
        strengths,
    });
    night.say(format!("{brighter:.2} brighter in {} frames", veiled.len()));
}

/// Another ISO from a frame on, which the photos record. The frames with the higher one are as bright as in other nights.
fn change_iso(night: &mut RandomNight, first: u32, times: f64) {
    let iso = |strength: f64| Sensitivity {
        iso: Some((1600.0 * strength) as u32),
        aperture: None,
        strength,
    };
    let highest = times.max(1.0);
    night.sequence.sensitivity = iso(1.0 / highest);
    night.sequence.later_sensitivity = vec![(first, iso(times / highest))];
    night.say(format!("{times} times the ISO from frame {first} on"));
}

fn dim_frame(night: &mut RandomNight, random: &mut Random) {
    let frames = 3 + random.below(4);
    night.set_frames(frames);
    let (dim, part) = (random.below(frames), random.between(0.4, 0.8));
    // Nothing in the photo says so.
    let clear = night.sequence.sensitivity;
    let dimmed = Sensitivity {
        strength: part,
        ..clear
    };
    night.sequence.later_sensitivity = vec![(dim, dimmed), (dim + 1, clear)];
    night.say(format!("frame {dim} has {part:.2} of the light"));
}

fn settings(night: &mut RandomNight, random: &mut Random) {
    let top = random.between(480.0, 680.0);
    night.paint_land(random.between(0.05, 0.3), top, 1.0, random);
    let below_black = random.between(0.0, 1.5);
    night.sequence.camera = Camera {
        noise: random.between(0.5, 8.0),
        below_black,
        ..night.sequence.camera.clone()
    };
    night.say(format!("{below_black:.1} below black"));
    another_iso(night, random);
}

/// The first frame with the moon, and its light: at least so many times that of the sky.
fn moon_that_rises(night: &mut RandomNight, least: f64, random: &mut Random) -> (u32, [f64; 3]) {
    let frames = night.sequence.frames;
    let first = frames / 4 + random.below(frames / 2);
    (first, light_of_the_moon(night, first, least, random))
}

fn light_of_the_moon(
    night: &mut RandomNight,
    first: u32,
    least: f64,
    random: &mut Random,
) -> [f64; 3] {
    let times = random.between(least, 4.0);
    night.say(format!(
        "the moon rises at {first}, {times:.1} times the sky"
    ));
    night.like_the_sky(times)
}

fn moonrise(night: &mut RandomNight, random: &mut Random) {
    let (first, light) = moon_that_rises(night, 0.5, random);
    night.sequence.moon = Some((first, light));
    change_iso(night, first + 1, random.one_of(&[0.25, 0.5]));
}

/// The dusk, or the moon. The photographer changes the ISO a few frames after it has risen, or not at all. Its light is the
/// same everywhere, or strongest on one side of the picture.
fn brighter_sky(night: &mut RandomNight, random: &mut Random) {
    if random.happens(0.3) {
        return dusk(night, random);
    }
    let (first, light) = moon_that_rises(night, 0.2, random);
    if random.happens(0.5) {
        change_iso(night, first + 1 + random.below(4), 0.5);
    }
    if random.happens(0.5) {
        night.sequence.moon = Some((first, light));
        return;
    }
    let (side, reach) = (random.one_of(&[0.0, WIDTH]), random.between(300.0, 900.0));
    let glow = Glow {
        place: (side, 400.0),
        reach: (reach, 2000.0),
        light,
        turns: false,
    };
    let glow = MovingGlow::that_stays(glow, first, night.sequence.frames);
    night.sequence.moving_glows.push(glow);
    night.say(format!("at {side:.0}, reaches {reach:.0}"));
}

fn notches(night: &mut RandomNight, random: &mut Random) {
    for number in 0..5 {
        let x = 120.0 + 240.0 * f64::from(number) + random.between(-60.0, 60.0);
        let (half, depth) = (random.between(4.0, 25.0), random.between(20.0, 120.0));
        let top = night.top_of_land(x);
        let is_narrower = random.happens(0.5);
        night.land().cut(|right, down| {
            let depth_left = 1.0 - (down - top) / depth;
            let half_there = if is_narrower { half * depth_left } else { half };
            ((right - x).abs() - half_there).max(down - top - depth)
        });
        night.say(format!(
            "notch at {x:.0},{top:.0}, {:.0} x {depth:.0}",
            2.0 * half
        ));
    }
    brighter_sky(night, random);
}

fn bright_windows(night: &mut RandomNight, random: &mut Random) {
    ruin(night, random);
    brighter_sky(night, random);
}

/// The moon is so bright that only stars are added to the picture, so none of the clouds may show in it.
fn moonlit_clouds(night: &mut RandomNight, random: &mut Random) {
    let (moon, light) = moon_that_rises(night, 2.0, random);
    night.sequence.moon = Some((moon, light));
    let first = moon + random.below(night.sequence.frames - moon);
    let frames = first..first + 1 + random.below(6);
    let (cover, times) = (random.between(0.15, 0.5), random.between(1.0, 2.5));
    night.say(format!(
        "clouds in {frames:?} cover {cover:.2} of the sky, {times:.1} times as bright"
    ));
    let bright_sky = std::array::from_fn(|n| night.sequence.sky[n] + light[n]);
    night.sequence.clouds.push(Clouds {
        frames,
        cover,
        light: bright_sky.map(|light| times * light),
    });
}

fn hazy_clouds(night: &mut RandomNight, random: &mut Random) {
    for number in 0..random.below(4) {
        let x = 200.0 + 270.0 * f64::from(number) + random.between(-60.0, 60.0);
        let (half, height) = (random.between(15.0, 70.0), random.between(60.0, 250.0));
        let light = night.like_the_sky(random.between(0.2, 0.6));
        night.build_wall(x, half, height, light);
    }
    let brighter = if random.happens(0.5) {
        random.between(-0.7, -0.2)
    } else {
        random.between(0.3, 2.0)
    };
    let (row, reach) = (night.top_of_land(600.0), random.between(20.0, 60.0));
    night.sequence.glows.push(Glow {
        place: (600.0, row),
        reach: (5000.0, reach),
        light: night.like_the_sky(brighter),
        turns: false,
    });
    night.say(format!(
        "haze at row {row:.0} reaches {reach:.0}, {brighter:.1} times the sky brighter"
    ));
    moonlit_clouds(night, random);
}

fn ship(night: &mut RandomNight, random: &mut Random) {
    let horizon = random.between(500.0, 650.0);
    let light = night.like_the_sky(random.between(0.2, 0.5));
    let mut land = PaintedLand::new(1200, 800);
    land.paint(light, 1.0, |_, y| horizon - y);
    night.sequence.painted_land = Some(land);
    night.say(format!("a level horizon at row {horizon:.0}"));
    let mut left = 0.0;
    while left < WIDTH {
        let (half, height) = (random.between(15.0, 60.0), random.between(60.0, 200.0));
        night.build_wall(left + half, half, height, light);
        left += 2.0 * half + random.between(60.0, 250.0);
    }

    // The night sky comes from the darker half of the frames. The moon rises after that half and is bright, so only
    // stars are added from then on, and none of the ship may show.
    let half = night.sequence.frames / 2;
    let moon = half + 1 + random.below(half / 2);
    night.sequence.moon = Some((moon, light_of_the_moon(night, moon, 2.0, random)));
    let (start, step) = (random.between(-50.0, 400.0), random.between(10.0, 40.0));
    let (above, times) = (random.between(5.0, 8.0), random.between(20.0, 60.0));
    // It shines from moonrise to the end, so the judge leaves it out like the moon.
    let mut lamps = MovingGlow::that_stays(
        Glow {
            place: (start - step * f64::from(moon), horizon - above),
            reach: (12.0, random.between(1.2, 2.5)),
            light: night.lamp_light(times),
            turns: false,
        },
        moon,
        night.sequence.frames,
    );
    lamps.step = (step, 0.0);
    night.sequence.moving_glows.push(lamps);
    night.say(format!(
        "a ship from {start:.0}, {step:.0} further in each frame, {above:.0} above the horizon, {times:.0} times the sky"
    ));
}

fn pale_ruin(night: &mut RandomNight, random: &mut Random) {
    ruin_as_bright(night, 0.8..1.2, random);
    brighter_sky(night, random);
}

fn another_iso(night: &mut RandomNight, random: &mut Random) {
    let first = (random.between(0.15, 0.85) * f64::from(night.sequence.frames)) as u32;
    change_iso(night, first, random.one_of(&[0.25, 0.5, 2.0, 4.0]));
}

fn everything(night: &mut RandomNight, random: &mut Random) {
    let on_the_land: [fn(&mut RandomNight, &mut Random); 4] = [masts, trees, windows, lit_land];
    let in_the_sky: [fn(&mut RandomNight, &mut Random); 4] =
        [glows, dark_clouds, moon, veiled_town];
    let over_time: [fn(&mut RandomNight, &mut Random); 4] = [torch, road, dusk, another_iso];
    if random.happens(0.3) {
        sea(night, random);
    }
    for kinds in [on_the_land, in_the_sky, over_time] {
        random.one_of(&kinds)(night, random);
    }
}
