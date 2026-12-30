//! Checks the foreground: where it ends, how clean it is, and how it is joined to the sky.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output};
use std::thread;

use image::{ImageBuffer, Rgb};
use made_up_sequences::{
    Camera, Clouds, Dusk, FileType, Foreground, Glow, Lamp, LightOnLand, MadeUpSequence,
    MovingGlow, PaintedLand, Random, Sea, Sensitivity, Star, Turned, Wall,
};
use serde_json::{Value, json};

mod command;
#[path = "foreground/land_nights.rs"]
mod land_nights;
mod random_nights;
mod srgb;
mod tint;

use srgb::to_light;
use tint::is_tinted;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

/// Land with rocks that reach up between the stars.
const LAND: Foreground = Foreground {
    top: 180,
    light: [0.006, 0.005, 0.004],
    rocks: 60.0,
};

/// A sensor with as much noise as in a real night.
fn noisy() -> Camera {
    Camera {
        noise: 15.0,
        noise_of_light: 90_000.0,
        ..Default::default()
    }
}

/// All points in some columns and rows.
fn points(columns: Range<u32>, rows: Range<u32>) -> impl Iterator<Item = (u32, u32)> {
    columns.flat_map(move |x| rows.clone().map(move |y| (x, y)))
}

/// Where a point of the sensor is in the upright picture.
fn upright(night: &MadeUpSequence, turned: Turned, (x, y): (u32, u32)) -> (u32, u32) {
    let [last_x, last_y] = [night.width - 1, night.height - 1];
    match turned {
        Turned::No => (x, y),
        Turned::Left => (y, last_x - x),
        Turned::Right => (last_y - y, x),
        Turned::UpsideDown => (last_x - x, last_y - y),
    }
}

/// What the command made of a night.
struct Stacked {
    picture: Picture,
    /// The same with the foreground tinted.
    skyline: Picture,
    report: Value,
    /// What it wrote for the photographer.
    said: String,
}

/// `input` is a folder of photos or a project file.
fn run(options: &[&str], input: &Path, out: &Path) -> Output {
    let mut command = Command::new(command::path());
    command.args(["stack", "--on", "processor"]).args(options);
    command.arg(input).arg("--out").arg(out).output().unwrap()
}

