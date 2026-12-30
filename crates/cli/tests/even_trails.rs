//! Checks that trails stay even and the sky stays dark when the settings change or the night starts at dusk.

use std::fs;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output};

use image::{ImageBuffer, Rgb};
use made_up_sequences::{
    Camera, Clouds, Details, Dusk, FileType, Foreground, Lamp, MadeUpSequence, Sensitivity, Star,
};
use serde_json::{Value, json};

mod command;
mod srgb;

use srgb::to_light;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

const LAND: Foreground = Foreground {
    top: 180,
    light: [0.006, 0.005, 0.004],
    rocks: 0.0,
};

/// What the command made of a night.
struct Stacked {
    picture: Picture,
    report: Value,
    /// What it wrote for the photographer.
    said: String,
}

fn run(options: &[&str], photos: &Path, out: &Path) -> Output {
    let mut command = Command::new(command::path());
    command.args(["stack", "--on", "processor"]).args(options);
    command.arg(photos).arg("--out").arg(out).output().unwrap()
}

#[track_caller]
fn stack(night: &MadeUpSequence, file_type: FileType) -> Stacked {
    stack_with(&[], night, file_type, |_, _| {})
}

/// `change` can change what the camera writes about each frame.
#[track_caller]
fn stack_with(
    options: &[&str],
    night: &MadeUpSequence,
    file_type: FileType,
    change: impl Fn(u32, &mut Details),
) -> Stacked {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write_with(photos.path(), file_type, change).unwrap();
    let output = run(options, photos.path(), out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    Stacked {
        picture: image::open(out.path().join("stack.tif"))
            .unwrap()
            .into_rgb16(),
        report: serde_json::from_slice(&fs::read(out.path().join("report.json")).unwrap()).unwrap(),
        said: String::from_utf8(output.stdout).unwrap(),
    }
}

/// The linear light at a point, blended from the four pixels around it. `None` near the edge and outside.
fn light(picture: &Picture, (x, y): (f64, f64)) -> Option<[f64; 3]> {
    let (width, height) = picture.dimensions();
    let is_inside =
        x >= 1.0 && y >= 1.0 && x < f64::from(width) - 2.0 && y < f64::from(height) - 2.0;
    is_inside.then(|| {
        let mut sum = [0.0; 3];
        for (down, right) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let share = |place: f64, second: u32| {
                if second == 1 {
                    place.fract()
                } else {
                    1.0 - place.fract()
                }
            };
            let pixel = picture.get_pixel(x as u32 + right, y as u32 + down);
            for (sum, value) in sum.iter_mut().zip(pixel.0) {
                *sum += share(x, right) * share(y, down) * to_light(value);
            }
        }
        sum
    })
}

/// How much light a star's trail has in the middle of the piece that it drew in a frame, added up across the trail.
/// `None` if a part of that isn't in the picture or is land.
fn trail_light(
    night: &MadeUpSequence,
    star: &Star,
    frame: u32,
    picture: &Picture,
) -> Option<[f64; 3]> {
    const STEP: f64 = 0.25;
    let (x, y) = night.star_position(star, night.middle(frame));
    let outwards = [x - night.pole.0, y - night.pole.1].map(|side| side / star.distance);
    let land = night.foreground.map(|land| f64::from(land.top));
    if land.is_some_and(|top| y + 5.0 > top) {
        return None;
    }
    let mut sum = [0.0; 3];
    for step in -12..=12 {
        let away = f64::from(step) * STEP;
        let light = light(picture, (x + away * outwards[0], y + away * outwards[1]))?;
        (0..3).for_each(|colour| sum[colour] += STEP * (light[colour] - night.sky[colour]));
    }
    Some(sum)
}

/// Every trail has to be as bright and to have the same colours as in a night without any trouble, all along its way in
/// these frames. The `tolerance` is a part of its light. It has to be 0.03 at least, because which frames make the night
/// sky changes a little how the gaps are closed. With more, nobody would notice a frame that is evened out badly.
#[track_caller]
fn assert_trails_as_in(
    easy_night: &MadeUpSequence,
    stacked: &Stacked,
    frames: impl Iterator<Item = u32> + Clone,
    tolerance: f64,
) {
    assert_same_trails(
        easy_night,
        stacked,
        &stack(easy_night, FileType::Tiff16),
        frames,
        tolerance,
    );
}

/// The same for the trails of another stack.
#[track_caller]
fn assert_same_trails(
    easy_night: &MadeUpSequence,
    stacked: &Stacked,
    expected: &Stacked,
    frames: impl Iterator<Item = u32> + Clone,
    tolerance: f64,
) {
    let mut checked = 0;
    for star in &easy_night.stars {
        for frame in frames.clone() {
            let light = |stacked: &Stacked| trail_light(easy_night, star, frame, &stacked.picture);
            let Some(expected) = light(expected) else {
                continue;
            };
            let share = light(stacked).unwrap();
            let share = [0, 1, 2].map(|colour| share[colour] / expected[colour]);
            assert!(
                share.iter().all(|share| (share - 1.0).abs() < tolerance),
                "{star:?} is {share:.3?} times as bright as it should be in frame {frame}"
            );
            checked += 1;
        }
    }
    let frames = frames.count();
    assert!(checked > 8 * frames, "only {checked} pieces to check");
}

/// The brightest light that a night has at each pixel, without any camera or noise.
fn trails_as_drawn(night: &MadeUpSequence) -> Vec<[f64; 3]> {
    let mut frames = (0..night.frames).map(|frame| night.light(frame));
    let first = frames.next().unwrap();
    frames.fold(first, |mut brightest, light| {
        for (brightest, light) in brightest.iter_mut().zip(light) {
            (0..3).for_each(|n| brightest[n] = brightest[n].max(light[n]));
        }
        brightest
    })
}

/// How many pixels between the trails are by so much brighter than they were drawn, in any colour.
fn brighter_than_drawn(picture: &Picture, drawn: &[[f64; 3]], by: f64) -> usize {
    const BETWEEN_TRAILS: f64 = 0.03;
    let is_brighter = |(pixel, drawn): &(&Rgb<u16>, &[f64; 3])| {
        (0..3).any(|n| drawn[n] < BETWEEN_TRAILS && to_light(pixel[n]) - drawn[n] > by)
    };
    picture.pixels().zip(drawn).filter(is_brighter).count()
}

