//! Checks that trails stay even and the sky stays dark when the settings change or the night starts at dusk.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use image::{ImageBuffer, Rgb};
use made_up_sequences::{
    Camera, Clouds, Details, Dusk, FileType, Lens, MadeUpSequence, Projection, Sensitivity, Star,
    View,
};
use serde_json::{Value, json};

mod command;
mod srgb;

use srgb::to_light;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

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
/// `None` if a part of that isn't in the picture.
fn trail_light(
    night: &MadeUpSequence,
    star: &Star,
    frame: u32,
    picture: &Picture,
) -> Option<[f64; 3]> {
    const STEP: f64 = 0.25;
    let (x, y) = night.star_position(star, night.middle(frame));
    let outwards = [x - night.pole.0, y - night.pole.1].map(|side| side / star.distance);
    let mut sum = [0.0; 3];
    for step in -12..=12 {
        let away = f64::from(step) * STEP;
        let light = light(picture, (x + away * outwards[0], y + away * outwards[1]))?;
        (0..3).for_each(|colour| sum[colour] += STEP * (light[colour] - night.sky[colour]));
    }
    Some(sum)
}

/// Every trail has to be as bright and to have the same colours as in the plain stack of a night without any
/// trouble, all along its way in these frames. The `tolerance` is a part of its light.
#[track_caller]
fn assert_trails_as_in(
    easy_night: &MadeUpSequence,
    stacked: &Stacked,
    frames: impl Iterator<Item = u32> + Clone,
    tolerance: f64,
) {
    let expected = stack_with(&["--plain"], easy_night, FileType::Tiff16, |_, _| {});
    let mut checked = 0;
    for star in &easy_night.stars {
        for frame in frames.clone() {
            let light = |stacked: &Stacked| trail_light(easy_night, star, frame, &stacked.picture);
            let Some(expected) = light(&expected) else {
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

fn at(iso: u32, strength: f64) -> Sensitivity {
    Sensitivity {
        iso: Some(iso),
        aperture: Some(2.8),
        strength,
    }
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

    assert_trails_as_in(&easy_night, &stacked, 0..24, 0.02);
    assert_sky_between_trails(&night, &stacked, 0.001);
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
    let view = View {
        north_pole: [0.2, -0.35, 0.9],
        lens: Lens {
            projection: Projection::Rectilinear,
            focal_length: 570.0,
            centre: (603.0, 398.0),
            distortion: [0.0; 2],
        },
    };
    let clean = MadeUpSequence {
        width: 1200,
        height: 800,
        view: Some(view),
        stars: Star::all_over_the_sky(20_000, 0.02, 1),
        frames: LAST + 1,
        exposure_seconds: 58.0,
        pauses: vec![(LAST, 35_000.0)],
        clouds: vec![Clouds {
            frames: LAST..LAST + 1,
            cover: 1.0,
            light: [0.2, 0.25, 0.3],
        }],
        ..Default::default()
    };
    let night = MadeUpSequence {
        glitter: Some((LAST..LAST + 1, SCRAPS)),
        ..clean.clone()
    };

    let [clean, night] = [clean, night].map(|night| stack(&night, FileType::Tiff16));

    let pairs = clean.picture.pixels().zip(night.picture.pixels());
    let added = pairs.map(|(clean, with_scraps)| to_light(with_scraps[1]) - to_light(clean[1]));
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
        later_exposures: Some((CHANGE, 98.0)),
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
            // Green counts the most for how bright something looks.
            *most = [*most, *pixel]
                .into_iter()
                .max_by_key(|pixel| pixel[1])
                .unwrap();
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