#[track_caller]
fn stack(night: &MadeUpSequence, file_type: FileType) -> Stacked {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write(photos.path(), file_type).unwrap();
    let output = run(&["--draw-skyline"], photos.path(), out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    let picture = |name| {
        image::open(out.path().join(name))
            .unwrap_or_else(|reason| panic!("{name}: {reason}"))
            .into_rgb16()
    };
    Stacked {
        picture: picture("stack.tif"),
        skyline: picture("skyline.tif"),
        report: serde_json::from_slice(&fs::read(out.path().join("report.json")).unwrap()).unwrap(),
        said: String::from_utf8(output.stdout).unwrap(),
    }
}

impl Stacked {
    fn light(&self, x: u32, y: u32) -> [f64; 3] {
        self.picture.get_pixel(x, y).0.map(to_light)
    }

    /// The middle light of some points. Of many in the sky, that one is never on a star.
    fn middle_light(&self, points: impl Iterator<Item = (u32, u32)>) -> [f64; 3] {
        let light: Vec<_> = points.map(|(x, y)| self.light(x, y)).collect();
        std::array::from_fn(|colour| {
            let mut light: Vec<_> = light.iter().map(|light| light[colour]).collect();
            light.sort_by(f64::total_cmp);
            light[light.len() / 2]
        })
    }

    fn is_foreground(&self, x: u32, y: u32) -> bool {
        let [stack, tinted] =
            [&self.picture, &self.skyline].map(|picture| picture.get_pixel(x, y).0);
        is_tinted(stack, tinted)
    }

    /// How many points of some rows count as foreground.
    fn foreground_in(&self, rows: Range<u32>) -> usize {
        let points = points(0..self.picture.width(), rows);
        points.filter(|&(x, y)| self.is_foreground(x, y)).count()
    }

    /// How many points of some rows count as sky.
    fn sky_in(&self, rows: Range<u32>) -> usize {
        let all = self.picture.width() as usize * rows.len();
        all - self.foreground_in(rows)
    }

    /// How many points of a window count as foreground. Its border doesn't count.
    fn closed_in(&self, columns: Range<u32>, rows: Range<u32>) -> usize {
        let inside = |all: Range<u32>| all.start + 5..all.end - 5;
        let points = points(inside(columns), inside(rows));
        points.filter(|&(x, y)| self.is_foreground(x, y)).count()
    }
}

/// Everything further than `close` pixels from where the land was drawn has to be on the right side of the skyline.
#[track_caller]
fn assert_skyline_is_right(night: &MadeUpSequence, stacked: &Stacked, close: u32) {
    let land = night.foreground.unwrap();
    for x in close..night.width - close {
        let around = x - close..=x + close;
        let tops = around.map(|x| land.top_at(x));
        let (highest, lowest) = (tops.clone().min().unwrap(), tops.max().unwrap());
        for y in 0..night.height {
            let is_foreground = stacked.is_foreground(x, y);
            assert!(
                !is_foreground || y + close >= highest,
                "({x}, {y}) is sky, and the land starts at {highest}"
            );
            assert!(
                is_foreground || y < lowest + close,
                "({x}, {y}) is land, which starts at {lowest}"
            );
        }
    }
}

#[test]
fn the_skyline_is_where_the_land_begins() {
    let night = MadeUpSequence {
        foreground: Some(LAND),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// The land has the colours of the sky, and no star passes close to it. Only its light tells where it begins.
#[test]
fn the_skyline_is_found_far_from_any_star() {
    let sky = MadeUpSequence::default().sky;
    let mut night = MadeUpSequence {
        foreground: Some(Foreground {
            light: sky.map(|light| 0.4 * light),
            ..LAND
        }),
        pole: (190.0, 40.0),
        stars: crowded_sky(),
        ..Default::default()
    };
    night.stars.retain(|star| star.distance < 60.0);

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// The land is as bright as the sky, and no star passes close to it. Only its colour tells where it begins.
#[test]
fn land_as_bright_as_the_sky_is_found_by_its_colour() {
    let mut night = MadeUpSequence {
        // As bright as the usual sky, but as brown as the sky is blue.
        foreground: Some(Foreground {
            light: [0.0165, 0.0112, 0.007],
            ..LAND
        }),
        pole: (190.0, 40.0),
        stars: crowded_sky(),
        ..Default::default()
    };
    night.stars.retain(|star| star.distance < 60.0);

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 5);
}

/// Glitter on wet rocks is somewhere else in each frame. Now and then it is just where a star would be.
#[test]
fn glitter_on_the_land_is_not_the_sky() {
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(LAND),
        glitter: Some((0..24, 150)),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// A camera that stood on its side saw the land at the side of its sensor.
#[test]
fn the_skyline_is_found_in_pictures_that_were_turned() {
    for turned in [Turned::Left, Turned::Right, Turned::UpsideDown] {
        let night = MadeUpSequence {
            foreground: Some(LAND),
            exposure_seconds: 58.0,
            camera: Camera {
                turned: vec![turned],
                ..noisy()
            },
            ..Default::default()
        };

        let stacked = stack(&night, FileType::Raw);

        for (x, y) in points(0..night.width, 0..night.height) {
            // Everything from here down is land. How far its rocks reach above that differs from place to place.
            let is_land = y > LAND.top + 3;
            if !is_land && y + 63 > LAND.top {
                continue;
            }
            let (column, row) = upright(&night, turned, (x, y));
            let found = stacked.is_foreground(column, row);
            assert_eq!(found, is_land, "{turned:?}: ({x}, {y}) on the sensor");
        }
    }
}

/// How far the light of the land is spread around what it should be, in all three colours (the sigma of a Gaussian).
fn noise_of_land(night: &MadeUpSequence, stacked: &Stacked) -> f64 {
    let land = night.foreground.unwrap();
    let places = (0..night.width).flat_map(|x| (land.top..night.height).map(move |y| (x, y)));
    let mut off: Vec<_> = places
        .flat_map(|(x, y)| {
            let light = stacked.light(x, y);
            (0..3).map(move |colour| (light[colour] - land.light[colour]).abs())
        })
        .collect();
    off.sort_by(f64::total_cmp);
    1.48 * off[off.len() / 2]
}

/// The night sky comes from 16 frames at most. Four times as many as in a short night have half of its noise.
#[test]
fn the_land_is_averaged_from_all_dark_frames() {
    let night = |frames| MadeUpSequence {
        frames,
        exposure_seconds: 58.0,
        foreground: Some(LAND),
        camera: noisy(),
        ..Default::default()
    };

    let [short, long] = [24, 96].map(|frames| {
        let night = night(frames);
        noise_of_land(&night, &stack(&night, FileType::Raw))
    });

    assert!(
        long < 0.6 * short,
        "the noise is {long:.6} with 96 frames and {short:.6} with 24"
    );
}

/// The land has to have its own light everywhere, give or take a part of it.
#[track_caller]
fn assert_land_is_clean(night: &MadeUpSequence, stacked: &Stacked, tolerance: f64) {
    let land = night.foreground.unwrap();
    for (x, y) in (0..night.width).flat_map(|x| (land.top..night.height).map(move |y| (x, y))) {
        let light = stacked.light(x, y);
        let is_clean = (0..3).all(|n| (light[n] / land.light[n] - 1.0).abs() < tolerance);
        assert!(is_clean, "the land at ({x}, {y}) has the light {light:.4?}");
    }
}

#[test]
fn frames_in_which_something_lit_the_land_are_left_out() {
    let night = MadeUpSequence {
        foreground: Some(LAND),
        lit_frames: vec![3, 4, 12, 20],
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.02);
}

/// The average light of some rows of the land has to be its own, give or take a part of it.
#[track_caller]
fn assert_rows_are_as_dark_as_ever(
    night: &MadeUpSequence,
    stacked: &Stacked,
    rows: Range<u32>,
    tolerance: f64,
) {
    let land = night.foreground.unwrap();
    let count = f64::from(night.width) * rows.len() as f64;
    let mut light = [0.0; 3];
    for (x, y) in (0..night.width).flat_map(|x| rows.clone().map(move |y| (x, y))) {
        let of_point = stacked.light(x, y);
        (0..3).for_each(|n| light[n] += of_point[n] / count);
    }
    let is_right = (0..3).all(|n| (light[n] / land.light[n] - 1.0).abs() < tolerance);
    assert!(
        is_right,
        "rows {rows:?} of the land have the light {light:.5?}"
    );
}

/// Headlights far away light up the mist on the land: in one night only a little, in the other it is almost three times
/// as bright. Mist is smooth, so it is no reason to take the frame for a noisy one. Light is measured in squares of 16
/// pixels, and in the first row of them, which is mostly sky, it hardly shows.
#[test]
fn dim_light_on_the_land_is_left_out() {
    for (top, mist) in [(185, 0.003), (188, 0.01)] {
        let night = MadeUpSequence {
            foreground: Some(Foreground {
                top,
                rocks: 0.0,
                ..LAND
            }),
            lit_frames: (0..24).step_by(3).collect(),
            lit_by: (mist, mist),
            camera: noisy(),
            ..Default::default()
        };

        let stacked = stack(&night, FileType::Raw);

        // A little of the blue sky gets into the first rows.
        for (rows, tolerance) in [(top + 2..192, 0.1), (192..208, 0.02), (208..240, 0.02)] {
            assert_rows_are_as_dark_as_ever(&night, &stacked, rows, tolerance);
        }
    }
}

/// Many photographers put the cap on the lens after the last photo and take some that show only noise.
#[test]
fn frames_with_a_covered_lens_are_left_out() {
    let covered = Sensitivity {
        iso: None,
        aperture: None,
        strength: 0.0,
    };
    let night = MadeUpSequence {
        foreground: Some(LAND),
        later_sensitivity: vec![(20, covered)],
        camera: noisy(),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Raw);

    assert_rows_are_as_dark_as_ever(&night, &stacked, 183..240, 0.02);
}

/// Nights in which the land is lit in so many of the frames, spread over the night. In a short one, only a large picture
/// has enough stars.
fn nights_with_lit_land(lit_by: (f64, f64)) -> Vec<MadeUpSequence> {
    let night = |(frames, lit)| {
        let night = if frames < 10 {
            MadeUpSequence {
                foreground: Some(Foreground { top: 620, ..LAND }),
                ..MadeUpSequence::of_a_whole_sky()
            }
        } else {
            MadeUpSequence {
                foreground: Some(LAND),
                ..Default::default()
            }
        };
        MadeUpSequence {
            frames,
            lit_frames: (0..frames)
                .filter(|frame| frame * lit % frames < lit)
                .collect(),
            lit_by,
            ..night
        }
    };
    [(40, 24), (16, 12), (10, 6), (5, 3), (4, 2), (3, 1)]
        .map(night)
        .into()
}

/// Beside a busy road, something lights up the land in many of the frames. If it is far away, the land is only twice as
/// bright.
#[test]
fn land_that_is_lit_in_many_frames_is_taken_from_the_others() {
    for lit_by in [(0.0, 0.4), (0.005, 0.005)] {
        for night in nights_with_lit_land(lit_by) {
            assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.02);
        }
    }
}

/// Somebody switches on a light on the land after the first frame. It is on almost all night, so it belongs to the land.
#[test]
fn light_that_stays_on_belongs_to_the_land() {
    const LIGHT: f64 = 0.005;
    let night = MadeUpSequence {
        frames: 16,
        foreground: Some(LAND),
        lit_frames: (1..16).collect(),
        lit_by: (LIGHT, LIGHT),
        ..Default::default()
    };
    let lit_night = MadeUpSequence {
        foreground: Some(Foreground {
            light: LAND.light.map(|light| light + LIGHT),
            ..LAND
        }),
        ..night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // The rocks above the land are never lit, and close to them the light is measured together with theirs.
    assert_rows_are_as_dark_as_ever(&lit_night, &stacked, 200..240, 0.02);
}

/// Settings that record so much of the light.
fn with_iso(iso: u32, strength: f64) -> Sensitivity {
    Sensitivity {
        iso: Some(iso),
        aperture: Some(2.8),
        strength,
    }
}

/// The land is lit from the moment on in which the photographer makes the camera more sensitive. All in all, the lit
/// frames collected most of the light, but the land is taken from the others.
#[test]
fn land_that_is_lit_in_the_most_sensitive_frames_is_taken_from_the_others() {
    const CHANGE: u32 = 4;
    let night = MadeUpSequence {
        frames: 12,
        foreground: Some(LAND),
        sensitivity: with_iso(800, 0.25),
        later_sensitivity: vec![(CHANGE, with_iso(3200, 1.0))],
        lit_frames: (CHANGE..12).collect(),
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.02);
}

/// The dusk lights up the whole sky, a little less in each frame, and hardly any of the land. That is no light on the
/// land, so all of it is taken from the same frames.
#[test]
fn the_dusk_leaves_no_dark_patches_on_the_land() {
    for (frames, halves_after) in [(6, 6.6), (10, 8.0), (16, 12.0)] {
        let night = MadeUpSequence {
            frames,
            foreground: Some(Foreground {
                top: 480,
                light: [0.0045, 0.0055, 0.009],
                rocks: 30.0,
            }),
            dusk: Some(Dusk {
                light: [0.18, 0.19, 0.29],
                halves_after,
            }),
            camera: noisy(),
            ..MadeUpSequence::of_a_whole_sky()
        };

        let stacked = stack(&night, FileType::Raw);

        for (place, light) in patches_of_land(&night, &stacked) {
            // Noise takes up to 16% of the red.
            assert!(
                light.iter().all(|light| *light > 0.75),
                "of {frames} frames, the land at {place:?} has {light:.2?} times its light"
            );
        }
    }
}

/// No camera knows exactly how bright black is. In frames that collected less light, nearly black land looks darker and
/// has other colours because of that. It is taken from those that collected the most.
#[test]
fn nearly_black_land_keeps_its_colours_when_the_settings_change() {
    const CHANGE: u32 = 8;
    for after in [8, 4] {
        let easy_night = MadeUpSequence {
            frames: CHANGE + after,
            foreground: Some(Foreground {
                top: 480,
                light: [0.0019, 0.0006, 0.0008],
                rocks: 0.0,
            }),
            sensitivity: with_iso(3200, 1.0),
            camera: Camera {
                noise: 0.5,
                below_black: 1.0,
                black_levels: vec![0],
                ..Default::default()
            },
            ..MadeUpSequence::of_a_whole_sky()
        };
        let night = MadeUpSequence {
            sensitivity: with_iso(800, 0.25),
            later_sensitivity: vec![(CHANGE, with_iso(3200, 1.0))],
            ..easy_night.clone()
        };

        let [easy, stacked] = [&easy_night, &night].map(|night| stack(night, FileType::Raw));

        let expected = patches_of_land(&easy_night, &easy);
        // Closer to the sky, the squares in which the light is measured are partly sky.
        let all = patches_of_land(&night, &stacked).into_iter();
        for (place, light) in all.filter(|((_, y), _)| *y > 480 + 64) {
            let expected = expected[&place];
            assert!(
                (0..3).all(|colour| (light[colour] / expected[colour] - 1.0).abs() < 0.25),
                "the land at {place:?} is {light:.2?} instead of {expected:.2?} times as bright as it \
                 is, with {after} frames after the change"
            );
        }
    }
}

/// The night sky is made from some of the frames in which the land is lit. The sky is equally bright everywhere, so
/// right above the land it has to look like it does far away.
#[test]
fn lit_land_leaves_no_halo_in_the_sky() {
    let mut nights = nights_with_lit_land((0.0, 0.2));
    // Once the land starts in the middle of a square in which the light is measured. In a long and a short night, it starts
    // just below the top of one of the larger squares, in each of which other frames can make the night sky.
    for (night, lower) in [(0, 4), (0, 20), (3, 28)] {
        let mut other = nights[night].clone();
        other.foreground.as_mut().unwrap().top += lower;
        nights.push(other);
    }
    for mut night in nights {
        night.camera = noisy();
        let land = night.foreground.as_mut().unwrap();
        land.rocks = 0.0;
        let top = land.top;

        let stacked = stack(&night, FileType::Raw);

        let light = |rows| stacked.middle_light(points(0..night.width, rows));
        let far_away = light(60..120);
        for rows in [top - 4..top - 1, top - 8..top - 4, top - 30..top - 8] {
            let light = light(rows.clone());
            let compared: [f64; 3] = std::array::from_fn(|n| light[n] / far_away[n]);
            let is_alike = (compared.iter()).all(|compared| (compared - 1.0).abs() < 0.1);
            assert!(
                is_alike,
                "of {} frames, the rows {rows:?} are {compared:.2?} times as bright",
                night.frames
            );
        }
    }
}

/// Once the sky is much brighter than at night, only stars are added to the picture. Clouds and ships that pass right
/// above the skyline aren't, so the sky there looks as if nothing had passed.
#[test]
fn what_passes_above_the_skyline_leaves_nothing() {
    const FRAMES: u32 = 24;
    const MOON: u32 = 6;
    let night = MadeUpSequence {
        foreground: None,
        frames: FRAMES,
        ..noisy_night_with(Vec::new())
    };
    let like_the_sky = |times: f64| night.sky.map(|light| times * light);
    let hills = |x: f64| 600.0 - 40.0 * (x / 130.0).sin().abs() - 12.0 * (x / 17.0).sin().abs();
    let sea = |_: f64| 600.0;
    let clouds = |frames, times| {
        vec![Clouds {
            frames,
            cover: 0.35,
            light: like_the_sky(times),
        }]
    };
    let ship = MovingGlow {
        glow: Glow {
            place: (100.0, 597.0),
            reach: (12.0, 1.2),
            light: [0.25, 0.15, 0.2],
            turns: false,
        },
        step: (24.0, 0.0),
        strengths: (0..FRAMES)
            .map(|frame| if frame < MOON { 0.0 } else { 1.0 })
            .collect(),
    };
    let moon = Some((MOON, like_the_sky(3.0)));
    // It makes the sky dark right above the hills.
    let haze = Glow {
        place: (600.0, 590.0),
        reach: (5000.0, 40.0),
        light: like_the_sky(-0.6),
        turns: false,
    };
    let nights: [(&dyn Fn(f64) -> f64, MadeUpSequence); 4] = [
        (
            &hills,
            MadeUpSequence {
                moon,
                clouds: clouds(12..18, 7.0),
                ..night.clone()
            },
        ),
        (
            &hills,
            MadeUpSequence {
                glows: vec![haze],
                moon,
                clouds: clouds(12..18, 7.0),
                ..night.clone()
            },
        ),
        (
            &hills,
            MadeUpSequence {
                dusk: Some(Dusk {
                    light: like_the_sky(12.0),
                    halves_after: 2.0,
                }),
                clouds: clouds(0..4, 13.0),
                ..night.clone()
            },
        ),
        (
            &sea,
            MadeUpSequence {
                moon,
                moving_glows: vec![ship],
                ..night.clone()
            },
        ),
    ];
    for (top, mut night) in nights {
        let mut land = PaintedLand::new(night.width, night.height);
        land.paint(like_the_sky(0.3), 1.0, |x, y| top(x) - y);
        night.painted_land = Some(land);

        let calm = MadeUpSequence {
            clouds: Vec::new(),
            moving_glows: Vec::new(),
            ..night.clone()
        };

        let [stacked, calm] = [night, calm].map(|night| stack(&night, FileType::Raw));

        for first in (0..1200).step_by(40) {
            for above in [2..6, 6..20] {
                let [light, calm] = [&stacked, &calm].map(|stacked| {
                    let points = points(first..first + 40, above.clone());
                    stacked.middle_light(points.map(|(x, up)| (x, top(f64::from(x)) as u32 - up)))
                });
                let compared: [f64; 3] = std::array::from_fn(|n| light[n] / calm[n]);
                assert!(
                    compared.iter().all(|light| (0.75..1.35).contains(light)),
                    "{above:?} points above the land at {first}, it is {compared:.2?} times as bright"
                );
            }
        }
    }
}

/// Along the edge of a hill, points are half sky and half land. The headlights on the hill leave no bright rim there, so
/// each point has about the light that both have without them.
#[test]
fn lit_land_has_no_bright_rim() {
    const HILL: f64 = 0.3;
    let edge = |x: f64| 600.0 + 15.0 * (x / 40.0).sin();
    let mut night = MadeUpSequence {
        foreground: None,
        frames: 8,
        ..noisy_night_with(Vec::new())
    };
    let like_the_sky = |times: f64| night.sky.map(|light| times * light);
    let mut land = PaintedLand::new(night.width, night.height);
    land.paint(like_the_sky(HILL), 1.0, |x, y| edge(x) - y);
    let hides = land.hides().to_vec();
    land.lights = vec![LightOnLand {
        frames: vec![0, 2, 3, 5, 6],
        place: (600.0, 700.0),
        reach: 1e6,
        light: like_the_sky(3.0),
    }];
    night.painted_land = Some(land);

    let stacked = stack(&night, FileType::Raw);

    let below_the_edge = |down: i32| {
        (0..night.width).map(move |x| (x, (edge(f64::from(x)).round() as i32 + down) as u32))
    };
    let sky = stacked.middle_light(below_the_edge(-100));
    for down in -4..4 {
        let light = stacked.middle_light(below_the_edge(down));
        let compared: [f64; 3] = std::array::from_fn(|colour| light[colour] / sky[colour]);
        let hidden = below_the_edge(down).map(|(x, y)| hides[(y * night.width + x) as usize]);
        let hidden = f64::from(hidden.sum::<f32>()) / f64::from(night.width);
        let drawn = 1.0 - hidden * (1.0 - HILL);
        assert!(
            compared.iter().all(|light| (light - drawn).abs() < 0.2),
            "{down} points below the edge, it is {compared:.2?} times as bright as the sky, and not {drawn:.2}"
        );
    }
}

/// The headlights of a car far away are small, so the land around them stays as dark as ever. The night sky comes from
/// some of the same frames.
#[test]
fn moving_lights_are_left_out() {
    let lamp = |x, light| Lamp {
        place: (x, 200.0),
        light: [light, 0.8 * light, 0.5 * light],
    };
    let night = MadeUpSequence {
        foreground: Some(LAND),
        lamps: vec![lamp(60.0, 0.9), lamp(100.0, 0.3), lamp(140.0, 0.1)],
        lamps_lit: 10..13,
        ..Default::default()
    };

    assert_land_is_clean(&night, &stack(&night, FileType::Tiff16), 0.1);
}

/// Frames that collected a quarter of the light have to be made four times as bright, and so is their noise. If they
/// counted as much as the others, the land would have twice as much noise with them as without them. With the right
/// weights, every frame helps a little.
#[test]
fn noisier_frames_count_less() {
    let sensitivity = |iso, strength| Sensitivity {
        iso: Some(iso),
        aperture: None,
        strength,
    };
    let good = MadeUpSequence {
        frames: 32,
        sensitivity: sensitivity(1600, 1.0),
        exposure_seconds: 58.0,
        foreground: Some(LAND),
        camera: noisy(),
        ..Default::default()
    };
    let with_worse = MadeUpSequence {
        frames: 56,
        later_sensitivity: vec![(32, sensitivity(400, 0.25))],
        ..good.clone()
    };

    let [without, with] =
        [good, with_worse].map(|night| noise_of_land(&night, &stack(&night, FileType::Raw)));

    assert!(
        with < without,
        "the noise is {with:.6} with the worse frames and {without:.6} without them"
    );
}

/// A sky with so many stars that they pass almost everywhere.
fn crowded_sky() -> Vec<Star> {
    let star = |number: u32| {
        // Neither the distances nor the directions follow each other evenly.
        let number = f64::from(number);
        let light = 0.08 + 0.5 * (0.618 * number).fract().powi(4);
        Star {
            // As many in each part of the sky.
            distance: 286.0 * (0.7549 * number).fract().sqrt(),
            angle: 360.0 * (0.5698 * number).fract(),
            colour: [light, light, 0.9 * light],
        }
    };
    (0..700).map(star).collect()
}

/// A wreck: a mast that is 3 pixels wide, and a wall with a hole in it.
#[test]
fn a_thin_mast_and_a_small_hole_stay_intact() {
    let wall = |columns, rows, hole| Wall {
        columns,
        rows,
        hole,
    };
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        walls: vec![
            wall(100..103, 90..180, None),
            wall(228..300, 114..180, Some((248..280, 126..158))),
        ],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // The mast, with its tip a little rounded.
    for y in 94..180 {
        assert!(stacked.is_foreground(101, y), "the mast is missing at {y}");
        for x in [94, 108] {
            assert!(
                !stacked.is_foreground(x, y),
                "({x}, {y}) is beside the mast"
            );
        }
    }
    for (x, y) in (251..277).flat_map(|x| (129..155).map(move |y| (x, y))) {
        assert!(!stacked.is_foreground(x, y), "({x}, {y}) is in the hole");
    }
    let is_land = |x, y| y >= 180 || night.walls.iter().any(|wall| wall.is_at(x, y));
    // The trails go right up to the land: next to it, as much of the light of the frames is left as elsewhere.
    let frames: Vec<_> = (0..night.frames).map(|frame| night.light(frame)).collect();
    let brightest = |x: u32, y: u32, colour: usize| {
        let light = frames
            .iter()
            .map(|frame| frame[(y * night.width + x) as usize][colour]);
        light.fold(0.0, f64::max)
    };
    // In each colour, what the picture and the frames have.
    let (mut close, mut others) = ([[0.0; 2]; 3], [[0.0; 2]; 3]);
    for (x, y) in (3..night.width - 3).flat_map(|x| (3..177).map(move |y| (x, y))) {
        let light = stacked.light(x, y);
        if is_land(x, y) {
            // Beside a gap that is closed, twice as much light can count as in the frames. On the mast, that is one step
            // of 255 at most. With more, trails could run in front of the mast.
            let is_right = (0..3).all(|n| (light[n] / LAND.light[n] - 1.0).abs() < 0.08);
            assert!(
                is_right,
                "the wreck has the light {light:.4?} at ({x}, {y})"
            );
            continue;
        }
        let is_close = (x - 2..=x + 2).any(|x| (y - 2..=y + 2).any(|y| is_land(x, y)));
        let sums = if is_close { &mut close } else { &mut others };
        for (colour, [stacked, frames]) in sums.iter_mut().enumerate() {
            *stacked += light[colour];
            *frames += brightest(x, y, colour);
        }
    }
    let [close, others] =
        [close, others].map(|colours| colours.map(|[stacked, frames]| stacked / frames));
    // Of the points that touch the land, one of the two frames beside a gap often has the star behind the land. Those gaps
    // stay open, as in a plain stack. With more room than that, all trails could end short of the land.
    assert!(
        (0..3).all(|colour| (close[colour] / others[colour] - 1.0).abs() < 0.04),
        "{close:.3?} of the light is left next to the wreck, and {others:.3?} elsewhere"
    );
}

/// Squares with nothing but foreground in them, by the place of their top left corner, and how many times its own light
/// each colour has there.
#[track_caller]
fn patches_of_land(night: &MadeUpSequence, stacked: &Stacked) -> BTreeMap<(u32, u32), [f64; 3]> {
    const SIZE: u32 = 16;
    let land = night.foreground.unwrap();
    let corners = |all: Range<u32>| all.step_by(SIZE as usize);
    let rows = || corners(land.top..night.height - SIZE);
    let places = corners(0..night.width - SIZE).flat_map(|x| rows().map(move |y| (x, y)));
    let patches: BTreeMap<_, _> = places
        .filter_map(|(left, top)| {
            let points =
                || (left..left + SIZE).flat_map(|x| (top..top + SIZE).map(move |y| (x, y)));
            let own = |colour| {
                let light = points().map(|(x, y)| stacked.light(x, y)[colour]);
                light.sum::<f64>() / f64::from(SIZE * SIZE) / land.light[colour]
            };
            let is_land = points().all(|(x, y)| stacked.is_foreground(x, y));
            is_land.then(|| ((left, top), [0, 1, 2].map(own)))
        })
        .collect();
    assert!(patches.len() > 1000, "hardly any land was found");
    patches
}

/// A night like most real ones: there is noise, and hardly any star passes just where something stands on the land.
fn noisy_night_with(walls: Vec<Wall>) -> MadeUpSequence {
    MadeUpSequence {
        frames: 60,
        foreground: Some(Foreground {
            top: 620,
            rocks: 0.0,
            ..LAND
        }),
        walls,
        stars: Star::all_over_the_sky(3000, 0.02, 1),
        camera: noisy(),
        ..MadeUpSequence::of_a_whole_sky()
    }
}

/// A mast on the land of the night above.
fn mast(columns: Range<u32>) -> Wall {
    Wall {
        columns,
        rows: 250..620,
        hole: None,
    }
}

/// The light that a lamp throws on what is around it, fading outwards. It is made of small lamps two pixels apart, so that
/// a test can leave out those that don't shine on the land. They overlap: in the middle, the light is 1.27 times `light`.
fn light_around(place: (f64, f64), reach: f64, light: [f64; 3]) -> impl Iterator<Item = Lamp> {
    let steps = || (-60..=60).map(|step| 2.0 * f64::from(step));
    let points = steps().flat_map(move |x| steps().map(move |y| (x, y)));
    points.map(move |(x, y)| {
        let part = (-(x * x + y * y) / (2.0 * reach * reach)).exp();
        Lamp {
            place: (place.0 + x, place.1 + y),
            light: light.map(|light| part * light),
        }
    })
}

/// The same night with land that has so many times the light of the sky, such as in the light of a town.
fn with_bright_land(night: &MadeUpSequence, times: f64) -> MadeUpSequence {
    MadeUpSequence {
        foreground: night.foreground.map(|land| Foreground {
            light: night.sky.map(|light| times * light),
            ..land
        }),
        ..night.clone()
    }
}

/// The second night is so dark, and so short, that noise is nearly as strong as the light of the sky.
#[test]
fn masts_stay_intact_in_a_noisy_night() {
    /// Where they are, and how many pixels wide.
    const MASTS: [(u32, u32); 5] = [(100, 3), (300, 6), (500, 10), (700, 14), (900, 20)];
    let usual = noisy_night_with(MASTS.map(|(x, wide)| mast(x..x + wide)).to_vec());
    let dark = MadeUpSequence {
        frames: 8,
        sky: usual.sky.map(|light| light / 10.0),
        foreground: usual.foreground.map(|land| Foreground {
            light: land.light.map(|light| light / 12.0),
            ..land
        }),
        ..usual.clone()
    };
    // At its edges, so much noise can hide it.
    for (night, thinnest, edge) in [(usual, 3, 1), (dark, 10, 3)] {
        let stacked = stack(&night, FileType::Raw);

        for (first, wide) in MASTS.into_iter().filter(|(_, wide)| *wide >= thinnest) {
            for y in 254..620 {
                for x in first + edge..first + wide - edge {
                    let is_there = stacked.is_foreground(x, y);
                    assert!(is_there, "a mast is missing at ({x}, {y})");
                }
                // Where it meets the land, the corner is a little rounded.
                for x in [first - 6, first + wide + 5]
                    .into_iter()
                    .filter(|_| y < 612)
                {
                    let is_there = stacked.is_foreground(x, y);
                    assert!(!is_there, "({x}, {y}) is beside a mast");
                }
            }
        }
    }
}

/// The sky can be seen through the windows of a ruin. A bright star passes one of them. The second night is short, so
/// there is more noise, and the star leaves more of its light in the average. In the third one, the ruin is hardly
/// darker than the sky.
#[test]
fn windows_stay_open_in_a_noisy_night() {
    /// Where they are, and how many pixels wide and high.
    const WINDOWS: [(u32, u32); 5] = [(200, 16), (400, 24), (600, 32), (800, 48), (1000, 70)];
    const TOP: u32 = 500;
    let ruin = |(x, size)| Wall {
        columns: x - 40..x + 110,
        rows: 450..620,
        hole: Some((x..x + size, TOP..TOP + size)),
    };
    let long = noisy_night_with(WINDOWS.map(ruin).to_vec());
    let short = MadeUpSequence {
        frames: 10,
        ..long.clone()
    };
    let bright = with_bright_land(&long, 0.72);
    // Noise hides up to a thirteenth of a window in the short night.
    for (night, hidden) in [(long, 0.0), (short, 0.1), (bright, 0.0)] {
        let stacked = stack(&night, FileType::Raw);

        for (left, size) in WINDOWS {
            let closed = stacked.closed_in(left..left + size, TOP..TOP + size);
            let most = hidden * f64::from((size - 10).pow(2));
            assert!(
                closed as f64 <= most,
                "the window at {left} is closed at {closed} points"
            );
        }
    }
}

/// A ruin that is so wide and high that there is no open sky anywhere near its windows. Haze makes the sky darker
/// towards the horizon, so the sky in the lower window looks like that on both sides of the ruin, and not like that
/// above it.
#[test]
fn windows_deep_inside_a_ruin_stay_open() {
    const WINDOWS: [(u32, u32); 2] = [(450, 460), (700, 575)];
    const SIZE: u32 = 30;
    let part = |columns, hole| Wall {
        columns,
        rows: 200..620,
        hole,
    };
    let window = |(x, y)| part(x..x + SIZE, Some((x..x + SIZE, y..y + SIZE)));
    let [first, second] = WINDOWS.map(|(x, _)| x);
    let night = MadeUpSequence {
        haze: 0.5,
        ..noisy_night_with(vec![
            part(130..first, None),
            window(WINDOWS[0]),
            part(first + SIZE..second, None),
            window(WINDOWS[1]),
            part(second + SIZE..1070, None),
        ])
    };

    let stacked = stack(&night, FileType::Raw);

    for (left, top) in WINDOWS {
        let closed = stacked.closed_in(left..left + SIZE, top..top + SIZE);
        assert_eq!(closed, 0, "points of the window at {left} are closed");
    }
}

/// The moon rises, and in some nights the photographer changes the ISO after that. In a window of a ruin, and in a gap
/// between its walls, the sky looks almost like it does above, where the moon's light is taken away. Only the noise is a
/// little stronger there. A star that passes another window still leaves a trail after the moon has risen. One night is
/// short with few stars, and the camera stood on its side.
#[test]
fn the_moon_leaves_only_trails_in_windows_and_gaps() {
    const WINDOW: (Range<u32>, Range<u32>) = (400..430, 480..510);
    const GAP: (Range<u32>, Range<u32>) = (600..620, 350..480);
    const WINDOW_WITH_A_STAR: (Range<u32>, Range<u32>) = (800..830, 480..510);
    let part = |columns, top, hole| Wall {
        columns,
        rows: top..620,
        hole,
    };
    let night = noisy_night_with(vec![
        part(150..WINDOW.0.start, GAP.1.start, None),
        part(WINDOW.0, GAP.1.start, Some(WINDOW)),
        part(WINDOW.0.end..GAP.0.start, GAP.1.start, None),
        part(GAP.0, GAP.1.end, None),
        part(GAP.0.end..WINDOW_WITH_A_STAR.0.start, GAP.1.start, None),
        part(WINDOW_WITH_A_STAR.0, GAP.1.start, Some(WINDOW_WITH_A_STAR)),
        part(WINDOW_WITH_A_STAR.0.end..1050, GAP.1.start, None),
    ]);
    let with_a_moon = |first, moon| MadeUpSequence {
        moon: Some((first, night.sky.map(|light| moon * light))),
        ..night.clone()
    };
    // Close to such a moon, the sky is much brighter than on the other side of the picture.
    let with_a_moon_at = |x| MadeUpSequence {
        moving_glows: vec![MovingGlow::that_stays(
            Glow {
                place: (x, 400.0),
                reach: (300.0, 2000.0),
                light: night.sky.map(|light| 3.0 * light),
                turns: false,
            },
            20,
            night.frames,
        )],
        ..night.clone()
    };
    let nights = [
        MadeUpSequence {
            later_sensitivity: vec![(21, with_iso(200, 0.25))],
            ..with_a_moon(20, 3.0)
        },
        MadeUpSequence {
            later_sensitivity: vec![(40, with_iso(200, 0.25))],
            ..with_a_moon(20, 0.4)
        },
        // The ruin is brighter than the sky.
        MadeUpSequence {
            foreground: Some(Foreground {
                light: night.sky.map(|light| 1.5 * light),
                ..night.foreground.unwrap()
            }),
            ..with_a_moon(20, 0.4)
        },
        MadeUpSequence {
            frames: 14,
            stars: Star::all_over_the_sky(1500, 0.02, 1),
            camera: Camera {
                turned: vec![Turned::Left],
                ..noisy()
            },
            ..with_a_moon(6, 3.0)
        },
        with_a_moon_at(0.0),
        with_a_moon_at(1200.0),
    ];
    for mut night in nights {
        // Of very many stars, the one that is closest to the middle of the window long after the moon has risen.
        let later = night.middle(night.frames * 3 / 4);
        let to_the_window = |star: &Star| {
            let (x, y) = night.star_position(star, later);
            (x - 815.0).hypot(y - 495.0)
        };
        let passing = Star {
            colour: [1.0; 3],
            ..*(Star::all_over_the_sky(200_000, 1.0, 2).iter())
                .min_by(|a, b| to_the_window(a).total_cmp(&to_the_window(b)))
                .unwrap()
        };
        night.stars.push(passing.clone());

        let stacked = stack(&night, FileType::Raw);

        let light = |columns, rows| {
            let turned = night.camera.turned[0];
            let points = points(columns, rows).map(|point| upright(&night, turned, point));
            stacked.middle_light(points)
        };
        let compared = |columns: Range<u32>, rows, above: Range<u32>| {
            let (light, above) = (light(columns, rows), light(above, 100..200));
            std::array::from_fn::<_, 3, _>(|colour| light[colour] / above[colour])
        };
        let inside = |all: Range<u32>| all.start + 4..all.end - 4;
        for (columns, rows) in [WINDOW, GAP] {
            let light = compared(inside(columns.clone()), inside(rows), columns.clone());
            assert!(
                light.iter().all(|light| (0.9..1.3).contains(light)),
                "of {} frames, the sky at {columns:?} is {light:.2?} times as bright as above",
                night.frames
            );
        }
        let (x, y) = night.star_position(&passing, later);
        let [x, y] = [x, y].map(|side| side.round() as u32);
        let trail = compared(x..x + 1, y..y + 1, WINDOW_WITH_A_STAR.0);
        assert!(
            trail.iter().all(|light| *light > 3.0),
            "of {} frames, the trail in the window is only {trail:.2?} times as bright as the sky",
            night.frames
        );
    }
}

/// The low moon makes the sky brighter close to the horizon than above the ruin. So the sky right below an arch and right
/// beside its pillars needs the closest sky, which is below the arch too, and not the sky above.
#[test]
fn the_low_moon_leaves_no_bright_rim_in_an_arch() {
    // Of each square along its top and its sides, only a quarter is sky.
    const ARCH: (Range<u32>, Range<u32>) = (412..788, 364..600);
    let part = |columns, hole| Wall {
        columns,
        rows: 200..620,
        hole,
    };
    let night = noisy_night_with(vec![
        part(0..ARCH.0.start, None),
        part(ARCH.0, Some(ARCH)),
        part(ARCH.0.end..1200, None),
    ]);
    let moon = Glow {
        place: (600.0, 620.0),
        reach: (5000.0, 180.0),
        light: night.sky.map(|light| 1.2 * light),
        turns: false,
    };
    let night = MadeUpSequence {
        moving_glows: vec![MovingGlow::that_stays(moon, 10, night.frames)],
        ..night
    };

    let stacked = stack(&night, FileType::Raw);

    // Each place is compared with the sky further inside, close to the same height.
    for (place, columns, rows, inside) in [
        ("below the arch", 440..760, 365..370, (440..760, 420..500)),
        (
            "beside the left pillar",
            413..418,
            420..560,
            (560..640, 420..560),
        ),
        (
            "beside the right pillar",
            782..787,
            420..560,
            (560..640, 420..560),
        ),
    ] {
        let light = stacked.middle_light(points(columns, rows));
        let inside = stacked.middle_light(points(inside.0, inside.1));
        let compared: [f64; 3] = std::array::from_fn(|colour| light[colour] / inside[colour]);
        assert!(
            compared.iter().all(|light| (0.9..1.15).contains(light)),
            "{place}, the sky is {compared:.2?} times as bright as further inside"
        );
    }
}

/// A tower at the border of the picture, so there is hardly any sky on one side of its window. Close to it, there is.
#[test]
fn windows_at_the_border_of_the_picture_stay_open() {
    const COLUMNS: Range<u32> = 80..110;
    const ROWS: Range<u32> = 500..530;
    let part = |columns, hole| Wall {
        columns,
        rows: 440..620,
        hole,
    };
    let night = noisy_night_with(vec![
        part(0..COLUMNS.start, None),
        part(COLUMNS.start..160, Some((COLUMNS, ROWS))),
    ]);

    let stacked = stack(&night, FileType::Raw);

    let closed = stacked.closed_in(COLUMNS, ROWS);
    assert_eq!(closed, 0, "points of the window are closed");
}

/// A ruin stands in front of the glow of a town, so the sky behind it is brighter than the sky beside it. Around a lamp
/// on its wall, a ring of light is as bright as the sky beside it, and touches a window. The window shows the brighter
/// sky, so it is still a hole of its own.
#[test]
fn a_window_beside_a_lamp_in_the_glow_of_a_town_stays_open() {
    const WALL: Range<u32> = 450..750;
    const COLUMNS: Range<u32> = 588..612;
    const ROWS: Range<u32> = 520..550;
    let night = noisy_night_with(vec![Wall {
        columns: WALL,
        rows: 420..620,
        hole: Some((COLUMNS, ROWS)),
    }]);
    let lamp = light_around((688.0, 535.0), 40.0, night.sky.map(|light| 5.1 * light));
    let is_on_the_wall = |lamp: &Lamp| {
        let columns = f64::from(COLUMNS.end + 1)..f64::from(WALL.end - 1);
        columns.contains(&lamp.place.0) && lamp.place.1 > 421.0
    };
    let night = MadeUpSequence {
        glows: vec![Glow {
            place: (600.0, 460.0),
            reach: (100.0, 200.0),
            light: night.sky,
            turns: false,
        }],
        lamps: lamp.filter(is_on_the_wall).collect(),
        ..night
    };

    let stacked = stack(&night, FileType::Raw);

    let closed = stacked.closed_in(COLUMNS, ROWS);
    assert_eq!(closed, 0, "points of the window are closed");
}

/// A puddle shows the light of the sky too, but there is no sky beside it.
#[test]
fn puddles_far_below_the_horizon_are_foreground() {
    let puddle = |left: f64| {
        let steps = |count: u32| (0..count).map(|step| 2.0 * f64::from(step));
        steps(40).flat_map(move |x| steps(12).map(move |y| (left + x, 700.0 + y)))
    };
    let night = noisy_night_with(vec![]);
    // The spots are two pixels apart and overlap, so together they are brighter than each.
    let light = night.sky.map(|light| light / 1.27);
    let night = MadeUpSequence {
        lamps: [200.0, 600.0, 1000.0]
            .into_iter()
            .flat_map(puddle)
            .map(|place| Lamp { place, light })
            .collect(),
        foreground: night.foreground.map(|land| Foreground { top: 420, ..land }),
        ..night
    };

    let stacked = stack(&night, FileType::Raw);

    let sky = stacked.sky_in(440..800);
    assert!(sky < 50, "{sky} points on the land count as sky");
}

/// In the light of a town, a mast is only a little darker than the sky, and noise blurs its border.
#[test]
fn bright_masts_stay_intact_in_a_noisy_night() {
    const MASTS: [(u32, u32); 4] = [(200, 8), (450, 12), (700, 16), (950, 20)];
    let night = MadeUpSequence {
        frames: 30,
        ..with_bright_land(
            &noisy_night_with(MASTS.map(|(x, wide)| mast(x..x + wide)).to_vec()),
            0.78,
        )
    };

    let stacked = stack(&night, FileType::Raw);

    for (left, wide) in MASTS {
        let points = (left + 2..left + wide - 2).flat_map(|x| (260..610).map(move |y| (x, y)));
        let missing = points
            .clone()
            .filter(|&(x, y)| !stacked.is_foreground(x, y))
            .count();
        let all = points.count();
        assert!(
            20 * missing < all,
            "{missing} of {all} points of the mast at {left} are missing"
        );
    }
}

/// Between the glows of two towns, the sky is darker than on both sides. A mast that stands there is still darker.
#[test]
fn dark_sky_beside_a_mast_is_sky() {
    for (reach, light) in [(110.0, 1.0), (80.0, 1.0), (80.0, 2.0)] {
        let town = |x| Glow {
            place: (x, 420.0),
            reach: (reach, 290.0),
            light: [0.030, 0.024, 0.020].map(|colour| light * colour),
            turns: false,
        };
        let night = MadeUpSequence {
            frames: 30,
            glows: vec![town(600.0 - 2.0 * reach), town(600.0 + 2.0 * reach)],
            ..noisy_night_with(vec![mast(600..606)])
        };

        let stacked = stack(&night, FileType::Raw);

        for (x, y) in (0..1200).flat_map(|x| (0..612).map(move |y| (x, y))) {
            let is_foreground = stacked.is_foreground(x, y);
            let from_mast = x.abs_diff(603);
            assert!(!is_foreground || from_mast < 10, "({x}, {y}) is sky");
            assert!(
                is_foreground || from_mast > 1 || y < 254,
                "the mast is missing at ({x}, {y})"
            );
        }
    }
}

/// The crown of a tree on a trunk that is too thin for the first, coarse line, so that it seems to float in the sky.
#[test]
fn a_large_tree_on_a_thin_trunk_is_foreground() {
    let crown = Wall {
        columns: 300..800,
        rows: 100..500,
        hole: None,
    };
    let trunk = Wall {
        columns: 548..552,
        rows: 500..620,
        hole: None,
    };
    let night = noisy_night_with(vec![crown, trunk]);

    let stacked = stack(&night, FileType::Raw);

    for (x, y) in (303..797).flat_map(|x| (103..497).map(move |y| (x, y))) {
        let is_there = stacked.is_foreground(x, y);
        assert!(is_there, "the crown has a hole at ({x}, {y})");
    }
}

/// Street lamps close to the skyline are far brighter than the sky, so they are no holes in the land. Only where the
/// light of each one fades, a few points look like the sky.
#[test]
fn street_lamps_are_not_holes() {
    let lamp = |n: u32| Lamp {
        place: (100.0 * f64::from(n), 660.0),
        light: [0.3, 0.3, 0.36],
    };
    let night = MadeUpSequence {
        lamps: (1..11).map(lamp).collect(),
        ..noisy_night_with(vec![])
    };

    let stacked = stack(&night, FileType::Raw);

    let sky = stacked.sky_in(632..700);
    // Ten lamps have 11 such points. If anything brighter than the sky were a hole, there would be 202.
    assert!(sky < 50, "{sky} points of the lamps count as sky");
}

/// The light of a lamp on the land fades outwards. Somewhere it is as bright as the sky, but on the inner side of that
/// ring the land is brighter still, so it is no hole.
#[test]
fn lamp_light_on_the_land_is_not_a_hole() {
    let light_on_the_land = |(left, light): (f64, f64)| {
        light_around(
            (left, 700.0),
            35.0,
            [0.5, 0.6, 1.0].map(|part| part * light),
        )
    };
    let night = MadeUpSequence {
        lamps: [(200.0, 0.02), (600.0, 0.05), (1000.0, 0.15)]
            .into_iter()
            .flat_map(light_on_the_land)
            .filter(|lamp| lamp.place.1 > 625.0)
            .collect(),
        ..noisy_night_with(vec![])
    };

    let stacked = stack(&night, FileType::Raw);

    let sky = stacked.sky_in(632..800);
    assert!(sky < 50, "{sky} points on the land count as sky");
}

/// Still water in a dark valley shows the light of the sky, but no stars. It looks like a hole in the land. No star
/// comes close to the valley, so its light is exactly that of the sky above.
#[test]
fn a_lake_is_not_a_hole() {
    let valley = Wall {
        columns: 0..1200,
        rows: 450..620,
        hole: Some((300..900, 470..560)),
    };
    let mut night = MadeUpSequence {
        foreground: Some(Foreground {
            top: 620,
            rocks: 0.0,
            ..LAND
        }),
        walls: vec![valley],
        sea: Some(Sea {
            top: 460,
            waves: 0.0,
        }),
        stars: (1..8).flat_map(stars_in_a_large_picture).collect(),
        camera: Camera::default(),
        ..large_night()
    };
    night.stars.retain(|star| star.distance < 180.0);

    let stacked = stack(&night, FileType::Raw);

    for (x, y) in (303..897).flat_map(|x| (473..557).map(move |y| (x, y))) {
        assert!(stacked.is_foreground(x, y), "({x}, {y}) is in the lake");
    }
}

/// The sea is as bright as the sky and has its colour, so there is no edge between them. Only the waves are never the
/// same. The second night is short and noisy: with slightly lower waves, its sea would look like the sky.
#[test]
fn the_sea_is_foreground_although_it_looks_like_the_sky() {
    /// The waves start somewhere in a square of 8 pixels.
    const CLOSE: u32 = 12;
    let long = MadeUpSequence {
        // So many average the waves out.
        frames: 60,
        sea: Some(Sea {
            top: 170,
            waves: 0.2,
        }),
        ..Default::default()
    };
    let noisy = MadeUpSequence {
        frames: 30,
        sea: Some(Sea {
            top: 170,
            waves: 0.19,
        }),
        camera: noisy(),
        ..Default::default()
    };
    for (night, file_type) in [(long, FileType::Tiff16), (noisy, FileType::Raw)] {
        let stacked = stack(&night, file_type);

        for (x, y) in (0..night.width).flat_map(|x| (0..night.height).map(move |y| (x, y))) {
            if y.abs_diff(170) >= CLOSE {
                assert_eq!(stacked.is_foreground(x, y), y > 170, "at ({x}, {y})");
            }
        }
    }
}

/// Part of the Milky Way moves across the sky, so the light there changes too, but only slowly.
#[test]
fn the_sea_is_found_below_a_sky_that_turns() {
    const TOP: u32 = 560;
    let night = MadeUpSequence {
        frames: 60,
        glows: vec![Glow {
            place: (350.0, 300.0),
            reach: (80.0, 250.0),
            light: [0.010, 0.010, 0.012],
            turns: true,
        }],
        sea: Some(Sea {
            top: TOP,
            waves: 0.2,
        }),
        foreground: Some(Foreground {
            top: 740,
            rocks: 0.0,
            ..LAND
        }),
        stars: stars_in_a_large_picture(1),
        ..large_night()
    };

    let stacked = stack(&night, FileType::Raw);

    for (x, y) in (0..night.width).flat_map(|x| (0..night.height).map(move |y| (x, y))) {
        if y.abs_diff(TOP) >= 12 {
            assert_eq!(stacked.is_foreground(x, y), y > TOP, "at ({x}, {y})");
        }
    }
}

/// Part of the Milky Way moves across the sky, so in some places the light changes a little from each frame to the next.
/// Nothing shines on them, so all frames count there.
#[test]
fn light_that_moves_through_the_sky_leaves_no_dark_patches() {
    /// How far from each other the places are that are compared, and how wide and high they are.
    const APART: usize = 30;
    const SIZE: u32 = 24;
    let night = MadeUpSequence {
        frames: 16,
        exposure_seconds: 598.0,
        glows: vec![Glow {
            place: (350.0, 300.0),
            reach: (80.0, 250.0),
            light: [0.10, 0.10, 0.12],
            turns: true,
        }],
        foreground: Some(Foreground {
            top: 740,
            rocks: 0.0,
            ..LAND
        }),
        ..large_night()
    };
    let light_of_frames: Vec<_> = (0..night.frames).map(|frame| night.light(frame)).collect();
    let with_stars = MadeUpSequence {
        stars: stars_in_a_large_picture(1),
        ..night.clone()
    };

    let stacked = stack(&with_stars, FileType::Raw);

    let middle = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    let columns = (0..night.width - SIZE).step_by(APART);
    for (left, top) in columns.flat_map(|x| (0..700).step_by(APART).map(move |y| (x, y))) {
        let points = (left..left + SIZE).flat_map(|x| (top..top + SIZE).map(move |y| (x, y)));
        let points: Vec<_> = points.map(|(x, y)| stacked.light(x, y)).collect();
        let centre = (top + SIZE / 2) * night.width + left + SIZE / 2;
        let compared = [0, 1, 2].map(|colour| {
            let of_frames = light_of_frames
                .iter()
                .map(|light| light[centre as usize][colour]);
            let own = points.iter().map(|light| light[colour]);
            middle(own.collect()) / middle(of_frames.collect())
        });
        assert!(
            compared.iter().all(|compared| *compared > 0.9),
            "the sky at ({left}, {top}) is {compared:.2?} times as bright as in the middle frame"
        );
    }
}

/// Something small on a pole that is too thin to be seen.
#[test]
fn a_weather_vane_is_foreground() {
    let vane = Wall {
        columns: 600..614,
        rows: 300..314,
        hole: None,
    };

    let stacked = stack(&noisy_night_with(vec![vane]), FileType::Raw);

    for (x, y) in (602..612).flat_map(|x| (302..312).map(move |y| (x, y))) {
        let is_there = stacked.is_foreground(x, y);
        assert!(is_there, "the vane is missing at ({x}, {y})");
    }
}

/// The twigs of a tree. Stars shine through between them, so in most places around there the sky is half hidden.
#[test]
fn twigs_close_together_stay_intact() {
    let twigs: Vec<_> = (90..170).step_by(8).collect();
    let twig = |&x: &u32| Wall {
        columns: x..x + 4,
        rows: 40..180,
        hole: None,
    };
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        walls: twigs.iter().map(twig).collect(),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    for y in 44..180 {
        for x in &twigs {
            let is_there = stacked.is_foreground(x + 1, y);
            assert!(is_there, "the twig at {x} is missing at {y}");
        }
        for x in [80, 180] {
            assert!(!stacked.is_foreground(x, y), "({x}, {y}) is beside them");
        }
    }
}

/// The air right above the horizon takes away half of the light. That is as much as some land differs from the sky,
/// but it happens little by little.
#[test]
fn a_sky_that_fades_towards_the_horizon_is_sky() {
    let night = MadeUpSequence {
        stars: crowded_sky(),
        foreground: Some(LAND),
        haze: 0.5,
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_skyline_is_right(&night, &stacked, 3);
}

/// Whatever fades smoothly into the sky is sky: the glow of a town, the Milky Way, the light around the moon. This
/// draws all kinds of them at random. Stars drown in them, so only the light itself tells that they are sky.
#[test]
fn smooth_light_in_the_sky_is_not_land() {
    /// In the last one, the sky between two rocks is much darker than above them.
    const NIGHTS: [u32; 13] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 260];
    const AT_ONCE: usize = 4;
    thread::scope(|scope| {
        for first in 0..AT_ONCE {
            scope.spawn(move || {
                for &number in NIGHTS.iter().skip(first).step_by(AT_ONCE) {
                    let night = night_with_glows(number);

                    let stacked = stack(&night, FileType::Raw);

                    println!("In night {number}, the glows are {:?}", night.glows);
                    assert_skyline_is_right(&night, &stacked, 8);
                }
            });
        }
    });
}

/// Three glows fill the whole sky of a small picture, so its light changes everywhere. The land is an edge even so.
#[test]
fn land_below_a_sky_full_of_glows_is_found() {
    let glow = |place, reach, light| Glow {
        place,
        reach,
        light,
        turns: false,
    };
    let night = MadeUpSequence {
        stars: crowded_sky().into_iter().step_by(3).collect(),
        glows: vec![
            glow((241.0, 47.0), (37.0, 36.0), [0.022, 0.017, 0.022]),
            glow((193.0, 90.0), (40.0, 56.0), [0.024, 0.019, 0.024]),
            glow((148.0, 31.0), (62.0, 33.0), [0.042, 0.042, 0.022]),
        ],
        foreground: Some(LAND),
        exposure_seconds: 58.0,
        camera: noisy(),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Raw);

    let part_of_sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    let rows: u32 = (0..night.width).map(|x| LAND.top_at(x)).sum();
    let is_sky = f64::from(rows) / f64::from(night.width * night.height);
    // Light as steep as this can still hide a corner of the sky.
    assert!(
        (part_of_sky - is_sky).abs() < 0.03,
        "{part_of_sky:.3} of the picture is sky, and it should be {is_sky:.3}"
    );
}

/// Few stars for a picture that is 1200 pixels wide, around a pole inside it.
fn stars_in_a_large_picture(seed: u32) -> Vec<Star> {
    let mut random = Random::new(seed);
    let star = |_| {
        let light = 0.05 + 0.8 * random.uniform().powi(4);
        Star {
            // As many in each part of the sky.
            distance: 950.0 * random.uniform().sqrt(),
            angle: 360.0 * random.uniform(),
            colour: [light; 3],
        }
    };
    (0..300).map(star).collect()
}

/// A large picture that these stars turn in.
fn large_night() -> MadeUpSequence {
    MadeUpSequence {
        width: 1200,
        height: 800,
        pole: (700.0, 250.0),
        foreground: Some(Foreground {
            top: 620,
            rocks: 80.0,
            ..LAND
        }),
        exposure_seconds: 58.0,
        camera: noisy(),
        ..Default::default()
    }
}

/// Up to three glows. Some stand still and some turn with the stars.
fn night_with_glows(number: u32) -> MadeUpSequence {
    let mut random = Random::new(number);
    let glows = (0..1 + number % 3).map(|_| {
        let light = random.between(0.02, 0.08);
        let colour = [1.0, random.between(0.6, 1.0), random.between(0.4, 1.0)];
        Glow {
            place: (random.between(0.0, 1200.0), random.between(0.0, 650.0)),
            reach: (random.between(80.0, 300.0), random.between(40.0, 120.0)),
            light: colour.map(|part| part * light),
            turns: random.happens(0.5),
        }
    });
    let mut night = MadeUpSequence {
        glows: glows.collect(),
        ..large_night()
    };
    let is_seen = |star: &Star| {
        let (x, y) = night.star_position(star, 0.0);
        night.glows.iter().all(|glow| {
            let right = (x - glow.place.0) / glow.reach.0;
            let down = (y - glow.place.1) / glow.reach.1;
            right.hypot(down) > 1.5
        })
    };
    let stars = stars_in_a_large_picture(1000 + number).into_iter();
    night.stars = stars.filter(is_seen).collect();
    night
}

/// The light of lamps, such as on masts, makes the sky beside them no darker, nor the sky between two of them.
#[test]
fn the_sky_beside_lamps_is_sky() {
    let lamp = |n: u32| {
        let reach = 4.0 + 2.0 * f64::from(n);
        Glow {
            place: (100.0 + 200.0 * f64::from(n), 300.0),
            reach: (reach, reach),
            light: [0.9, 0.85, 0.7],
            turns: false,
        }
    };
    let night = MadeUpSequence {
        frames: 30,
        glows: (0..6).map(lamp).collect(),
        ..noisy_night_with(vec![])
    };

    let stacked = stack(&night, FileType::Raw);

    let is_lit = |(x, y): (u32, u32)| {
        night.glows.iter().any(|lamp| {
            let away = (f64::from(x) - lamp.place.0).hypot(f64::from(y) - lamp.place.1);
            away < 4.0 * lamp.reach.0
        })
    };
    let sky = (0..night.width).flat_map(|x| (0..600).map(move |y| (x, y)));
    let land = sky.filter(|&place| !is_lit(place) && stacked.is_foreground(place.0, place.1));
    let land = land.count();
    assert!(
        land < 50,
        "{land} points of the sky beside the lamps count as land"
    );
}

/// Small dark clouds have a softer border than whatever stands in front of the sky.
#[test]
fn small_dark_clouds_are_sky() {
    let mut night = MadeUpSequence {
        frames: 30,
        ..noisy_night_with(vec![])
    };
    let cloud = |n: u32| {
        let reach = 9.0 + f64::from(n);
        Glow {
            place: (100.0 + 200.0 * f64::from(n), 300.0),
            reach: (4.0 * reach, reach),
            light: night.sky.map(|light| -0.6 * light),
            turns: false,
        }
    };
    night.glows = (0..6).map(cloud).collect();

    let stacked = stack(&night, FileType::Raw);

    let land = stacked.foreground_in(0..600);
    assert!(land < 50, "{land} points of the clouds count as land");
}

/// The moon moves with the stars and leaves a wide band of light, in which none of them can be seen.
#[test]
fn the_light_around_the_moon_is_sky() {
    let place = (640.0, 420.0);
    let light = |reach, light| Glow {
        place,
        reach: (reach, reach),
        light: [light, 0.98 * light, 0.9 * light],
        turns: true,
    };
    let night = MadeUpSequence {
        frames: 40,
        glows: vec![light(4.0, 1.0), light(18.0, 0.3), light(90.0, 0.03)],
        stars: stars_in_a_large_picture(1),
        ..large_night()
    };

    let stacked = stack(&night, FileType::Raw);

    assert_skyline_is_right(&night, &stacked, 8);
}

/// The first frames are from the dusk, so the foreground and the night sky don't come from the same ones. The light
/// must not jump from one row to the next, except where the land begins.
#[test]
fn no_seam_shows_along_the_skyline() {
    let land = Foreground { rocks: 0.0, ..LAND };
    let night = MadeUpSequence {
        frames: 60,
        dusk: Some(Dusk {
            light: [0.08, 0.12, 0.2],
            halves_after: 4.0,
        }),
        foreground: Some(land),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // The middle one in a row is no star.
    let light_of_row = |y: u32| {
        [0, 1, 2].map(|colour| {
            let row = (0..night.width).map(|x| stacked.light(x, y)[colour]);
            let mut row: Vec<_> = row.collect();
            row.sort_by(f64::total_cmp);
            row[row.len() / 2]
        })
    };
    for y in (land.top - 30..land.top + 30).filter(|&y| y != land.top) {
        let [above, light] = [y - 1, y].map(light_of_row);
        let is_smooth = (0..3).all(|n| (light[n] / above[n] - 1.0).abs() < 0.01);
        assert!(
            is_smooth,
            "row {y} has {light:.4?}, the one above {above:.4?}"
        );
    }
}

/// Without enough stars nobody knows where the sky is, and a plain stack is only the brightest light. In both, the
/// picture stays as it was, and the command says why there is no skyline.
#[test]
fn without_a_skyline_the_command_says_why() {
    let starless = MadeUpSequence {
        stars: Vec::new(),
        foreground: Some(LAND),
        ..Default::default()
    };
    let starry = MadeUpSequence {
        foreground: Some(LAND),
        ..Default::default()
    };
    for (night, options, reason) in [
        (
            &starless,
            &["--draw-skyline"][..],
            "because that takes the sky model",
        ),
        (
            &starry,
            &["--draw-skyline", "--plain"],
            "because a plain stack has no foreground of its own",
        ),
    ] {
        let photos = tempfile::tempdir().unwrap();
        night.write(photos.path(), FileType::Tiff16).unwrap();
        assert_no_skyline(options, photos.path(), reason);
    }
    // A project can ask for a plain stack too.
    let photos = tempfile::tempdir().unwrap();
    starry.write(photos.path(), FileType::Tiff16).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let project = elsewhere.path().join("project.json");
    let settings = json!({ "version": 1, "photos": photos.path(), "plain": true });
    fs::write(&project, settings.to_string()).unwrap();
    let reason = "because a plain stack has no foreground of its own";
    assert_no_skyline(&["--draw-skyline"], &project, reason);
}

#[track_caller]
fn assert_no_skyline(options: &[&str], input: &Path, reason: &str) {
    let out = tempfile::tempdir().unwrap();
    // It is from an earlier stack.
    fs::write(out.path().join("skyline.tif"), "old").unwrap();

    let output = run(options, input, out.path());

    assert!(output.status.success());
    assert!(!out.path().join("skyline.tif").exists());
    let said = String::from_utf8(output.stdout).unwrap();
    let expected = format!("There is no skyline.tif, {reason}");
    assert!(said.contains(&expected), "it said: {said}");
}

/// They pass so little of it that what a place without stars costs is nearly nothing.
#[test]
fn a_handful_of_stars_are_enough_in_a_large_picture() {
    let night = MadeUpSequence {
        width: 6000,
        height: 4000,
        frames: 3,
        stars: MadeUpSequence::default().stars[..25].to_vec(),
        foreground: Some(Foreground {
            top: 3400,
            rocks: 0.0,
            ..LAND
        }),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    assert!((sky - 3400.0 / 4000.0).abs() < 0.01, "{sky} of it is sky");
}

#[test]
fn the_report_says_how_much_of_the_picture_is_sky() {
    let night = MadeUpSequence {
        foreground: Some(Foreground { rocks: 0.0, ..LAND }),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let sky = stacked.report["skyline"]["part_of_sky"].as_f64().unwrap();
    assert!((sky - 180.0 / 240.0).abs() < 0.01, "{sky} of it is sky");
    let said = &stacked.said;
    assert!(said.contains("tinted in skyline.tif"), "it said: {said}");
}