/// Checks that hardly any piece of the trails is missing in these rows: less than one pixel in `most`.
#[track_caller]
fn assert_all_trails(
    picture: &Picture,
    drawn: &[[f64; 3]],
    rows: Range<u32>,
    least: f64,
    most: u32,
) {
    let (mut bright, mut missing) = (0, 0);
    for ((_, y, pixel), drawn) in picture.enumerate_pixels().zip(drawn) {
        if rows.contains(&y) && drawn[1] > least {
            bright += 1;
            missing += u32::from((0..3).any(|n| to_light(pixel[n]) < 0.5 * drawn[n]));
        }
    }
    assert!(bright > 1000, "only {bright} pixels to check");
    assert!(
        missing * most < bright,
        "{missing} of {bright} pixels are missing"
    );
}

/// In how many frames a star of at least this brightness is missing although its trail is there before and after them.
/// Behind the land, a trail ends.
fn holes(night: &MadeUpSequence, picture: &Picture, faintest: f64) -> usize {
    let mut holes = 0;
    for star in (night.stars.iter()).filter(|star| star.colour[1] > faintest) {
        // The frames since the trail was last there. `None` if it wasn't there yet.
        let mut missing = None;
        for frame in 0..night.frames {
            let (x, y) = night.star_position(star, night.middle(frame));
            let is_above_land = night.foreground.is_none_or(|land| {
                let around = (x - 3.0).max(0.0) as u32..(x + 4.0).max(0.0) as u32;
                around
                    .into_iter()
                    .all(|x| y + 3.0 < f64::from(land.top_at(x)))
            });
            // one colour: this only counts where a trail is. Other tests compare its colours.
            let Some([_, green, _]) = light(picture, (x, y)).filter(|_| is_above_land) else {
                missing = None;
                continue;
            };
            if green > 0.5 * star.colour[1] {
                holes += missing.replace(0).unwrap_or(0);
            } else if let Some(missing) = &mut missing {
                *missing += 1;
            }
        }
    }
    holes
}

/// The linear light of every pixel that is further from all trails than they are wide.
fn between_trails(
    night: &MadeUpSequence,
    picture: &Picture,
) -> impl Iterator<Item = ((u32, u32), [f64; 3])> {
    let far_from_trails = move |x: u32, y: u32| {
        let from_pole = (f64::from(x) - night.pole.0).hypot(f64::from(y) - night.pole.1);
        let mut stars = night.stars.iter();
        stars.all(|star| (from_pole - star.distance).abs() > 3.4)
    };
    (picture.enumerate_pixels())
        .filter(move |&(x, y, _)| far_from_trails(x, y))
        .map(|(x, y, pixel)| ((x, y), pixel.0.map(to_light)))
}

/// Between the trails there may be nothing but the sky.
#[track_caller]
fn assert_sky_between_trails(night: &MadeUpSequence, stacked: &Stacked, tolerance: f64) {
    let mut checked = 0;
    for ((x, y), light) in between_trails(night, &stacked.picture) {
        for (light, sky) in light.into_iter().zip(night.sky) {
            assert!(
                (light - sky).abs() < tolerance,
                "({x}, {y}) is {light:?}, and the sky is {sky:?}"
            );
        }
        checked += 1;
    }
    assert!(checked > 1000, "only {checked} pixels to check");
}

/// How bright most of the land is, as a part of what it should be, in the colour that is the furthest off.
fn land_light(land: Foreground, picture: &Picture) -> f64 {
    let of_colour = |n: usize| {
        let rows = picture.rows().skip(land.top as usize);
        let mut light: Vec<_> = rows.flatten().map(|pixel| to_light(pixel[n])).collect();
        light.sort_by(f64::total_cmp);
        light[light.len() / 2] / land.light[n]
    };
    let off = |light: &f64| (light - 1.0).abs();
    let colours = [0, 1, 2].map(of_colour).into_iter();
    colours.max_by(|a, b| off(a).total_cmp(&off(b))).unwrap()
}

fn at(iso: u32, strength: f64) -> Sensitivity {
    Sensitivity {
        iso: Some(iso),
        aperture: Some(2.8),
        strength,
    }
}

