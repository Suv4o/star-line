//! Checks the sky model in the report against made-up nights whose pole, rotation and lens are known.

use std::fs;
use std::ops::Range;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Instant;

use made_up_sequences::{
    Camera, Clouds, Details, Dusk, FileType, Foreground, Lamp, Lens, MadeUpSequence, Projection,
    Random, Star, Turned, View,
};
use serde_json::json;

/// Clear skies over a picture of 1200 × 800 px, for 80 minutes.
fn night(view: View) -> MadeUpSequence {
    MadeUpSequence {
        width: 1200,
        height: 800,
        view: Some(view),
        stars: Star::all_over_the_sky(4000, 0.02, 1),
        frames: 40,
        exposure_seconds: 118.0,
        dead_seconds: 2.0,
        ..Default::default()
    }
}

/// A wide-angle lens like 17 mm on a full-frame camera, not quite in the middle and not quite straight.
fn wide_angle() -> Lens {
    Lens {
        projection: Projection::Rectilinear,
        focal_length: 570.0,
        centre: (605.0, 395.0),
        distortion: [-0.08, 0.04],
    }
}

fn stack(options: &[&str], photos: &Path, out: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_star-line"));
    command.arg("stack").args(options).arg(photos);
    command.arg("--out").arg(out).output().unwrap()
}

/// Stacks a night and returns its report.
#[track_caller]
fn report(night: &MadeUpSequence, file_type: FileType) -> serde_json::Value {
    report_with(night, file_type, |_, _| {})
}