/// Where nothing has to be evened out, bright trails are as bright as in the plain stack, up to the edge of the picture.
/// So many stars are close to each other there that their light could be mistaken for noise.
#[test]
fn a_night_without_any_trouble_stays_as_it_is() {
    let night = MadeUpSequence {
        frames: 60,
        ..MadeUpSequence::of_a_whole_sky()
    };

    let stacked = stack(&night, FileType::Tiff16);
    let plain = stack_with(&["--plain"], &night, FileType::Tiff16, |_, _| {});

    let mut checked = 0;
    for ((x, y, pixel), plain) in (stacked.picture.enumerate_pixels()).zip(plain.picture.pixels()) {
        let [light, plain] = [pixel, plain].map(|pixel| pixel.0.map(to_light));
        if plain[1] > 0.2 {
            assert!(
                (0..3).all(|n| light[n] > 0.8 * plain[n]),
                "({x}, {y}) is {light:.3?} and not {plain:.3?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 10_000, "only {checked} pixels to check");
}

/// The other tests compare a night with one that has no trouble. That one has to be right too: as bright as if the shutter
/// had never closed. Turned frames lose a little of the sharpest light, so a stricter limit would fail. With a looser one,
/// joins could be darker than the 90% of their brightness that they have to keep.
#[test]
fn trails_without_any_trouble_are_as_bright_as_the_stars() {
    let night = MadeUpSequence::default();

    let stacked = stack(&night, FileType::Tiff16);

    let every_moment = night.at_every_moment();
    let expected = stack_with(&["--plain"], &every_moment, FileType::Tiff16, |_, _| {});
    assert_same_trails(&night, &stacked, &expected, 0..night.frames, 0.09);
}

/// The settings say 4 times as sensitive, and the camera really is 4.5 times.
#[test]
fn a_change_of_the_iso_leaves_no_step_in_the_trails() {
    let easy_night = MadeUpSequence::default();
    let night = MadeUpSequence {
        sensitivity: at(400, 1.0 / 4.5),
        later_sensitivity: vec![(12, at(1600, 1.0))],
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.03);
    assert_sky_between_trails(&night, &stacked, 0.001);
}

/// The aperture alone is changed, by a stop: f/4 is a circle with half the area of f/2.8.
#[test]
fn a_change_of_the_aperture_leaves_no_step_in_the_trails() {
    let easy_night = MadeUpSequence::default();
    let closed = Sensitivity {
        aperture: Some(4.0),
        ..at(1600, 0.45)
    };
    let night = MadeUpSequence {
        sensitivity: closed,
        later_sensitivity: vec![(12, at(1600, 1.0))],
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.03);
    let by_settings = stacked.report["settings_changes"][0]["by_settings"].as_f64();
    assert!(
        (by_settings.unwrap() - 2.04).abs() < 0.01,
        "{by_settings:?}"
    );
}

/// The lens slowly fogs up. How much fainter that makes the stars from frame to frame isn't due to the new settings.
#[test]
fn a_slow_change_goes_on_across_a_change_of_the_iso() {
    const CHANGE: u32 = 12;
    const FOG: f64 = 0.97;
    let strength = |frame: u32| FOG.powi(frame as i32) * if frame < CHANGE { 0.25 } else { 1.0 };
    let iso = |frame: u32| if frame < CHANGE { 400 } else { 1600 };
    let night = MadeUpSequence {
        sensitivity: at(400, 0.25),
        later_sensitivity: (1..24)
            .map(|frame| (frame, at(iso(frame), strength(frame))))
            .collect(),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let change = &stacked.report["settings_changes"][0];
    for kind in ["by_stars", "used"] {
        let times = change[kind].as_f64().unwrap();
        assert!((times / 4.0 - 1.0).abs() < 0.01, "{change}");
    }
}

/// Whoever changes the settings touches the camera.
#[test]
fn the_stars_are_compared_although_the_camera_was_pushed_at_the_change() {
    let night = MadeUpSequence {
        sensitivity: at(400, 1.0 / 4.5),
        later_sensitivity: vec![(12, at(1600, 1.0))],
        moved: Some((12, (14.0, -9.0))),
        ..MadeUpSequence::of_a_whole_sky()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let change = &stacked.report["settings_changes"][0];
    let by_stars = change["by_stars"].as_f64().unwrap();
    assert!((by_stars / 4.5 - 1.0).abs() < 0.02, "{change}");
}

/// Two frames without any stars, with settings that nothing else has, are no reason to believe the settings of the
/// frames on both sides of them.
#[test]
fn the_stars_are_compared_across_frames_without_any() {
    let easy_night = MadeUpSequence::default();
    let night = MadeUpSequence {
        sensitivity: at(400, 1.0 / 4.5),
        later_sensitivity: vec![(11, at(100, 1.0 / 16.0)), (13, at(1600, 1.0))],
        clouds: vec![Clouds {
            frames: 11..13,
            cover: 1.0,
            light: [0.01; 3],
        }],
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let changes = &stacked.report["settings_changes"];
    assert_eq!(changes[0]["by_stars"], Value::Null, "{changes}");
    assert_trails_as_in(&easy_night, &stacked, (0..10).chain(14..24), 0.03);
}

/// Five test shots with eight times the ISO don't make the other 55 frames eight times as bright.
#[test]
fn a_few_test_shots_leave_the_sky_dark() {
    let easy_night = MadeUpSequence {
        frames: 60,
        exposure_seconds: 118.0,
        ..Default::default()
    };
    let night = MadeUpSequence {
        sensitivity: at(6400, 8.0),
        later_sensitivity: vec![(5, at(800, 1.0))],
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_sky_between_trails(&night, &stacked, 0.001);
    // Close to the pole, the stars are still in the same places for a while.
    assert_trails_as_in(&easy_night, &stacked, 20..60, 0.03);
}

/// Near the end of the night, the photographer raises the ISO. The brightest stars are too bright for the camera from
/// then on. If those frames were made darker to match the others, such stars would turn grey there.
#[test]
fn bright_stars_stay_white_after_a_late_change() {
    let night = MadeUpSequence {
        frames: 60,
        exposure_seconds: 58.0,
        sensitivity: at(800, 1.0),
        later_sensitivity: vec![(50, at(3200, 4.0))],
        ..Default::default()
    };
    let easy_night = MadeUpSequence {
        sensitivity: at(3200, 4.0),
        later_sensitivity: vec![],
        ..night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // Where a star is cut off to white, closing the gaps can cost it a little blue, in the easy night too. So the stars
    // themselves say what is right.
    let every_moment = easy_night.at_every_moment();
    let expected = stack_with(&["--plain"], &every_moment, FileType::Tiff16, |_, _| {});
    assert_same_trails(&easy_night, &stacked, &expected, 0..50, 0.02);
    // Next to the change, the frames before it still have the true colours of stars that are cut off to white after it.
    // The easy night doesn't have those frames, so its stars are up to 7% too bright in one colour there.
    assert_trails_as_in(&easy_night, &stacked, 50..60, 0.1);
}

/// A dusk that is ten times as bright as the night at first, and gone after half of it.
fn dusk() -> Dusk {
    Dusk {
        light: [0.08, 0.12, 0.2],
        halves_after: 1.5,
    }
}

#[test]
fn frames_from_dusk_add_their_stars_and_not_their_bright_sky() {
    let easy_night = MadeUpSequence::default();
    let night = MadeUpSequence {
        dusk: Some(dusk()),
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.04);
    assert_sky_between_trails(&night, &stacked, 0.001);
}

/// A JPEG has so few steps of brightness that a smooth dusk becomes bands. They are no noise that hides stars, and no
/// stars either.
#[test]
fn trails_have_no_breaks_in_the_dusk_of_jpeg_photos() {
    let easy_night = MadeUpSequence::default();
    let night = MadeUpSequence {
        dusk: Some(dusk()),
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Jpeg);

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.3);
}

/// The dusk is the brightest right above the dark land.
#[test]
fn trails_close_to_the_land_reach_into_the_dusk() {
    const TIMES: f64 = 3.0;
    let small = MadeUpSequence::default();
    let further_out = |star: &Star| Star {
        distance: TIMES * star.distance,
        ..star.clone()
    };
    let easy_night = MadeUpSequence {
        width: 960,
        height: 720,
        pole: (TIMES * small.pole.0, TIMES * small.pole.1),
        stars: small.stars.iter().map(further_out).collect(),
        exposure_seconds: 98.0,
        foreground: Some(Foreground { top: 540, ..LAND }),
        ..small
    };
    let night = MadeUpSequence {
        dusk: Some(dusk()),
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.06);
}

/// The same in noisy photos, where the edge between the bright dusk and the dark land mustn't count as noise.
#[test]
fn noise_hides_few_trails_close_to_the_land_in_the_dusk() {
    const TOP: u32 = 650;
    let easy_night = MadeUpSequence {
        frames: 40,
        foreground: Some(Foreground { top: TOP, ..LAND }),
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        dusk: Some(Dusk {
            halves_after: 4.0,
            ..dusk()
        }),
        camera: Camera {
            noise: 12.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Raw);
    let expected = stack_with(&["--plain"], &easy_night, FileType::Raw, |_, _| {});

    let (mut bright, mut missing) = (0, 0);
    for y in TOP - 40..TOP - 3 {
        for x in 0..night.width {
            let light = |stacked: &Stacked| stacked.picture.get_pixel(x, y).0.map(to_light);
            let (light, expected) = (light(&stacked), light(&expected));
            if expected[1] > 0.08 {
                bright += 1;
                missing += u32::from((0..3).any(|n| light[n] < 0.5 * expected[n]));
            }
        }
    }
    assert!(bright > 1000, "only {bright} pixels to check");
    // A few pieces are as faint as the noise of the dusk, or can't be told from its bumps next to the land.
    assert!(
        missing * 30 < bright,
        "{missing} of {bright} pixels are missing"
    );
}

/// Right above the rocks the dusk is the brightest, so it looks like a row of bright spots there. In a sky full of stars,
/// one is close to each of them. And next to a real star there, none of the dusk may be left around it.
#[test]
fn the_dusk_stays_out_between_rocks() {
    let clean = MadeUpSequence {
        frames: 60,
        foreground: Some(Foreground {
            top: 700,
            rocks: 120.0,
            ..LAND
        }),
        camera: Camera {
            noise: 12.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let drawn = trails_as_drawn(&clean);
    let late = Dusk {
        light: [0.25, 0.4, 0.6],
        halves_after: 4.0,
    };
    let bright = Dusk {
        light: [0.4, 0.6, 1.0],
        halves_after: 6.0,
    };
    // Gaps between the rocks that are narrower than the squares of the glow still have a little of it.
    for (dusk, most) in [(late, 100), (bright, 150)] {
        let night = MadeUpSequence {
            dusk: Some(dusk.clone()),
            ..clean.clone()
        };

        let stacked = stack(&night, FileType::Raw);

        let shown = brighter_than_drawn(&stacked.picture, &drawn, 0.03);
        assert!(shown < most, "{shown} pixels show {dusk:?}");
    }
}

/// The first photos were taken at a low ISO, because the dusk was so bright. To match the others they are made 64 times
/// brighter, and so is their noise. It mustn't come into the picture with a bump of the dusk that looks like a star, nor
/// with a piece of the glow that is where a star will be.
#[test]
fn noise_of_the_first_photos_stays_out_above_the_land() {
    for rocks in [60.0, 250.0] {
        let clean = MadeUpSequence {
            frames: 40,
            foreground: Some(Foreground {
                top: 700,
                rocks,
                ..LAND
            }),
            camera: Camera {
                noise: 12.0,
                noise_of_light: 30_000.0,
                ..Default::default()
            },
            ..MadeUpSequence::of_a_whole_sky()
        };
        let night = MadeUpSequence {
            sensitivity: at(100, 1.0 / 64.0),
            later_sensitivity: vec![(6, at(6400, 1.0))],
            dusk: Some(Dusk {
                light: [10.0, 15.0, 20.0],
                halves_after: 0.8,
            }),
            ..clean.clone()
        };

        let stacked = stack(&night, FileType::Raw);

        let noise = brighter_than_drawn(&stacked.picture, &trails_as_drawn(&clean), 0.1);
        assert!(noise < 25, "{noise} pixels show noise above {rocks} px");
    }
}

/// A night that starts in a very bright dusk above rocks, with photos that are made up to 64 times brighter.
fn dusk_above_rocks(stars: Vec<Star>) -> MadeUpSequence {
    MadeUpSequence {
        frames: 30,
        exposure_seconds: 118.0,
        stars,
        foreground: Some(Foreground {
            top: 500,
            light: [0.00055, 0.0005, 0.00045],
            rocks: 80.0,
        }),
        camera: Camera {
            noise: 3.0,
            noise_of_light: 3_000.0,
            ..Default::default()
        },
        sensitivity: at(100, 1.0 / 64.0),
        later_sensitivity: vec![
            (3, at(400, 1.0 / 16.0)),
            (6, at(1600, 1.0 / 4.0)),
            (9, at(6400, 1.0)),
        ],
        dusk: Some(Dusk {
            light: [13.2, 20.0, 30.0],
            halves_after: 3.0,
        }),
        ..MadeUpSequence::of_a_whole_sky()
    }
}

/// How many pixels have much more red than green, as a bump of that dusk has.
fn red_pixels(picture: &Picture, across: Range<u32>, down: Range<u32>) -> usize {
    let is_red = |(x, y, pixel): &(u32, u32, &Rgb<u16>)| {
        let [red, green, _] = pixel.0.map(to_light);
        across.contains(x) && down.contains(y) && red > 1.2 * green
    };
    picture.enumerate_pixels().filter(is_red).count()
}

/// Above one of the rocks, the dusk has a bump that is almost where a star will be, and other frames have one near there
/// too.
#[test]
fn a_bump_near_the_place_of_a_star_is_no_star() {
    let night = dusk_above_rocks(Star::all_over_the_sky(8_000, 0.04, 4216));

    let stacked = stack(&night, FileType::Raw);

    let red = red_pixels(&stacked.picture, 860..910, 405..435);
    assert!(red < 20, "{red} pixels above the rock are red");
}

/// With so few stars nobody knows how the sky turns, so no other frame can say what is a star.
#[test]
fn a_bump_that_nobody_can_check_is_no_star() {
    let night = dusk_above_rocks(Star::all_over_the_sky(100, 0.1, 9));

    let stacked = stack(&night, FileType::Raw);

    assert_eq!(stacked.report["no_sky_model_because"], "too_few_stars");
    let red = red_pixels(&stacked.picture, 1020..1090, 424..440);
    assert!(red < 20, "{red} pixels above the rocks are red");
}

/// Between rocks, moonlight has bumps that are nearly as sharp as stars. If the camera shakes, they are a little beside
/// the places where stars would be, as real stars are.
#[test]
fn moonlight_between_rocks_is_no_star() {
    let clean = MadeUpSequence {
        frames: 30,
        stars: Star::all_over_the_sky(8_000, 0.04, 4),
        foreground: Some(Foreground {
            top: 450,
            light: [0.00055, 0.0005, 0.00045],
            rocks: 120.0,
        }),
        camera: Camera {
            noise: 6.0,
            noise_of_light: 10_000.0,
            ..Default::default()
        },
        wind: 3.0,
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        moon: Some((12, [0.25, 0.26, 0.2875])),
        ..clean.clone()
    };

    let stacked = stack(&night, FileType::Raw);

    let shown = brighter_than_drawn(&stacked.picture, &trails_as_drawn(&clean), 0.03);
    assert!(shown < 80, "{shown} pixels show moonlight");
}

/// The moon rises over land that is brighter than the sky, such as snow in the light of a town. That land isn't the sky, and
/// it leaves no glow of its own above it.
#[test]
fn bright_land_leaves_no_glow_in_the_sky() {
    let clean = MadeUpSequence {
        frames: 60,
        foreground: Some(Foreground {
            top: 650,
            light: [0.6, 0.5, 0.3],
            rocks: 0.0,
        }),
        camera: Camera {
            noise: 12.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        moon: Some((30, [0.010, 0.012, 0.016])),
        ..clean.clone()
    };

    let stacked = stack(&night, FileType::Raw);

    let glow = brighter_than_drawn(&stacked.picture, &trails_as_drawn(&clean), 0.02);
    // The last row above the land gets some of its light when a RAW photo is developed.
    assert!(glow < 500, "{glow} pixels show a glow");
}

/// Only a few stars are bright enough for a very bright dusk. All of them are there from the first photo on.
#[test]
fn a_bright_dusk_hides_no_bright_stars() {
    let clean = MadeUpSequence {
        frames: 60,
        stars: Star::all_over_the_sky(3_000, 0.03, 1),
        camera: Camera {
            noise: 12.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        dusk: Some(Dusk {
            light: [0.48, 0.72, 1.2],
            halves_after: 10.0,
        }),
        ..clean.clone()
    };

    let stacked = stack(&night, FileType::Raw);

    let drawn = trails_as_drawn(&clean);
    assert_all_trails(&stacked.picture, &drawn, 0..clean.height, 0.2, 100);
}

/// The light of the moon is much brighter than most stars, but it isn't as uneven as the dusk. So stars right above the
/// land count in it.
#[test]
fn trails_close_to_the_land_go_on_when_the_moon_is_up() {
    const TOP: u32 = 650;
    let clean = MadeUpSequence {
        frames: 60,
        stars: Star::all_over_the_sky(8_000, 0.04, 1),
        foreground: Some(Foreground { top: TOP, ..LAND }),
        camera: Camera {
            noise: 4.0,
            noise_of_light: 5_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        moon: Some((30, [0.12, 0.125, 0.14])),
        ..clean.clone()
    };

    let stacked = stack(&night, FileType::Raw);

    let drawn = trails_as_drawn(&clean);
    assert_all_trails(&stacked.picture, &drawn, TOP - 40..TOP - 3, 0.04, 30);
}

/// Next to rocks, the bumps of the dusk are almost as sharp as stars. Bright trails have no holes because of that.
#[test]
fn bright_trails_beside_rocks_have_no_holes_in_the_dusk() {
    let clean = MadeUpSequence {
        frames: 80,
        foreground: Some(Foreground {
            top: 700,
            rocks: 120.0,
            ..LAND
        }),
        camera: Camera {
            noise: 3.0,
            noise_of_light: 3_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        dusk: Some(Dusk {
            light: [0.16, 0.24, 0.4],
            halves_after: 20.0,
        }),
        ..clean.clone()
    };

    let stacked = stack(&night, FileType::Raw);

    // Two pieces of one frame, between the rocks, were never there. With a stricter limit for all stars at the land it
    // was seven.
    let holes = holes(&clean, &stacked.picture, 0.4);
    assert!(
        holes < 5,
        "{holes} pieces of the brightest trails are missing"
    );
}

/// Between the districts of a town, the land is dark. Its lamps aren't noise, and don't hide the noise of frames that
/// have to be brightened a lot.
#[test]
fn noise_stays_out_between_the_lights_of_a_town() {
    const DISTRICT: u32 = 96;
    const NEXT_ONE: u32 = 144;
    let land = Foreground { top: 440, ..LAND };
    let in_district = |place: u32| place % NEXT_ONE < DISTRICT;
    let lamps = (320..896).step_by(6).flat_map(|x| {
        let down = (480..720).step_by(6).map(move |y| (x, y));
        down.filter(|&(x, y)| in_district(x) && in_district(y))
    });
    let lamps = lamps.map(|(x, y)| Lamp {
        place: (f64::from(x), f64::from(y)),
        light: [0.3, 0.25, 0.15],
    });
    let clean = MadeUpSequence {
        frames: 40,
        foreground: Some(land),
        lamps: lamps.collect(),
        camera: Camera {
            noise: 40.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };
    let changed = MadeUpSequence {
        sensitivity: at(250, 0.25),
        later_sensitivity: vec![(24, at(1000, 1.0))],
        ..clean.clone()
    };

    let [clean, changed] = [clean, changed].map(|night| stack(&night, FileType::Raw).picture);

    let speckles = clean.enumerate_pixels().zip(changed.pixels());
    let speckles = speckles.filter(|((x, y, clean), changed)| {
        // 8 pixels away from the lamps, their light is gone.
        let is_dark = |place: u32| (DISTRICT + 8..NEXT_ONE - 8).contains(&(place % NEXT_ONE));
        let is_between = (320..896).contains(x) && (480..720).contains(y);
        let is_noisy = (0..3).any(|n| to_light(changed[n]) - to_light(clean[n]) > 0.02);
        is_between && (is_dark(*x) || is_dark(*y)) && is_noisy
    });
    let speckles = speckles.count();
    assert!(
        speckles < 300,
        "{speckles} pixels between the lights show noise"
    );
}

/// Pressing the shutter pushes many cameras a little, and then they settle. A bright star that is a few pixels away
/// from where it should be is still a star, also in the only frame that shows it there.
#[test]
fn a_star_in_the_dusk_counts_although_the_camera_was_pushed() {
    let easy_night = MadeUpSequence {
        frames: 60,
        moved: Some((1, (2.5, 2.5))),
        ..Default::default()
    };
    let night = MadeUpSequence {
        dusk: Some(dusk()),
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..1, 0.04);
}

/// Somebody bumps into the tripod in the dusk. Where the sky model puts the stars after that is wrong for every frame
/// before it, but the frames next to each other still agree.
#[test]
fn stars_in_the_dusk_count_although_the_camera_was_moved() {
    const MOVED: u32 = 16;
    let all = MadeUpSequence::default();
    // The pole is somewhere else in the picture too, so close to it stars go another way than the model says. And
    // stars that are about to leave the picture aren't found.
    let far_from_pole = all
        .stars
        .iter()
        .filter(|star| (70.0..150.0).contains(&star.distance));
    let easy_night = MadeUpSequence {
        frames: 80,
        stars: far_from_pole.cloned().collect(),
        moved: Some((MOVED, (10.0, 8.0))),
        ..all
    };
    let night = MadeUpSequence {
        dusk: Some(Dusk {
            halves_after: 4.0,
            ..dusk()
        }),
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_trails_as_in(&easy_night, &stacked, 0..MOVED, 0.08);
}

/// The camera took one more photo in the morning, of lit clouds. The sky is full of stars, so wherever a scrap of cloud
/// is, there is some star not far from where that scrap would have been at night.
#[test]
fn scraps_of_cloud_hours_later_are_no_stars() {
    const LAST: u32 = 24;
    const SCRAPS: u32 = 300;
    let clean = MadeUpSequence {
        frames: LAST + 1,
        pauses: vec![(LAST, 35_000.0)],
        clouds: vec![Clouds {
            frames: LAST..LAST + 1,
            cover: 1.0,
            light: [0.2, 0.25, 0.3],
        }],
        ..MadeUpSequence::of_a_whole_sky()
    };
    let night = MadeUpSequence {
        glitter: Some((LAST..LAST + 1, SCRAPS)),
        ..clean.clone()
    };

    let [clean, night] = [clean, night].map(|night| stack(&night, FileType::Tiff16));

    let pairs = clean.picture.pixels().zip(night.picture.pixels());
    let added = pairs.map(|(clean, with_scraps)| {
        let added = (0..3).map(|colour| to_light(with_scraps[colour]) - to_light(clean[colour]));
        added.fold(0.0, f64::max)
    });
    // A scrap covers about 20 pixels.
    let scraps = added.filter(|added| *added > 0.05).count() / 20;
    assert!(
        scraps <= 3,
        "{scraps} of {SCRAPS} scraps are in the picture"
    );
}

/// The night is only dark and clear between the dusk and the clouds. After ten frames the dusk makes the sky brighter by
/// less than a sixth.
#[test]
fn the_trails_lie_over_the_sky_of_the_darkest_and_clearest_stretch() {
    let easy_night = MadeUpSequence {
        frames: 60,
        exposure_seconds: 118.0,
        ..Default::default()
    };
    let night = MadeUpSequence {
        dusk: Some(dusk()),
        clouds: vec![Clouds {
            frames: 36..60,
            cover: 0.9,
            light: [0.05, 0.04, 0.03],
        }],
        ..easy_night.clone()
    };

    let stacked = stack(&night, FileType::Tiff16);

    assert_sky_between_trails(&night, &stacked, 0.002);
    let from = stacked.report["night_sky_from"].as_array().unwrap();
    let names: Vec<_> = from.iter().map(|name| name.as_str().unwrap()).collect();
    assert!(
        names[0] > "frame-0010.tif" && names[0] < names[1] && names[1] < "frame-0037.tif",
        "{names:?}"
    );
    let expected = format!(
        "The night sky below the trails comes from the frames {} to {}",
        names[0], names[1]
    );
    assert!(stacked.said.contains(&expected), "{}", stacked.said);
    assert_trails_as_in(&easy_night, &stacked, 0..34, 0.04);
}

/// The moon makes the sky a little brighter, and hides none of the stars.
#[test]
fn the_night_sky_is_from_before_the_moon_rises() {
    let night = MadeUpSequence {
        frames: 60,
        exposure_seconds: 118.0,
        moon: Some((28, [0.003, 0.003, 0.004])),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let from = &stacked.report["night_sky_from"];
    assert!(from[1].as_str().unwrap() < "frame-0029", "{from}");
    assert_sky_between_trails(&night, &stacked, 0.001);
}

/// Somebody stands in front of the camera late at night. That frame isn't used, but the ones around it are still darker
/// than those from the dusk.
#[test]
fn one_bad_frame_doesnt_spoil_the_darkest_stretch() {
    let night = MadeUpSequence {
        frames: 40,
        exposure_seconds: 118.0,
        dusk: Some(Dusk {
            halves_after: 5.0,
            ..dusk()
        }),
        clouds: vec![Clouds {
            frames: 27..28,
            cover: 2.0,
            light: [0.0; 3],
        }],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let from = &stacked.report["night_sky_from"];
    assert!(from[1].as_str().unwrap() > "frame-0036", "{from}");
}

/// One frame shows far more spots of light than there are stars. The others are still clear, and those from the dusk aren't
/// the night sky. With only a few stars there is no sky model, so nothing tells them from the lights.
#[test]
fn one_frame_full_of_lights_doesnt_make_the_others_cloudy() {
    let lamp = |number: u32| Lamp {
        place: (
            f64::from(25 * (number % 12) + 20),
            f64::from(25 * (number / 12) + 20),
        ),
        light: [0.9; 3],
    };
    let many_stars = MadeUpSequence {
        frames: 60,
        exposure_seconds: 118.0,
        dusk: Some(Dusk {
            halves_after: 5.0,
            ..dusk()
        }),
        lamps: (0..100).map(lamp).collect(),
        lamps_lit: 8..9,
        ..Default::default()
    };

    let few_stars = MadeUpSequence {
        stars: many_stars.stars[..4].to_vec(),
        ..many_stars.clone()
    };
    for (night, has_model) in [(many_stars, true), (few_stars, false)] {
        let stacked = stack(&night, FileType::Tiff16);

        assert_eq!(stacked.report["sky_model"].is_object(), has_model);
        let from = &stacked.report["night_sky_from"];
        assert!(from[0].as_str().unwrap() > "frame-0030", "{from}");
    }
}

/// Some photographers put the lens cap on after the last frame, and take dark frames for another program. Those are
/// darker than any sky.
#[test]
fn dark_frames_are_not_the_night_sky() {
    let night = MadeUpSequence {
        frames: 29,
        foreground: Some(LAND),
        later_sensitivity: vec![(24, at(1600, 0.0))],
        sensitivity: at(1600, 1.0),
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let from = &stacked.report["night_sky_from"];
    assert!(from[1].as_str().unwrap() < "frame-0025", "{from}");
    let land = land_light(LAND, &stacked.picture);
    assert!(
        (land - 1.0).abs() < 0.02,
        "the land is {land:.2} times as bright"
    );
}

/// The sensor is warm by then, and hundreds of its points look bright although there is no light. They stand still, so
/// they aren't stars.
#[test]
fn hot_pixels_are_no_stars_of_the_night_sky() {
    let land = Foreground { top: 650, ..LAND };
    let night = MadeUpSequence {
        frames: 60,
        foreground: Some(land),
        sensitivity: at(1600, 1.0),
        later_sensitivity: vec![(40, at(1600, 0.0))],
        hot_pixels: Some((600, 0.5)),
        camera: Camera {
            noise: 12.0,
            noise_of_light: 30_000.0,
            ..Default::default()
        },
        ..MadeUpSequence::of_a_whole_sky()
    };

    let stacked = stack(&night, FileType::Raw);

    let from = &stacked.report["night_sky_from"];
    assert!(from[1].as_str().unwrap() < "frame-0041", "{from}");
    let light = land_light(land, &stacked.picture);
    assert!(
        (light - 1.0).abs() < 0.05,
        "the land is {light:.2} times as bright"
    );
}

/// Somebody walks through the darkest hour with a torch. It lights up the land in two of the frames that the night sky
/// comes from.
#[test]
fn torches_dont_light_up_the_land_of_the_night_sky() {
    let night = MadeUpSequence {
        foreground: Some(LAND),
        lit_frames: vec![10, 14],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let land = land_light(LAND, &stacked.picture);
    assert!(
        (land - 1.0).abs() < 0.02,
        "the land is {land:.2} times as bright"
    );
}

/// Dark clouds hide most of the sky for most of the night, so there is less light in those frames than in the clear ones.
#[test]
fn dark_clouds_are_not_the_night_sky() {
    let night = MadeUpSequence {
        frames: 60,
        exposure_seconds: 118.0,
        clouds: vec![Clouds {
            frames: 22..60,
            cover: 0.7,
            light: [0.001; 3],
        }],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let from = &stacked.report["night_sky_from"];
    assert!(from[1].as_str().unwrap() < "frame-0024", "{from}");
    let sky = sky_between_trails(&night, &stacked.picture);
    for (light, expected) in sky.into_iter().zip(night.sky) {
        assert!((light / expected - 1.0).abs() < 0.1, "the sky is {sky:.4?}");
    }
}

/// Before the ISO was raised, the sky was a little darker. But those frames collected so little light that it drowns in
/// their noise or is less than what the camera's black level is off by. This camera also cuts off everything below
/// black.
#[test]
fn the_night_sky_comes_from_frames_that_collected_enough_light() {
    const CHANGE: u32 = 24;
    // Fewer than the night sky is usually made from.
    const AFTER: u32 = 10;
    let more_light = [0.0006, 0.0005, 0.0004];
    let easy_night = MadeUpSequence::default();
    // Demosaicing spreads the light of the trails a little.
    let easy_stack = stack_with(&["--plain"], &easy_night, FileType::Raw, |_, _| {});
    let easy_sky = sky_between_trails(&easy_night, &easy_stack.picture);

    for (strength, noise, below_black) in [(1.0 / 16.0, 15.0, 0.0), (1.0 / 128.0, 3.0, 1.0)] {
        let night = MadeUpSequence {
            frames: CHANGE + AFTER,
            sensitivity: at(200, strength),
            later_sensitivity: vec![(CHANGE, at(3200, 1.0))],
            clouds: vec![Clouds {
                frames: CHANGE..CHANGE + AFTER,
                cover: 0.0,
                light: more_light,
            }],
            camera: Camera {
                noise,
                below_black,
                black_levels: vec![0],
                ..Default::default()
            },
            ..easy_night.clone()
        };

        let stacked = stack(&night, FileType::Raw);

        let from = &stacked.report["night_sky_from"];
        assert!(from[0].as_str().unwrap() > "frame-0024", "{from}");
        let sky = sky_between_trails(&night, &stacked.picture);
        for colour in 0..3 {
            let expected = easy_sky[colour] + more_light[colour];
            assert!(
                (sky[colour] / expected - 1.0).abs() < 0.1,
                "the sky is {sky:.4?}, and without noise {easy_sky:.4?}"
            );
        }
    }
}

/// The average light between the trails.
fn sky_between_trails(night: &MadeUpSequence, picture: &Picture) -> [f64; 3] {
    let (mut sum, mut pixels) = ([0.0; 3], 0.0);
    for (_, light) in between_trails(night, picture) {
        (0..3).for_each(|colour| sum[colour] += light[colour]);
        pixels += 1.0;
    }
    sum.map(|sum| sum / pixels)
}

/// How much red and blue there is in some stars' trails, compared with green.
fn colours<'a>(
    night: &MadeUpSequence,
    stars: impl Iterator<Item = &'a Star>,
    picture: &Picture,
) -> [f64; 2] {
    let pieces = stars.flat_map(|star| (0..night.frames).map(move |frame| (star, frame)));
    let light = pieces.filter_map(|(star, frame)| trail_light(night, star, frame, picture));
    let sum = light.fold([0.0; 3], |sum: [f64; 3], light| {
        [0, 1, 2].map(|colour| sum[colour] + light[colour])
    });
    [sum[0] / sum[1], sum[2] / sum[1]]
}

/// Of many photos, the brightest noise at each point would be kept, and that is mostly the noise of green light: it
/// counts the most for how bright something looks.
#[test]
fn faint_trails_and_the_sky_keep_their_colours_in_noisy_photos() {
    let easy_night = MadeUpSequence::default();
    let faint = |star: &Star| Star {
        colour: star.colour.map(|light| 0.04 * light),
        ..star.clone()
    };
    let without_noise = MadeUpSequence {
        stars: easy_night.stars.iter().map(faint).collect(),
        ..easy_night
    };
    let night = MadeUpSequence {
        camera: Camera {
            noise: 15.0,
            noise_of_light: 90_000.0,
            ..Default::default()
        },
        ..without_noise.clone()
    };

    let stacked = stack(&night, FileType::Raw);
    // Demosaicing makes thin trails a little greyer, with noise or without.
    let expected = stack_with(&["--plain"], &without_noise, FileType::Raw, |_, _| {});

    let sky = sky_between_trails(&night, &stacked.picture);
    for (light, expected) in sky.into_iter().zip(night.sky) {
        assert!((light - expected).abs() < 0.001, "the sky is {sky:.4?}");
    }
    // Every third star has the same colour.
    for first in 0..3 {
        let [colours, expected] = [&stacked, &expected].map(|stacked| {
            let alike = night.stars.iter().skip(first).step_by(3);
            colours(&night, alike, &stacked.picture)
        });
        for (colour, expected) in colours.into_iter().zip(expected) {
            assert!(
                (colour / expected - 1.0).abs() < 0.08,
                "red and blue are {colours:.3?} times as bright as green"
            );
        }
    }
}

/// A star draws its trail as fast as ever when the exposures get shorter, so the trail doesn't get fainter. Only what
/// stands still does.
#[test]
fn a_change_of_the_exposure_time_leaves_no_step_in_the_trails() {
    const CHANGE: u32 = 12;
    let night = MadeUpSequence {
        frames: CHANGE + 36,
        exposure_seconds: 298.0,
        later_exposures: vec![(CHANGE, 98.0)],
        // A third of the time with eight times the ISO.
        sensitivity: at(400, 298.0 / 98.0 / 8.0),
        later_sensitivity: vec![(CHANGE, at(3200, 1.0))],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    // Between two long exposures a trail is a little fainter, so it is compared where it is the brightest.
    let brightest = |star: &Star, frames: std::ops::Range<u32>| {
        let pieces = frames.filter_map(|frame| trail_light(&night, star, frame, &stacked.picture));
        let pieces: Vec<_> = pieces.collect();
        (pieces.len() >= 8).then(|| {
            let brightest =
                |colour: usize| pieces.iter().map(|light| light[colour]).fold(0.0, f64::max);
            [0, 1, 2].map(brightest)
        })
    };
    let mut checked = 0;
    for star in &night.stars {
        let before = brightest(star, 0..CHANGE);
        let after = brightest(star, CHANGE..night.frames);
        if let Some((before, after)) = before.zip(after) {
            let share = [0, 1, 2].map(|colour| before[colour] / after[colour]);
            assert!(
                share.iter().all(|share| (share - 1.0).abs() < 0.08),
                "{star:?} is {share:.3?} times as bright before the change as after it"
            );
            checked += 1;
        }
    }
    assert!(checked > 12, "only {checked} trails to check");
    assert_sky_between_trails(&night, &stacked, 0.001);
}

/// The camera collects 4.4 times as much light with four times the ISO.
#[test]
fn the_report_and_the_command_say_what_was_evened_out() {
    let night = MadeUpSequence {
        frames: 30,
        sensitivity: at(400, 0.25),
        later_sensitivity: vec![(12, at(1600, 1.1))],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);
    let plain = stack_with(&["--plain"], &night, FileType::Tiff16, |_, _| {});

    let changes = stacked.report["settings_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(
        changes[0]["between"],
        json!(["frame-0012.tif", "frame-0013.tif"])
    );
    assert_eq!(changes[0]["by_settings"], 4.0);
    for kind in ["by_stars", "used"] {
        let times = changes[0][kind].as_f64().unwrap();
        assert!((times / 4.4 - 1.0).abs() < 0.02, "{changes:?}");
    }
    let expected = "The settings were changed once. The stars show by how much the light changed, and the trails are evened out";
    assert!(stacked.said.contains(expected), "{}", stacked.said);

    assert_eq!(plain.report["night_sky_from"], Value::Null);
    assert!(!plain.said.contains("evened out"), "{}", plain.said);
    assert!(!plain.said.contains("night sky"), "{}", plain.said);
}

/// Somebody stopped the camera in the middle of the last exposure. That is no other setting.
#[test]
fn the_command_says_that_a_frame_was_cut_short() {
    let night = MadeUpSequence {
        later_exposures: vec![(23, 98.0)],
        ..Default::default()
    };
    let raised = MadeUpSequence {
        sensitivity: at(400, 0.25),
        later_sensitivity: vec![(12, at(1600, 1.0))],
        ..night.clone()
    };

    for (night, expected) in [
        (night, "1 frame was cut short. The stars show"),
        (
            raised,
            "The settings were changed once, and 1 frame was cut short. The stars show",
        ),
    ] {
        let stacked = stack(&night, FileType::Tiff16);

        assert!(stacked.said.contains(expected), "{}", stacked.said);
        assert_eq!(
            stacked.said.contains("were changed"),
            expected.contains("were changed"),
            "{}",
            stacked.said
        );
    }
}

/// Without stars there is nothing to compare, but the settings say roughly how the light changed.
#[test]
fn without_stars_the_settings_are_believed() {
    let night = MadeUpSequence {
        frames: 30,
        stars: Vec::new(),
        sensitivity: at(400, 0.25),
        later_sensitivity: vec![(12, at(1600, 1.0))],
        ..Default::default()
    };

    let stacked = stack(&night, FileType::Tiff16);

    let change = &stacked.report["settings_changes"][0];
    assert_eq!(change["by_stars"], Value::Null);
    assert_eq!(change["used"], 4.0);
    let expected = "too few stars can be compared, so the settings are believed";
    assert!(stacked.said.contains(expected), "{}", stacked.said);
}

/// A plain stack keeps the brightest value at each point, whatever it shows, whether the command or the project asks
/// for it.
#[test]
fn a_plain_stack_keeps_the_dusk() {
    let night = MadeUpSequence {
        frames: 6,
        dusk: Some(dusk()),
        ..Default::default()
    };
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path(), FileType::Tiff16).unwrap();
    let mut brightest = Picture::new(night.width, night.height);
    for frame in fs::read_dir(photos.path()).unwrap() {
        let frame = image::open(frame.unwrap().path()).unwrap().into_rgb16();
        for (most, pixel) in brightest.pixels_mut().zip(frame.pixels()) {
            // one colour: green counts the most for how bright something looks.
            let is_brighter = pixel[1] >= most[1];
            if is_brighter {
                *most = *pixel;
            }
        }
    }
    let elsewhere = tempfile::tempdir().unwrap();
    let project = elsewhere.path().join("project.json");
    let settings = json!({ "version": 1, "photos": photos.path(), "plain": true });
    fs::write(&project, settings.to_string()).unwrap();

    for (options, input) in [(&["--plain"][..], photos.path()), (&[], &project)] {
        let out = tempfile::tempdir().unwrap();
        let output = run(options, input, out.path());
        assert!(output.status.success(), "{output:?}");
        let stacked = image::open(out.path().join("stack.tif"))
            .unwrap()
            .into_rgb16();
        let far_off = brightest.pixels().zip(stacked.pixels());
        let far_off =
            far_off.filter(|(a, b)| (0..3).any(|colour| a[colour].abs_diff(b[colour]) > 8));
        // Where a star turns into the way of another one, red or blue can decide.
        let far_off = far_off.count();
        assert!(
            far_off * 10_000 <= stacked.pixels().len(),
            "{options:?}: {far_off}"
        );
    }
}