/// The same, but `change` can change what the camera writes about each frame.
#[track_caller]
fn report_with(
    night: &MadeUpSequence,
    file_type: FileType,
    change: impl Fn(u32, &mut Details),
) -> serde_json::Value {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write_with(photos.path(), file_type, change).unwrap();
    let output = stack(&[], photos.path(), out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the command failed: {failed}");
    let text = fs::read_to_string(out.path().join("report.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The sky model as the report describes it, put to work here a second time.
struct Model {
    projection: String,
    focal_length: f64,
    centre: [f64; 2],
    distortion: [f64; 2],
    north_pole: [f64; 3],
    turned_degrees: Vec<f64>,
    half_diagonal: f64,
}

impl Model {
    #[track_caller]
    fn of(report: &serde_json::Value, night: &MadeUpSequence) -> Self {
        let model = &report["sky_model"];
        assert!(model.is_object(), "there is no sky model: {report}");
        fn read<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> T {
            serde_json::from_value(value.clone()).unwrap()
        }
        let lens = &model["lens"];
        Self {
            projection: read(&lens["projection"]),
            focal_length: read(&lens["focal_length"]),
            centre: read(&lens["centre"]),
            distortion: read(&lens["distortion"]),
            north_pole: read(&model["north_pole"]),
            turned_degrees: read(&model["turned_degrees"]),
            half_diagonal: f64::from(night.width).hypot(f64::from(night.height)) / 2.0,
        }
    }

    /// How far from the centre something is that is `angle` away from where the lens looks.
    fn radius(&self, angle: f64) -> f64 {
        let radius = match self.projection.as_str() {
            "rectilinear" => angle.tan(),
            "stereographic" => 2.0 * (angle / 2.0).tan(),
            "equidistant" => angle,
            "equisolid" => 2.0 * (angle / 2.0).sin(),
            other => panic!("what is {other}?"),
        };
        let radius = self.focal_length * radius;
        let share = radius / self.half_diagonal;
        let [a, b] = self.distortion;
        radius * (1.0 + a * share.powi(2) + b * share.powi(4))
    }

    /// Where a star that is at `point` in one frame has moved to when the sky has turned by some degrees.
    fn moved(&self, point: (f64, f64), degrees: f64) -> (f64, f64) {
        let (x, y) = (point.0 - self.centre[0], point.1 - self.centre[1]);
        let radius = x.hypot(y);
        // Find the angle by halving, because the distortion has no formula for the way back. Far outside the
        // picture, it would bring stars back in.
        let mut high = 0.0;
        while self.radius(high) < radius {
            high += 0.01;
        }
        let mut low = 0.0;
        for _ in 0..60 {
            let middle = (low + high) / 2.0;
            if self.radius(middle) < radius {
                low = middle;
            } else {
                high = middle;
            }
        }
        let star = [low.sin() * x / radius, low.sin() * y / radius, low.cos()];

        // Seen towards the northern pole, the sky turns anticlockwise. With y pointing down that is a turn
        // the other way round from the usual formula.
        let (pole, turn) = (self.north_pole, -degrees.to_radians());
        let along = pole[0] * star[0] + pole[1] * star[1] + pole[2] * star[2];
        let aside = [
            pole[1] * star[2] - pole[2] * star[1],
            pole[2] * star[0] - pole[0] * star[2],
            pole[0] * star[1] - pole[1] * star[0],
        ];
        let [right, down, ahead] = [0, 1, 2].map(|i| {
            star[i] * turn.cos() + aside[i] * turn.sin() + pole[i] * along * (1.0 - turn.cos())
        });
        let radius = self.radius(right.hypot(down).atan2(ahead)) / right.hypot(down);
        (
            self.centre[0] + radius * right,
            self.centre[1] + radius * down,
        )
    }
}

/// Where a point of the sensor is in the upright picture.
fn upright(night: &MadeUpSequence, (x, y): (f64, f64)) -> (f64, f64) {
    let from_right = f64::from(night.width) - 1.0 - x;
    let from_bottom = f64::from(night.height) - 1.0 - y;
    match night.camera.turned[0] {
        Turned::No => (x, y),
        Turned::Left => (y, from_right),
        Turned::Right => (from_bottom, x),
        Turned::UpsideDown => (from_right, from_bottom),
    }
}

/// Checks the pole, the rotation and the lens against the known ones.
#[track_caller]
fn assert_model_is_right(report: &serde_json::Value, night: &MadeUpSequence) {
    let model = Model::of(report, night);
    let view = night.view.as_ref().unwrap();

    let length = view
        .north_pole
        .iter()
        .map(|part| part * part)
        .sum::<f64>()
        .sqrt();
    let [x, y, z] = view.north_pole;
    let north_pole = match night.camera.turned[0] {
        Turned::No => [x, y, z],
        Turned::Left => [y, -x, z],
        Turned::Right => [-y, x, z],
        Turned::UpsideDown => [-x, -y, z],
    };
    let cosine: f64 = (0..3)
        .map(|i| model.north_pole[i] * north_pole[i] / length)
        .sum();
    let off = cosine.min(1.0).acos().to_degrees();
    assert!(
        off < 0.1,
        "the pole is {off:.3}° off: {}",
        report["sky_model"]
    );

    let same_lens = model.projection == format!("{:?}", view.lens.projection).to_lowercase();
    assert!(same_lens, "{} instead of {:?}", model.projection, view.lens);
    let focal_length = model.focal_length / view.lens.focal_length;
    assert!(
        (focal_length - 1.0).abs() < 0.004,
        "{} px",
        model.focal_length
    );

    assert_eq!(model.turned_degrees.len(), night.frames as usize);
    for (frame, turned) in model.turned_degrees.iter().enumerate() {
        let known = night.middle(frame as u32) - night.middle(0);
        let known = 360.0 * known / 86_164.090_5;
        assert!(
            (turned - known).abs() < 0.01,
            "frame {frame}: {turned}° instead of {known}°"
        );
    }
}

/// Checks what the model is for: every star has to be where it puts it, from any frame to any other.
#[track_caller]
fn assert_stars_are_where_it_puts_them(report: &serde_json::Value, night: &MadeUpSequence) {
    let model = Model::of(report, night);
    let last = night.frames - 1;
    let (mut stars, mut worst) = (0, 0.0_f64);
    for star in &night.stars {
        for (from, to) in [(0, 1), (0, last / 3), (last / 2, last), (0, last)] {
            let places = [from, to].map(|frame| night.star_position(star, night.middle(frame)));
            let inside = |(x, y): (f64, f64)| {
                (0.0..f64::from(night.width)).contains(&x)
                    && (0.0..f64::from(night.height)).contains(&y)
            };
            if !places.iter().all(|&place| inside(place)) {
                continue;
            }
            let turned = model.turned_degrees[to as usize] - model.turned_degrees[from as usize];
            let [from, to] = places.map(|place| upright(night, place));
            let (x, y) = model.moved(from, turned);
            stars += 1;
            worst = worst.max((x - to.0).hypot(y - to.1));
        }
    }
    println!(
        "{stars} stars checked, at most {worst:.2} px off; {}",
        report["sky_model"]["lens"]
    );
    assert!(stars > 100, "only {stars} stars to check");
    assert!(
        worst < 0.25,
        "a star is {worst:.2} px from where the model puts it"
    );
}

#[track_caller]
fn assert_found(north_pole: [f64; 3], lens: Lens) -> serde_json::Value {
    let night = night(View { north_pole, lens });
    let report = report(&night, FileType::Tiff16);
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
    report
}

#[test]
fn the_pole_the_rotation_and_a_wide_angle_lens_are_found_from_the_stars() {
    let report = assert_found([0.2, -0.35, 0.9], wide_angle());

    // Worked out by hand: 570 px times 0.2 / 0.9 and -0.35 / 0.9 from the lens's centre, drawn in a little by
    // the distortion.
    let pole: [f64; 2] = serde_json::from_value(report["sky_model"]["pole"].clone()).unwrap();
    let off = (pole[0] - 730.4).hypot(pole[1] - 175.6);
    assert!(off < 1.0, "the pole is at {pole:?}");
}

#[test]
fn the_southern_sky_is_followed_too() {
    let report = assert_found([-0.3, 0.35, -0.9], wide_angle());

    // The southern pole is in the picture. By hand: 570 px times 0.3 / 0.9 and -0.35 / 0.9 from the lens's
    // centre, drawn in by 1.2 % by the distortion.
    let pole: [f64; 2] = serde_json::from_value(report["sky_model"]["pole"].clone()).unwrap();
    let off = (pole[0] - 792.7).hypot(pole[1] - 176.0);
    assert!(off < 1.0, "the pole is at {pole:?}");
}

#[test]
fn a_few_minutes_with_a_normal_lens_are_enough() {
    // Like 50 mm on a full-frame camera. In so short a time, its distortion looks a little like a fisheye.
    let lens = Lens {
        projection: Projection::Rectilinear,
        focal_length: 1667.0,
        centre: (603.0, 398.0),
        distortion: [-0.07, -0.02],
    };
    let mut night = night(View {
        north_pole: [-0.56, -0.57, 0.60],
        lens,
    });
    night.stars = Star::all_over_the_sky(20_000, 0.02, 1);
    (night.frames, night.exposure_seconds) = (4, 60.0);
    let report = report(&night, FileType::Tiff16);
    let lens = &report["sky_model"]["lens"];
    assert_eq!(lens["projection"], "rectilinear", "{report}");
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn a_normal_lens_isnt_called_a_fisheye_that_nobody_makes() {
    // Three photos with a handful of stars hardly tell the kind of lens. But no fisheye shows so little of the sky.
    let lens = Lens {
        projection: Projection::Rectilinear,
        focal_length: 1194.0,
        centre: (603.0, 398.0),
        distortion: [-0.024, -0.032],
    };
    for number in 3..=5 {
        let mut night = night(View {
            north_pole: [0.45, -0.16, 0.88],
            lens,
        });
        night.stars = Star::all_over_the_sky(400, 0.2, number);
        (night.frames, night.exposure_seconds, night.dead_seconds) = (3, 60.0, 5.0);
        night.camera.noise = 20.0;
        let report = report(&night, FileType::Raw);
        let lens = &report["sky_model"]["lens"];
        assert_eq!(lens["projection"], "rectilinear", "{number}: {report}");
    }
}

#[test]
fn stars_that_hardly_move_from_frame_to_frame_are_followed() {
    // In one step of 6 seconds, a star moves by at most a quarter of a pixel.
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    (night.frames, night.exposure_seconds, night.dead_seconds) = (100, 5.0, 1.0);
    let report = report(&night, FileType::Tiff16);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn longer_exposures_in_between_dont_throw_the_model_off() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    // The middles of two exposures are further apart where they get longer.
    night.exposure_seconds = 20.0;
    night.later_exposures = Some((20, 180.0));
    let report = report(&night, FileType::Tiff16);
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn the_typical_error_is_how_far_off_stars_really_are() {
    for trembling in [0.4, 1.2] {
        let mut night = night(View {
            north_pole: [0.2, -0.35, 0.9],
            lens: wide_angle(),
        });
        night.trembling = trembling;
        let report = report(&night, FileType::Tiff16);
        let typical = report["sky_model"]["typical_error"].as_f64().unwrap();
        assert!(
            (typical - trembling).abs() < 0.05,
            "{typical:.2} px instead of {trembling} px"
        );
    }
}

#[test]
fn both_poles_can_be_far_outside_the_picture() {
    let report = assert_found([1.0, -0.1, 0.02], wide_angle());

    assert!(
        report["sky_model"]["pole"].is_null(),
        "{}",
        report["sky_model"]
    );
}

/// A fisheye that shows the sky up to 84° to 129° from where it looks, depending on its kind.
fn fisheye(projection: Projection, centre: (f64, f64)) -> Lens {
    Lens {
        projection,
        focal_length: 400.0,
        centre,
        distortion: [0.02, -0.03],
    }
}

#[test]
fn every_kind_of_fisheye_is_told_from_an_ordinary_lens() {
    for (projection, centre) in [
        (Projection::Equisolid, (595.0, 402.0)),
        (Projection::Equidistant, (595.0, 402.0)),
        // In the middle of the picture, for the reason below.
        (Projection::Stereographic, (599.5, 399.5)),
    ] {
        assert_found([0.5, -0.4, 0.7], fisheye(projection, centre));
    }
}

/// Behind a stereographic lens, stars take exactly the same paths if the lens's centre is a little nearer to the
/// pole and the camera looks a little further away from it. No photo can tell which of the two it was, but both
/// put every star in the same place.
#[test]
fn stars_are_placed_right_when_the_lens_hides_where_its_centre_is() {
    let night = night(View {
        north_pole: [0.5, -0.4, 0.7],
        lens: fisheye(Projection::Stereographic, (595.0, 402.0)),
    });
    let report = report(&night, FileType::Tiff16);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn portraits_and_raw_files_are_followed_as_the_picture_is_shown() {
    for turned in [Turned::No, Turned::Left, Turned::Right, Turned::UpsideDown] {
        let mut night = night(View {
            north_pole: [0.3, -0.35, 0.9],
            lens: wide_angle(),
        });
        night.camera = Camera {
            noise: 20.0,
            turned: vec![turned],
            ..Default::default()
        };
        let report = report(&night, FileType::Raw);
        assert_model_is_right(&report, &night);
        assert_stars_are_where_it_puts_them(&report, &night);
    }
}

#[test]
fn a_long_lens_is_found_although_stars_move_far_in_every_frame() {
    // Like 95 mm on a full-frame camera. In one frame, a star moves by up to 27 px.
    let lens = Lens {
        projection: Projection::Rectilinear,
        focal_length: 3075.0,
        centre: (601.0, 398.0),
        distortion: [-0.005, 0.0],
    };
    let mut night = night(View {
        north_pole: [-0.6, -0.7, 0.35],
        lens,
    });
    // It shows only a small part of the sky.
    night.stars = Star::all_over_the_sky(40_000, 0.02, 1);
    let report = report(&night, FileType::Tiff16);
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn a_long_lens_that_points_at_the_pole_has_a_model() {
    // Stars turn around the middle of the picture, so from one frame to the next they move by less than 2 px.
    let night = MadeUpSequence {
        stars: Star::all_over_the_sky(100_000, 0.02, 1),
        frames: 60,
        exposure_seconds: 20.0,
        ..night(View {
            north_pole: [-0.02, 0.02, 1.0],
            lens: Lens {
                projection: Projection::Rectilinear,
                focal_length: 6500.0,
                centre: (600.0, 400.0),
                distortion: [0.0; 2],
            },
        })
    };
    let report = report(&night, FileType::Tiff16);
    assert_stars_are_where_it_puts_them(&report, &night);
}

/// A RAW night over land, with a camera that has some noise.
fn night_over_land() -> MadeUpSequence {
    MadeUpSequence {
        foreground: Some(Foreground {
            top: 620,
            light: [0.004, 0.004, 0.006],
        }),
        camera: Camera {
            noise: 20.0,
            ..Default::default()
        },
        ..night(View {
            north_pole: [0.2, -0.35, 0.9],
            lens: wide_angle(),
        })
    }
}

/// The lower half of the first five frames is almost white, and the last light is gone after about twenty.
fn dusk() -> Option<Dusk> {
    Some(Dusk {
        light: [2.0, 2.2, 3.0],
        halves_after: 2.0,
    })
}

/// Half the sky is covered for eight frames, and then all of it for three.
fn clouds() -> Vec<Clouds> {
    let clouds = |frames, cover| Clouds {
        frames,
        cover,
        light: [0.10, 0.08, 0.06],
    };
    vec![clouds(20..28, 0.5), clouds(28..31, 1.0)]
}

/// Bright and faint ones along the shore, and some in the sky.
fn lamps() -> Vec<Lamp> {
    let lamp = |number: u32| {
        let number = f64::from(number);
        Lamp {
            place: (13.7 * number, 610.0 - (number * number) % 97.0 * 4.0),
            light: [0.05 * (1.0 + number % 7.0); 3],
        }
    };
    (1..80).map(lamp).collect()
}

#[track_caller]
fn assert_found_in_spite_of_it(night: &MadeUpSequence) {
    let report = report(night, FileType::Raw);
    assert_model_is_right(&report, night);
    assert_stars_are_where_it_puts_them(&report, night);
}

#[test]
fn dusk_doesnt_throw_the_model_off() {
    assert_found_in_spite_of_it(&MadeUpSequence {
        dusk: dusk(),
        ..night_over_land()
    });
}

#[test]
fn clouds_dont_throw_the_model_off() {
    assert_found_in_spite_of_it(&MadeUpSequence {
        clouds: clouds(),
        ..night_over_land()
    });
}

#[test]
fn lit_frames_dont_throw_the_model_off() {
    assert_found_in_spite_of_it(&MadeUpSequence {
        lit_frames: vec![0, 11, 12, 33, 39],
        ..night_over_land()
    });
}

#[test]
fn lamps_dont_throw_the_model_off() {
    assert_found_in_spite_of_it(&MadeUpSequence {
        lamps: lamps(),
        ..night_over_land()
    });
}

#[test]
fn dusk_clouds_lit_frames_and_lamps_together_dont_throw_the_model_off() {
    assert_found_in_spite_of_it(&MadeUpSequence {
        dusk: dusk(),
        clouds: clouds(),
        lit_frames: vec![0, 11, 12, 33, 39],
        lamps: lamps(),
        ..night_over_land()
    });
}

/// Stacks a folder and checks that it works without a sky model, and that the command and the report say why.
#[track_caller]
fn assert_stacks_without_a_model(what: &str, photos: &Path, reason: &str, message: &str) {
    let out = tempfile::tempdir().unwrap();
    let output = stack(&[], photos, out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{what} failed: {failed}");
    assert!(out.path().join("stack.tif").exists());

    let report = fs::read_to_string(out.path().join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let model = &report["sky_model"];
    assert!(model.is_null(), "{what} gave a model: {model}");
    assert_eq!(report["no_sky_model_because"], reason, "{what}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains(message), "{what}: {said}");
}

const TOO_FEW_STARS: &str = "No sky model, because too few stars can be followed from frame to frame. The \
    stack is complete, only what needs the model is left out";

#[test]
fn a_sequence_with_too_few_stars_still_stacks_and_says_so() {
    let clear = night_over_land();
    let few = clear.stars.iter().take(20).cloned().collect(); // 3 of them are in the picture
    // They would do for a model, but one that is several pixels off by the end of the night.
    let is_in_the_picture = |star: &&Star| {
        [0, 39].iter().all(|&frame| {
            let (x, y) = clear.star_position(star, clear.middle(frame));
            (20.0..1180.0).contains(&x) && (20.0..500.0).contains(&y)
        })
    };
    let bright = |star: &&Star| star.colour[1] > 0.1;
    let seven = clear.stars.iter().filter(bright).filter(is_in_the_picture);
    let seven: Vec<_> = seven.take(7).cloned().collect();
    assert_eq!(seven.len(), 7);
    let overcast = vec![Clouds {
        frames: 0..40,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }];
    let nights = [
        (
            "a few stars",
            MadeUpSequence {
                stars: few,
                ..clear.clone()
            },
        ),
        (
            "seven stars",
            MadeUpSequence {
                stars: seven,
                ..clear.clone()
            },
        ),
        (
            "an overcast night",
            MadeUpSequence {
                clouds: overcast,
                ..clear.clone()
            },
        ),
        (
            "clouds without stars",
            MadeUpSequence {
                stars: Vec::new(),
                clouds: vec![Clouds {
                    frames: 0..40,
                    cover: 0.5,
                    light: [0.10, 0.08, 0.06],
                }],
                ..clear.clone()
            },
        ),
        (
            "lamps",
            MadeUpSequence {
                stars: Vec::new(),
                lamps: lamps(),
                ..clear
            },
        ),
    ];
    for (what, night) in nights {
        let photos = tempfile::tempdir().unwrap();
        night.write(photos.path(), FileType::Raw).unwrap();
        assert_stacks_without_a_model(what, photos.path(), "too_few_stars", TOO_FEW_STARS);
    }
}

#[test]
fn a_lit_foreground_isnt_taken_for_stars_that_hardly_move() {
    // A random night: few stars, clouds all the time, and a foreground that is lit in some frames in a row. In the
    // picture of a far too wide lens, stars would stand almost as still as the foreground.
    let mut murky = MadeUpSequence {
        width: 900,
        height: 1200,
        exposure_seconds: 30.0,
        clouds: vec![Clouds {
            frames: 0..40,
            cover: 0.421_211_630,
            light: [0.10, 0.08, 0.06],
        }],
        foreground: Some(Foreground {
            top: 738,
            light: [0.004, 0.004, 0.006],
        }),
        lit_frames: vec![1, 6, 8, 17, 20, 21, 25, 29, 32, 33, 36],
        ..night(View {
            north_pole: [-0.664_207_942, -0.594_890_994, -0.452_694_725],
            lens: Lens {
                projection: Projection::Rectilinear,
                focal_length: 5000.0 / 3.0,
                centre: (453.174_991, 602.323_494),
                distortion: [0.017_040_669, 0.034_890_018],
            },
        })
    };
    murky.camera.noise = 5.0;
    for (sky, has_enough) in [(14, false), (25, false), (9, true)] {
        let night = MadeUpSequence {
            stars: Star::all_over_the_sky(1939, 0.02, sky),
            ..murky.clone()
        };
        if has_enough {
            let report = report(&night, FileType::Raw);
            let focal_length = &report["sky_model"]["lens"]["focal_length"];
            let focal_length = focal_length.as_f64().expect("ten stars are enough");
            assert!((1650.0..1684.0).contains(&focal_length), "{focal_length}");
        } else {
            let photos = tempfile::tempdir().unwrap();
            night.write(photos.path(), FileType::Raw).unwrap();
            let what = format!("sky {sky}");
            assert_stacks_without_a_model(&what, photos.path(), "too_few_stars", TOO_FEW_STARS);
        }
    }
}

#[test]
fn spots_that_dont_turn_with_the_sky_are_no_stars() {
    // Every frame has spots in other places, like glitter on water.
    let photos = tempfile::tempdir().unwrap();
    for number in 0..30 {
        let glitter = MadeUpSequence {
            stars: Star::all_over_the_sky(4000, 0.02, 100 + number),
            frames: 1,
            ..night(View {
                north_pole: [0.2, -0.35, 0.9],
                lens: wide_angle(),
            })
        };
        let change = |_, details: &mut Details| {
            details.name = format!("frame-{number:04}");
            details.clock = Some(120.0 * f64::from(number));
        };
        glitter
            .write_with(photos.path(), FileType::Tiff8, change)
            .unwrap();
    }
    assert_stacks_without_a_model("glitter", photos.path(), "too_few_stars", TOO_FEW_STARS);
}

#[test]
fn two_frames_are_too_few_for_a_model() {
    let photos = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        frames: 2,
        ..night_over_land()
    };
    night.write(photos.path(), FileType::Raw).unwrap();
    assert_stacks_without_a_model(
        "two frames",
        photos.path(),
        "too_few_frames",
        "No sky model, because it takes at least 3 frames",
    );
}

#[test]
fn the_stars_tell_how_long_a_pause_was_when_the_clock_doesnt() {
    // Somebody changes the battery for 17 minutes. The camera has lost its time, and is set to an hour before.
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    night.pauses = vec![(15, 1000.0)];
    let report = report_with(&night, FileType::Tiff16, |frame, details| {
        details.shutter_count = Some(5000 + frame);
        if frame >= 15 {
            *details.clock.as_mut().unwrap() -= 3600.0;
        }
        // One more photo doesn't say when it was taken.
        if frame == 30 {
            details.clock = None;
        }
    });
    assert_eq!(report["clock_changes"].as_array().unwrap().len(), 1);
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn the_stars_are_believed_when_somebody_set_the_clock_in_between() {
    // The camera went on without a pause, so the new time looks like one, or like a hurry.
    for seconds in [-60.0, 5.0, 30.0, 60.0, 600.0, 3600.0] {
        let night = night(View {
            north_pole: [0.2, -0.35, 0.9],
            lens: wide_angle(),
        });
        let report = report_with(&night, FileType::Tiff16, |frame, details| {
            if frame >= 20 {
                *details.clock.as_mut().unwrap() += seconds;
            }
        });
        eprintln!("The clock is changed by {seconds} s"); // shown if it fails
        assert_model_is_right(&report, &night);
        assert_stars_are_where_it_puts_them(&report, &night);
        assert_eq!(report["sky_model"]["unconfirmed_steps"], json!([]));
    }
}

#[test]
fn a_real_pause_is_confirmed_by_the_stars() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    night.pauses = vec![(7, 45.0), (15, 1000.0), (31, 7200.0)];
    let report = report(&night, FileType::Tiff16);
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
    assert_eq!(report["sky_model"]["unconfirmed_steps"], json!([]));
}

#[test]
fn clouds_dont_hide_how_long_a_pause_was() {
    // The clouds come before the pause and leave after it.
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    night.pauses = vec![(20, 1000.0)];
    night.clouds = vec![Clouds {
        frames: 18..22,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }];
    let report = report_with(&night, FileType::Tiff16, |frame, details| {
        if frame >= 20 {
            *details.clock.as_mut().unwrap() -= 3600.0;
        }
    });
    assert_model_is_right(&report, &night);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn the_report_says_where_neither_the_clock_nor_the_stars_tell_the_time() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    // The clouds stay.
    night.clouds = vec![Clouds {
        frames: 18..40,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }];
    night.pauses = vec![(20, 1000.0)];
    for (seconds, assumed, message) in [
        (-3600.0, "usual_time", "so the usual time is assumed"),
        (0.0, "camera_clock", "so the camera's clock is believed"),
    ] {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let change = |frame, details: &mut Details| {
            if frame >= 20 {
                *details.clock.as_mut().unwrap() += seconds;
            }
        };
        night
            .write_with(photos.path(), FileType::Tiff16, change)
            .unwrap();
        let output = stack(&[], photos.path(), out.path());
        let said = String::from_utf8_lossy(&output.stdout);
        let text = fs::read_to_string(out.path().join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            report["sky_model"]["unconfirmed_steps"],
            json!([{"between": ["frame-0020.tif", "frame-0021.tif"], "assumed": assumed}])
        );
        let expected = format!(
            "The stars don't show how long it was from frame-0020.tif to frame-0021.tif, {message}"
        );
        assert!(said.contains(&expected), "{said}");
    }
}

/// Stacks a night whose clock somebody changed: from which frames on, and by how many seconds. Some frames don't
/// say when they were taken. The order they were taken in is known all the same.
fn report_of(
    night: &MadeUpSequence,
    changes: &[(u32, f64)],
    without_time: &[u32],
) -> serde_json::Value {
    report_with(night, FileType::Tiff16, |frame, details| {
        details.shutter_count = Some(5000 + frame);
        for (from, seconds) in changes {
            if frame >= *from {
                *details.clock.as_mut().unwrap() += seconds;
            }
        }
        if without_time.contains(&frame) {
            details.clock = None;
        }
    })
}

/// The steps that the report calls unconfirmed, by the numbers of their second frames.
fn unconfirmed(report: &serde_json::Value) -> Vec<usize> {
    let steps = report["sky_model"]["unconfirmed_steps"].as_array().unwrap();
    let number = |step: &serde_json::Value| {
        let name = step["between"][1].as_str().unwrap();
        name["frame-".len()..][..4].parse::<usize>().unwrap() - 1
    };
    steps.iter().map(number).collect()
}

/// Checks the rule that every step in the report is right or called unconfirmed.
#[track_caller]
fn assert_wrong_steps_are_listed(report: &serde_json::Value, night: &MadeUpSequence, what: &str) {
    let turned = report["sky_model"]["turned_degrees"].as_array().unwrap();
    let seconds = |frame: usize| turned[frame].as_f64().unwrap() / 360.0 * 86_164.090_5;
    let listed = unconfirmed(report);
    for frame in 1..turned.len() {
        let step = seconds(frame) - seconds(frame - 1);
        let known = night.middle(frame as u32) - night.middle(frame as u32 - 1);
        assert!(
            step > -1.0,
            "{what}: the sky turns back before frame {frame}"
        );
        // In 4 seconds, a star moves by up to 0.17 px.
        assert!(
            (step - known).abs() < 4.0 || listed.contains(&frame),
            "{what}: the step to frame {frame} is {step:.0} s instead of {known:.0} s, and only {listed:?} are \
             listed"
        );
    }
}

/// Where stars are there before and after it all, they tell how long it was together, whatever happened.
#[track_caller]
fn assert_right_in_the_end(report: &serde_json::Value, night: &MadeUpSequence, what: &str) {
    let last = night.frames - 1;
    let turned = &report["sky_model"]["turned_degrees"][last as usize];
    let known = night.middle(last) - night.middle(0);
    let off = turned.as_f64().unwrap() / 360.0 * 86_164.090_5 - known;
    assert!(off.abs() < 4.0, "{what}: {off:.0} s off in the end");
}

#[test]
fn every_wrong_step_is_listed_whatever_comes_together() {
    let clouds = |frames| Clouds {
        frames,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    };
    struct Case {
        what: &'static str,
        clouds: Option<Clouds>,
        pause: (u32, f64),
        /// From which frame on the clock is changed, and by how much.
        change: (u32, f64),
        without_time: Option<u32>,
        /// The steps that nobody can tell, and what is assumed.
        unconfirmed: &'static [(usize, &'static str)],
    }
    let easy = || Case {
        what: "",
        clouds: None,
        pause: (20, 1000.0),
        change: (0, 0.0),
        without_time: None,
        unconfirmed: &[],
    };
    for case in [
        Case {
            what: "the first frame has no time",
            without_time: Some(0),
            ..easy()
        },
        Case {
            what: "the last frame has no time",
            without_time: Some(39),
            ..easy()
        },
        Case {
            what: "a cloudy frame has no time",
            clouds: Some(clouds(9..12)),
            without_time: Some(10),
            unconfirmed: &[(10, "usual_time"), (11, "usual_time")],
            ..easy()
        },
        Case {
            what: "the clock is changed and then there is a pause, both behind clouds",
            clouds: Some(clouds(16..25)),
            pause: (23, 1500.0),
            change: (17, 900.0),
            unconfirmed: &[(17, "camera_clock"), (23, "what_is_left")],
            ..easy()
        },
        Case {
            what: "the clock is set forward and then there is a short pause, both behind clouds",
            clouds: Some(clouds(16..25)),
            pause: (23, 100.0),
            change: (17, 3000.0),
            // The clock shows more time than there was before the stars came back.
            unconfirmed: &[(17, "what_is_left"), (23, "what_is_left")],
            ..easy()
        },
        Case {
            what: "a frame without a time after a pause behind long clouds",
            clouds: Some(clouds(0..30)),
            pause: (30, 1000.0),
            change: (30, -3600.0),
            without_time: Some(30),
            unconfirmed: &[(30, "usual_time")],
        },
        Case {
            what: "after a pause, a frame without a time and then only clouds",
            clouds: Some(clouds(12..40)),
            pause: (11, 700.0),
            without_time: Some(11),
            // The clock went on all the time, and the stars show how much of it was before that frame.
            unconfirmed: &[(12, "what_is_left")],
            ..easy()
        },
        Case {
            what: "the clock is set back by as long as the pause",
            change: (20, -1000.0),
            ..easy()
        },
        Case {
            what: "the clock is set back by half of the pause",
            pause: (20, 3000.0),
            change: (20, -1500.0),
            ..easy()
        },
        Case {
            what: "five hours, and the clock is changed",
            pause: (20, 18_000.0),
            change: (20, -36_000.0),
            ..easy()
        },
        Case {
            what: "the clock is a little off after a long pause",
            pause: (20, 7200.0),
            change: (20, 14.0),
            ..easy()
        },
        Case {
            what: "the clock is a little off soon after a long pause",
            pause: (11, 2880.0),
            change: (16, 20.0),
            ..easy()
        },
        Case {
            what: "the clock is a minute off after ten hours",
            pause: (20, 36_000.0),
            change: (20, 60.0),
            ..easy()
        },
        Case {
            what: "more than a day, and the clock is changed",
            pause: (20, 90_000.0),
            change: (20, 600.0),
            ..easy()
        },
    ] {
        let mut night = night(View {
            north_pole: [0.2, -0.35, 0.9],
            lens: wide_angle(),
        });
        night.pauses = vec![case.pause];
        night.clouds = case.clouds.into_iter().collect();
        let without_time: Vec<_> = case.without_time.into_iter().collect();
        let report = report_of(&night, &[case.change], &without_time);
        assert_wrong_steps_are_listed(&report, &night, case.what);
        let steps = report["sky_model"]["unconfirmed_steps"].as_array().unwrap();
        let assumed = steps.iter().map(|step| step["assumed"].as_str().unwrap());
        let listed: Vec<_> = unconfirmed(&report).into_iter().zip(assumed).collect();
        assert_eq!(listed, case.unconfirmed, "{}", case.what);
        if case.without_time != Some(30) {
            assert_right_in_the_end(&report, &night, case.what);
        }
    }
}

/// Clear skies with the northern pole in the picture.
fn easy_night() -> MadeUpSequence {
    night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    })
}

/// Like 35 mm on a full-frame camera, with the pole far outside the picture. After two hours, hardly any of the
/// stars are the same.
fn night_far_from_the_pole() -> MadeUpSequence {
    let lens = Lens {
        focal_length: 1200.0,
        ..wide_angle()
    };
    MadeUpSequence {
        stars: Star::all_over_the_sky(16_000, 0.02, 1),
        exposure_seconds: 58.0,
        ..night(View {
            north_pole: [-0.6, -0.7, 0.35],
            lens,
        })
    }
}

fn all_covered(frames: Range<u32>) -> Clouds {
    Clouds {
        frames,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }
}

#[test]
fn a_clock_that_was_set_back_by_as_long_as_the_pause_is_found_everywhere() {
    // The clock shows an ordinary step.
    let (many, few) = (easy_night().stars, Star::all_over_the_sky(300, 0.1, 1));
    for (at, clouds, stars) in [
        (20, Some(20..21), &many),
        (20, Some(17..23), &many),
        (2, None, &many),
        (39, None, &many),
        (20, None, &few),
    ] {
        let mut night = easy_night();
        night.stars.clone_from(stars);
        night.pauses = vec![(at, 1000.0)];
        night.clouds = clouds.map(all_covered).into_iter().collect();
        let report = report_of(&night, &[(at, -1000.0)], &[]);
        let what = format!("{at}, {} stars, {:?}", stars.len(), night.clouds);
        assert_wrong_steps_are_listed(&report, &night, &what);
        assert_right_in_the_end(&report, &night, &what);
    }
}

#[test]
fn clouds_and_lamps_dont_make_ordinary_steps_doubtful() {
    // Between them, there are only a few real stars.
    let mut night = easy_night();
    night.lamps = lamps();
    night.clouds = vec![Clouds {
        cover: 0.8,
        ..all_covered(16..22)
    }];
    let report = report(&night, FileType::Tiff16);
    assert!(unconfirmed(&report).is_empty(), "{report}");
}

#[test]
fn thin_places_in_the_clouds_dont_hide_how_long_a_pause_was() {
    // Next to the pause, each frame shows some stars, but not the same ones.
    for cover in [0.7, 0.8, 0.9] {
        let mut night = easy_night();
        night.clouds = vec![Clouds {
            cover,
            ..all_covered(16..24)
        }];
        night.pauses = vec![(20, 1000.0)];
        let report = report_of(&night, &[(20, -3600.0)], &[]);
        let listed = unconfirmed(&report);
        assert!(listed.is_empty(), "{cover} covered: {listed:?} are listed");
        assert_wrong_steps_are_listed(&report, &night, "thin clouds");
    }
}

#[test]
fn a_pause_after_two_photos_leaves_enough_for_a_model() {
    let mut night = easy_night();
    night.frames = 5;
    night.pauses = vec![(2, 1000.0)];
    let report = report(&night, FileType::Tiff16);
    assert!(unconfirmed(&report).is_empty());
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn a_moved_camera_is_listed_wherever_it_was() {
    for (seconds, at, clouds) in [
        (118.0, 1, None),
        (118.0, 2, None),
        (118.0, 20, Some(20..21)),
        (118.0, 38, None),
        (118.0, 39, None),
        (28.0, 3, None),
        (28.0, 35, None),
    ] {
        let mut night = easy_night();
        night.exposure_seconds = seconds;
        night.moved = Some((at, (9.0, -6.0)));
        night.clouds = clouds.map(all_covered).into_iter().collect();
        let report = report(&night, FileType::Tiff16);
        let listed = unconfirmed(&report);
        assert!(
            listed.contains(&(at as usize)),
            "{seconds} s, moved at {at}, but only {listed:?} are listed"
        );
        assert!(worst_time(&report, &night) < 1.0, "{report}");
    }
}

#[test]
fn a_touched_camera_doesnt_hide_a_changed_clock() {
    for change in [-60.0, 60.0, 90.0] {
        let mut night = easy_night();
        night.moved = Some((20, (0.6, -0.6)));
        let report = report_of(&night, &[(20, change)], &[]);
        assert_wrong_steps_are_listed(&report, &night, &format!("{change} s"));
    }
}

#[test]
fn a_long_lens_that_was_moved_along_the_trails_doesnt_make_the_clock_wrong() {
    // All stars are where they would be 20 seconds later.
    let mut night = night(View {
        north_pole: [-0.6, -0.7, 0.35],
        lens: Lens {
            focal_length: 3075.0,
            distortion: [-0.005, 0.0],
            ..wide_angle()
        },
    });
    night.stars = Star::all_over_the_sky(40_000, 0.02, 1);
    night.moved = Some((20, (3.0, -3.0)));
    let report = report(&night, FileType::Tiff16);
    assert_eq!(unconfirmed(&report), [20]);
    assert!(worst_time(&report, &night) < 1.0, "{report}");
}

#[test]
fn a_camera_that_was_moved_a_little_during_a_pause_is_listed() {
    let mut night = easy_night();
    night.pauses = vec![(20, 300.0)];
    night.moved = Some((20, (2.0, -1.5)));
    assert_eq!(unconfirmed(&report(&night, FileType::Tiff16)), [20]);
}

#[test]
fn a_changed_clock_and_a_moved_camera_together_are_listed() {
    // Another time than the right one brings the stars close to where they are, but not as close as usual.
    let lens = Lens {
        focal_length: 1256.0,
        ..wide_angle()
    };
    let mut night = night(View {
        north_pole: [-0.16, 0.67, 0.30],
        lens,
    });
    night.exposure_seconds = 30.0;
    night.pauses = vec![(17, 196.0)];
    night.moved = Some((17, (-2.9, -0.9)));
    // Without a battery, the clock starts again. If somebody only sets it, it still goes on.
    for change in [-3e8, 300.0] {
        let report = report_of(&night, &[(17, change)], &[]);
        assert_eq!(unconfirmed(&report), [17], "{change} s");
    }
}

#[test]
fn a_camera_that_rolled_isnt_taken_for_a_sky_that_turned() {
    // The camera points at the pole, so both look the same. Here, the sky turned by 3° more than the clock says.
    let mut night = night(View {
        north_pole: [0.0, 0.0, 1.0],
        lens: Lens {
            focal_length: 1021.0,
            ..wide_angle()
        },
    });
    night.exposure_seconds = 30.0;
    night.pauses = vec![(19, 718.0)];
    let report = report_of(&night, &[(19, -718.0)], &[]);
    assert_eq!(unconfirmed(&report), [19]);
}

#[test]
fn thin_clouds_dont_hide_a_clock_that_was_set_back_by_as_long_as_the_pause() {
    // Two clear photos are on one side of it, but the cloudy ones next to them seem to show many stars too.
    for (clouds, pause) in [(2..5, 3), (17..20, 19)] {
        let mut night = night_far_from_the_pole();
        (night.frames, night.exposure_seconds) = (22, 20.0);
        night.clouds = vec![Clouds {
            cover: 0.7,
            ..all_covered(clouds)
        }];
        night.pauses = vec![(pause, 2400.0)];
        let report = report_of(&night, &[(pause, -2400.0)], &[]);
        assert_wrong_steps_are_listed(&report, &night, &format!("pause at {pause}"));
    }
}

#[test]
fn a_pause_of_nearly_a_day_doesnt_turn_the_sky_back() {
    // The stars are almost where they were again, a little less far than in the frame before.
    let mut night = easy_night();
    night.pauses = vec![(20, 86_000.0)];
    let report = report_of(&night, &[(20, -86_400.0)], &[]);
    assert_wrong_steps_are_listed(&report, &night, "nearly a day");
}

#[test]
fn short_exposures_at_odd_times_arent_doubtful() {
    // Somebody pressed the button by hand, so hardly two steps are as long as each other.
    let mut night = easy_night();
    (night.exposure_seconds, night.dead_seconds) = (10.0, 2.0);
    let odd = [3.0, 1.0, 4.0, 3.0, 0.0, 0.0, 2.0, 5.0, 0.0, 4.0, 1.0];
    let odd = (1..night.frames).zip(odd.into_iter().cycle());
    night.pauses = odd.collect();
    let report = report(&night, FileType::Tiff16);
    let listed = unconfirmed(&report);
    assert!(listed.is_empty(), "{listed:?} are listed");
}

#[test]
fn a_long_pause_doesnt_spoil_the_steps_that_the_stars_tell() {
    let mut night = night_far_from_the_pole();
    night.pauses = vec![(20, 7000.0)];
    let report = report_of(&night, &[(20, -20_000.0)], &[]);
    assert_wrong_steps_are_listed(&report, &night, "one pause");
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn a_frame_between_two_long_pauses_keeps_its_time() {
    // Together, the pauses are so long that only this frame shares many stars with those before and after it.
    let mut night = night_far_from_the_pole();
    night.frames = 100;
    night.pauses = vec![(50, 7000.0), (51, 7000.0)];
    let changes = [(12, 60.0), (50, -20_000.0), (51, -20_000.0), (75, 60.0)];
    let report = report_of(&night, &changes, &[]);
    assert_wrong_steps_are_listed(&report, &night, "two pauses");
}

#[test]
fn frames_without_a_time_are_placed_by_those_after_them() {
    let mut night = easy_night();
    night.pauses = vec![(2, 900.0)];
    night.clouds = vec![all_covered(0..1)];
    let report = report_of(&night, &[], &[0, 1, 2]);
    assert_wrong_steps_are_listed(&report, &night, "the first three have no time");
}

#[test]
fn the_sky_never_turns_back() {
    // Between the frames before and after the one without a time, the clock shows less than one step.
    let mut night = easy_night();
    night.clouds = vec![all_covered(10..40)];
    let report = report_of(&night, &[(12, -200.0)], &[11]);
    assert_wrong_steps_are_listed(&report, &night, "the clock is set back a little");
    assert_eq!(unconfirmed(&report), [11, 12]);
}

#[test]
fn a_few_short_exposures_have_a_model_although_the_camera_was_moved() {
    // Only in those before it do the stars move far enough to be told from what stands still.
    let mut night = MadeUpSequence {
        frames: 14,
        exposure_seconds: 7.4,
        dead_seconds: 3.4,
        ..night(View {
            north_pole: [0.19, -0.69, -0.17],
            lens: fisheye(Projection::Equidistant, (600.0, 400.0)),
        })
    };
    night.moved = Some((10, (-20.8, -4.7)));
    let report = report(&night, FileType::Tiff16);
    assert_eq!(unconfirmed(&report), [10], "{}", report["sky_model"]);
}

#[test]
fn a_long_night_of_short_exposures_has_a_model() {
    // From frame to frame, a star moves by about a pixel.
    let mut night = easy_night();
    (night.frames, night.exposure_seconds) = (240, 28.0);
    let report = report(&night, FileType::Tiff16);
    assert_stars_are_where_it_puts_them(&report, &night);
}

#[test]
fn lamps_that_are_lit_for_a_short_time_dont_confirm_a_pause() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    let mut random = Random::new(3);
    let mut lamp = || Lamp {
        place: (random.between(20.0, 1180.0), random.between(20.0, 780.0)),
        light: [0.4; 3],
    };
    night.lamps = (0..30).map(|_| lamp()).collect();
    night.lamps_lit = 18..22;
    night.clouds = vec![Clouds {
        frames: 18..22,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }];
    night.pauses = vec![(20, 1000.0)];
    let report = report(&night, FileType::Tiff16);
    assert_wrong_steps_are_listed(&report, &night, "lamps");
    assert_model_is_right(&report, &night);
    // It's the only step that isn't as long as usual.
    let listed = unconfirmed(&report);
    assert!(listed.iter().all(|&step| step == 20), "{listed:?}");
}

#[test]
fn lamps_arent_taken_for_stars_where_every_step_is_unusual() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    let mut random = Random::new(4);
    let mut lamp = || Lamp {
        place: (random.between(20.0, 1180.0), random.between(20.0, 780.0)),
        light: [0.4; 3],
    };
    night.lamps = (0..30).map(|_| lamp()).collect();
    night.lamps_lit = 18..22;
    night.clouds = vec![Clouds {
        frames: 18..22,
        cover: 1.0,
        light: [0.10, 0.08, 0.06],
    }];
    night.pauses = vec![(19, 300.0), (20, 500.0), (21, 400.0)];
    let report = report(&night, FileType::Tiff16);
    assert_wrong_steps_are_listed(&report, &night, "lamps");
}

#[test]
fn a_frame_without_a_time_is_placed_although_stars_hardly_move_until_the_next() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    (night.exposure_seconds, night.dead_seconds) = (10.0, 1.0);
    night.pauses = vec![(20, 60.0)];
    let report = report_with(&night, FileType::Tiff16, |frame, details| {
        details.shutter_count = Some(5000 + frame);
        if frame == 20 {
            details.clock = None;
        }
    });
    assert_wrong_steps_are_listed(&report, &night, "short exposures");
    assert!(unconfirmed(&report).is_empty());
}

#[test]
fn where_the_camera_was_moved_the_stars_confirm_nothing() {
    for pauses in [vec![(20, 300.0)], Vec::new()] {
        let mut night = night(View {
            north_pole: [0.2, -0.35, 0.9],
            lens: wide_angle(),
        });
        night.pauses = pauses;
        night.moved = Some((20, (9.0, -6.0)));
        let report = report(&night, FileType::Tiff16);
        assert_eq!(unconfirmed(&report), [20]);
        // The clock is right.
        assert!(worst_time(&report, &night) < 1.0, "{report}");
    }
}

#[test]
fn a_camera_that_was_only_touched_doesnt_make_the_clock_wrong() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    night.pauses = vec![(20, 400.0)];
    night.moved = Some((20, (0.6, -0.6)));
    let report = report(&night, FileType::Tiff16);
    assert!(unconfirmed(&report).is_empty());
    // Another time would suit the stars a little better.
    assert!(worst_time(&report, &night) < 1.0, "{report}");
}

#[test]
fn a_wrong_time_is_never_called_certain() {
    const NIGHTS: u32 = 30;
    let next = AtomicU32::new(0);
    let work = || {
        let mut certain = 0;
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            if number >= NIGHTS {
                return certain;
            }
            certain += u32::from(is_certain_and_right(number));
        }
    };
    let certain: u32 = thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        let certain = workers.into_iter().map(|worker| worker.join().unwrap());
        certain.sum()
    });
    assert!(
        certain > NIGHTS / 2,
        "only {certain} of {NIGHTS} are certain"
    );
}

/// Draws a night with pauses, clouds, frames without a time and a clock that somebody changes, all by chance. Fails
/// if a wrong step isn't listed, and returns whether none is.
fn is_certain_and_right(number: u32) -> bool {
    let mut random = Random::new(number);
    let frames = 12 + random.below(20);
    let anywhere = |random: &mut Random| 1 + random.below(frames - 1);
    let mut night = night(View {
        north_pole: [(); 3].map(|()| random.between(-1.0, 1.0)),
        lens: wide_angle(),
    });
    night.frames = frames;
    night.exposure_seconds = random.between(20.0, 180.0);
    night.pauses = (0..random.below(3))
        .map(|_| (anywhere(&mut random), random.between(1.0, 2000.0)))
        .collect();
    night.clouds = (0..random.below(3))
        .map(|_| {
            let first = anywhere(&mut random);
            Clouds {
                frames: first..first + 1 + random.below(8),
                cover: random.between(0.4, 1.0),
                light: [0.10, 0.08, 0.06],
            }
        })
        .collect();
    let changes: Vec<_> = (0..random.below(3))
        .map(|_| (anywhere(&mut random), random.between(-4000.0, 4000.0)))
        .collect();
    let without_time: Vec<_> = (0..random.below(3)).map(|_| random.below(frames)).collect();
    let report = report_of(&night, &changes, &without_time);
    if report["sky_model"].is_null() {
        return false;
    }
    let what = format!(
        "night {number}, the clock is changed by {changes:?}, pauses {:?}, clouds {:?}, no time {without_time:?}",
        night.pauses, night.clouds
    );
    assert_wrong_steps_are_listed(&report, &night, &what);
    unconfirmed(&report).is_empty()
}

/// By how many seconds the model is wrong about when a frame was taken, for the worst of them.
fn worst_time(report: &serde_json::Value, night: &MadeUpSequence) -> f64 {
    let turned = report["sky_model"]["turned_degrees"].as_array().unwrap();
    let off = turned.iter().enumerate().map(|(frame, turned)| {
        let seconds = turned.as_f64().unwrap() / 360.0 * 86_164.090_5;
        (seconds - night.capture_time(frame as u32) + night.capture_time(0)).abs()
    });
    off.fold(0.0, f64::max)
}

#[test]
fn times_in_whole_seconds_are_made_exact_by_the_stars() {
    let mut night = night(View {
        north_pole: [-0.6, -0.7, 0.35],
        lens: Lens {
            projection: Projection::Rectilinear,
            focal_length: 3075.0,
            centre: (601.0, 398.0),
            distortion: [-0.005, 0.0],
        },
    });
    night.stars = Star::all_over_the_sky(40_000, 0.02, 1);
    night.dead_seconds = 2.37;
    let report = report_with(&night, FileType::Tiff16, |_, details| {
        details.sub_seconds = false;
    });
    assert_model_is_right(&report, &night);
    // In one second, a star moves by 0.22 px.
    let typical_error = report["sky_model"]["typical_error"].as_f64().unwrap();
    assert!(typical_error < 0.03, "{typical_error} px");
}

#[test]
fn photos_that_dont_say_when_they_were_taken_get_no_model() {
    let photos = tempfile::tempdir().unwrap();
    let night = night_over_land();
    let change = |_, details: &mut Details| details.clock = None;
    night
        .write_with(photos.path(), FileType::Raw, change)
        .unwrap();
    assert_stacks_without_a_model(
        "a night without times",
        photos.path(),
        "no_capture_times",
        "No sky model, because too few photos say when they were taken, or the clock was changed between them",
    );
}

fn picture(file: &Path) -> image::Rgb32FImage {
    image::open(file).unwrap().into_rgb32f()
}

#[test]
fn the_paths_are_drawn_over_the_trails() {
    let mut night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    // Few enough to leave most of the picture empty, and none so close that two of them look like one.
    let mut apart: Vec<(Star, (f64, f64))> = Vec::new();
    for star in night.stars.drain(..600).collect::<Vec<_>>() {
        let (x, y) = night.star_position(&star, 2400.0);
        if (apart.iter()).all(|(_, other)| (x - other.0).hypot(y - other.1) > 12.0) {
            apart.push((star, (x, y)));
        }
    }
    night.stars = apart.into_iter().map(|(star, _)| star).collect();
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    night.write(photos.path(), FileType::Tiff16).unwrap();
    let output = stack(&["--draw-paths"], photos.path(), out.path());
    assert!(output.status.success());
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("paths.tif"), "{said}");

    // Everything within 1.5 px of where a star went, from the middle of the first frame to that of the last.
    let mut is_on_a_path = vec![false; 1200 * 800];
    let first = night.exposure_seconds / 2.0;
    let last = first + night.capture_time(night.frames - 1);
    let mut stars_in_the_picture = 0;
    for star in &night.stars {
        let places = (0..=2000).map(|step| first + (last - first) * f64::from(step) / 2000.0);
        let places = places.map(|seconds| night.star_position(star, seconds));
        let mut is_in_the_picture = false;
        for (x, y) in places {
            for (column, row) in (-2..=2).flat_map(|a| (-2..=2).map(move |b| (a, b))) {
                let (column, row) = (x.round() + f64::from(column), y.round() + f64::from(row));
                let inside = (0.0..1200.0).contains(&column) && (0.0..800.0).contains(&row);
                if inside && (column - x).hypot(row - y) <= 1.5 {
                    is_on_a_path[row as usize * 1200 + column as usize] = true;
                    is_in_the_picture = true;
                }
            }
        }
        stars_in_the_picture += u32::from(is_in_the_picture);
    }
    let share = is_on_a_path.iter().filter(|on| **on).count() as f64 / (1200.0 * 800.0);
    assert!(share < 0.15, "{share} of the picture proves nothing");

    let plain = picture(&out.path().join("stack.tif"));
    let drawn = picture(&out.path().join("paths.tif"));
    let mut points = 0;
    for ((x, y, before), after) in plain.enumerate_pixels().zip(drawn.pixels()) {
        if before == after {
            continue;
        }
        let place = y as usize * 1200 + x as usize;
        assert!(is_on_a_path[place], "there is no star's path at {x}, {y}");
        points += 1;
    }
    // A line covers the point below its middle completely, and those beside it only a little.
    let is_green = |[red, green, blue]: [f32; 3]| green > 1.5 * red && green > 1.5 * blue;
    let green = drawn.pixels().filter(|point| is_green(point.0)).count();
    assert!(
        green > points as usize / 2,
        "{green} of {points} points are green"
    );
    // Half of each path is left open, so that the trail can be seen.
    println!("{points} points for {stars_in_the_picture} stars, {share} of the picture");
    assert!(points > 40 * stars_in_the_picture, "{points} points");
}

#[test]
fn the_number_of_threads_doesnt_change_the_model() {
    let photos = tempfile::tempdir().unwrap();
    let mut night = night_over_land();
    night.clouds = clouds();
    night.write(photos.path(), FileType::Raw).unwrap();
    let model_with = |threads: &str| {
        let out = tempfile::tempdir().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_star-line"));
        command.env("RAYON_NUM_THREADS", threads).arg("stack");
        command.arg(photos.path()).arg("--out").arg(out.path());
        assert!(command.output().unwrap().status.success());
        let report = fs::read_to_string(out.path().join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        report["sky_model"].clone()
    };
    let one = model_with("1");
    assert!(one.is_object());
    assert_eq!(one, model_with("7"));
}

#[test]
fn years_between_two_photos_are_no_trouble() {
    const YEARS: f64 = 30.0 * 365.0 * 86_400.0;
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    // The camera was used in between, so nothing says that its clock was changed.
    let change = |frame, details: &mut Details| {
        let later = u32::from(frame >= 20);
        details.shutter_count = Some(5000 + frame + later * 20_000);
        *details.clock.as_mut().unwrap() += f64::from(later) * YEARS;
    };
    night
        .write_with(photos.path(), FileType::Tiff8, change)
        .unwrap();
    let started = Instant::now();
    let output = stack(&["--draw-paths"], photos.path(), out.path());
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{failed}");
    assert!(out.path().join("paths.tif").exists());
    let seconds = started.elapsed().as_secs();
    assert!(seconds < 60, "it took {seconds} s");
}

#[test]
fn paths_from_an_earlier_stack_dont_stay_next_to_a_new_one() {
    let night = night(View {
        north_pole: [0.2, -0.35, 0.9],
        lens: wide_angle(),
    });
    let out = tempfile::tempdir().unwrap();
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path(), FileType::Tiff8).unwrap();
    let two_frames = tempfile::tempdir().unwrap();
    let short = MadeUpSequence { frames: 2, ..night };
    short.write(two_frames.path(), FileType::Tiff8).unwrap();

    let paths = out.path().join("paths.tif");
    for (options, photos) in [
        (&[][..], &photos),                   // nobody wants them
        (&["--draw-paths"][..], &two_frames), // there is no model
    ] {
        assert!(
            stack(&["--draw-paths"], photos.path(), out.path())
                .status
                .success()
        );
        fs::write(&paths, "from an earlier stack").unwrap();
        assert!(stack(options, photos.path(), out.path()).status.success());
        assert!(!paths.exists(), "{options:?}");
    }
}

#[test]
fn photos_of_any_size_can_be_stacked() {
    for (width, height) in [
        (1, 1),
        (1, 40),
        (40, 1),
        (2, 40),
        (31, 32),
        (32, 32),
        (33, 65),
    ] {
        for file_type in [FileType::Raw, FileType::Tiff8] {
            let night = MadeUpSequence {
                width,
                height,
                frames: 3,
                // LibRaw refuses smaller files, but the picture in them can have any size.
                camera: Camera {
                    border: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let photos = tempfile::tempdir().unwrap();
            let out = tempfile::tempdir().unwrap();
            night.write(photos.path(), file_type).unwrap();
            let output = stack(&["--draw-paths"], photos.path(), out.path());
            let failed = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{width} × {height}: {failed}");
        }
    }
}
