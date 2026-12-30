//! Runs the real command: photos and settings go in, a picture and a report come out.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Instant, SystemTime};

use image::{DynamicImage, ImageBuffer, Rgb, Rgba, imageops};
use made_up_sequences::{
    Camera, Dusk, FileType, Foreground, Lamp, Lens, MadeUpSequence, Mosaic, Projection,
    Sensitivity, Star, Turned, View, Wall,
};
use serde_json::json;

mod command;
mod srgb;

use srgb::to_light;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

fn star_line() -> Command {
    Command::new(command::path())
}

fn stack(photos: &Path, out: &Path) -> Output {
    stack_with(&[], photos, out)
}

/// Stacks on the graphics card or on the processor, as `on` says.
fn stack_on(on: &str, photos: &Path, out: &Path) -> Output {
    stack_with(&["--on", on], photos, out)
}

fn stack_with(options: &[&str], photos: &Path, out: &Path) -> Output {
    stack_command(options, photos, out).output().unwrap()
}

fn stack_command(options: &[&str], photos: &Path, out: &Path) -> Command {
    let mut command = star_line();
    command.arg("stack").args(options).arg(photos);
    command.arg("--out").arg(out);
    command
}

/// Whether there is a graphics card to test, a slow stand-in made of software included. CI sets
/// `STAR_LINE_NEEDS_GRAPHICS_CARD`, so that there these tests can't be skipped without anyone noticing.
fn has_graphics_card() -> bool {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    save_row(&photos.path().join("1.tif"), [[1, 2, 3]]);
    let output = stack_on("graphics-card", photos.path(), out.path());
    if output.status.success() {
        return true;
    }
    let message = String::from_utf8_lossy(&output.stderr);
    // Any other trouble is a mistake of ours, and skipping would hide it.
    let is_missing = message.contains("none was found") || message.contains("too old or too small");
    assert!(is_missing, "{message}");
    assert!(
        env::var_os("STAR_LINE_NEEDS_GRAPHICS_CARD").is_none(),
        "{message}"
    );
    println!("skipped: {message}");
    false
}

/// Everything there is to stack on, for `--on`.
fn all_hardware() -> Vec<&'static str> {
    let mut hardware = vec!["processor"];
    if has_graphics_card() {
        hardware.push("graphics-card");
    }
    hardware
}

#[track_caller]
fn assert_worked(output: &Output) {
    assert!(
        output.status.success(),
        "the command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[track_caller]
fn picture(out: &Path) -> Picture {
    match image::open(out.join("stack.tif")).unwrap() {
        DynamicImage::ImageRgb16(picture) => picture,
        other => panic!("expected 16 bits per colour, got {:?}", other.color()),
    }
}

/// The linear light at a point, or `None` outside the picture.
fn light(picture: &Picture, (x, y): (f64, f64)) -> Option<[f64; 3]> {
    let (x, y) = (x.round(), y.round());
    let inside = x >= 0.0 && y >= 0.0;
    let pixel = inside.then(|| picture.get_pixel_checked(x as u32, y as u32))??;
    Some(pixel.0.map(to_light))
}

/// How much of a star's light is at a point, if everything there is sky and that star's own colour,
/// give or take `tolerance`.
fn share_of(star: &Star, sky: [f64; 3], light: [f64; 3], tolerance: f64) -> Option<f64> {
    let shares = [0, 1, 2].map(|channel| (light[channel] - sky[channel]) / star.colour[channel]);
    let same = shares
        .iter()
        .all(|share| (share - shares[0]).abs() < tolerance);
    same.then_some(shares[0])
}

/// The light in the middle of each frame's piece of a star's trail, where it is inside the picture.
fn along_the_trail(night: &MadeUpSequence, star: &Star, picture: &Picture) -> Vec<[f64; 3]> {
    (0..night.frames)
        .filter_map(|frame| {
            let middle = night.middle(frame);
            light(picture, night.star_position(star, middle))
        })
        .collect()
}

/// Checks that there is only sky between the trails. They are 7 px apart, so halfway to the next one is
/// far enough from both. Light may be off by `tolerance`.
#[track_caller]
fn assert_only_sky_between_trails(night: &MadeUpSequence, picture: &Picture, tolerance: f64) {
    for star in &night.stars {
        let mut between = star.clone();
        between.distance += 3.5;
        for light in along_the_trail(night, &between, picture) {
            let extra = [0, 1, 2].map(|channel| light[channel] - night.sky[channel]);
            assert!(
                extra.iter().all(|extra| extra.abs() < tolerance),
                "light beside {star:?}: {light:?}"
            );
        }
    }
}

#[test]
fn a_folder_becomes_one_picture_of_every_trail() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = MadeUpSequence::default();
    night.write(photos.path(), FileType::Tiff16).unwrap();

    assert_worked(&stack(photos.path(), out.path()));

    let picture = picture(out.path());
    assert_eq!(picture.dimensions(), (320, 240));
    for star in &night.stars {
        for light in along_the_trail(&night, star, &picture) {
            let share = share_of(star, night.sky, light, 0.001)
                .unwrap_or_else(|| panic!("{star:?} changed colour: {light:?}"));
            assert!(share > 0.25, "{star:?} is missing from a frame: {light:?}");
        }
    }
    assert_only_sky_between_trails(&night, &picture, 0.005);
}

/// Checks that every star of a made-up night has its trail, in its own colour. In a RAW file two of the
/// three colours at each point come from the points around it, so the colour of a small star is only
/// right on average, along its trail.
#[track_caller]
fn assert_every_trail_from_raw(night: &MadeUpSequence, picture: &Picture) {
    // How far a trail's colour may be off, as a share, and how much light may be beside it. Fujifilm's
    // pattern has fewer red and blue photosites, further apart, and is worked out in a simpler way. That costs blue stars
    // a part of their blue. The closer red comes to what it should be, the more that shows here. With more room, closed
    // gaps could tint the trails.
    let (off, beside) = match night.camera.mosaic {
        Mosaic::XTrans => (0.22, 0.12),
        Mosaic::Bayer | Mosaic::AllColours => (0.12, 0.012),
    };
    for star in &night.stars {
        let trail = along_the_trail(night, star, picture);
        if trail.len() < 6 {
            continue; // mostly outside the picture
        }
        for light in &trail {
            // one colour: this only finds out whether the star is there. Its colour is compared below.
            let share = (light[1] - night.sky[1]) / star.colour[1];
            assert!(share > 0.25, "{star:?} is missing from a frame: {light:?}");
        }
        let average = [0, 1, 2].map(|colour| {
            trail.iter().map(|light| light[colour]).sum::<f64>() / trail.len() as f64
        });
        assert!(
            share_of(star, night.sky, average, off).is_some(),
            "{star:?} changed colour: {average:?}"
        );
    }
    assert_only_sky_between_trails(night, picture, beside);
}

/// Draws a night with this camera, stacks its RAW files and checks every trail.
#[track_caller]
fn assert_stacks_from_raw(camera: Camera) -> (serde_json::Value, String) {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        camera,
        ..Default::default()
    };
    night.write(photos.path(), FileType::Raw).unwrap();

    let output = stack(photos.path(), out.path());

    assert_worked(&output);
    let picture = picture(out.path());
    assert_eq!(picture.dimensions(), (320, 240));
    assert_every_trail_from_raw(&night, &picture);
    let said = String::from_utf8(output.stdout).unwrap();
    (report(out.path()), said)
}

#[test]
fn raw_files_become_one_picture_of_every_trail() {
    assert_stacks_from_raw(Camera::default());
}

#[test]
fn one_white_balance_is_used_for_the_whole_sequence() {
    // The camera's automatic white balance wanders, and is right in the middle.
    let errors = vec![[1.0, 1.0, 1.0], [1.4, 1.0, 0.7], [0.8, 1.0, 1.3]];

    let (report, _) = assert_stacks_from_raw(Camera {
        white_balance_errors: errors,
        ..Default::default()
    });

    // Worked out by hand from the made-up camera's colours: how it sees white, turned upside down.
    let used: Vec<f64> = serde_json::from_value(report["white_balance"].clone()).unwrap();
    let by_hand = [2.520, 1.0, 1.259];
    for (used, by_hand) in used.iter().zip(by_hand) {
        assert!((used - by_hand).abs() < 0.01, "{used} instead of {by_hand}");
    }
}

#[test]
fn photos_from_a_turned_camera_are_turned_upright() {
    // Turning the result back must give the picture as the sensor saw it.
    for (turned, size, turn_back) in [
        (
            Turned::Left,
            (240, 320),
            imageops::rotate90 as fn(&Picture) -> Picture,
        ),
        (Turned::Right, (240, 320), imageops::rotate270),
        (Turned::UpsideDown, (320, 240), imageops::rotate180),
    ] {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let night = MadeUpSequence {
            camera: Camera {
                // A camera that looks up at the sky can lose track of which way it is turned.
                turned: vec![turned, Turned::No, turned],
                ..Default::default()
            },
            ..Default::default()
        };
        night.write(photos.path(), FileType::Raw).unwrap();

        assert_worked(&stack(photos.path(), out.path()));

        let upright = picture(out.path());
        assert_eq!(upright.dimensions(), size, "{turned:?}");
        assert_every_trail_from_raw(&night, &turn_back(&upright));
    }
}

#[test]
fn the_black_level_follows_each_frame() {
    assert_stacks_from_raw(Camera {
        black_levels: vec![600, 1024, 0, 150],
        ..Default::default()
    });
}

#[test]
fn the_border_around_the_picture_is_cut_off() {
    assert_stacks_from_raw(Camera {
        border: 12,
        ..Default::default()
    });
}

#[test]
fn fujifilm_sensors_are_read() {
    assert_stacks_from_raw(Camera {
        mosaic: Mosaic::XTrans,
        ..Default::default()
    });
}

#[test]
fn raw_files_with_all_three_colours_everywhere_are_read() {
    assert_stacks_from_raw(Camera {
        mosaic: Mosaic::AllColours,
        ..Default::default()
    });
}

#[test]
fn nikon_cameras_are_marked_as_tested_and_others_are_not() {
    let (report, said) = assert_stacks_from_raw(Camera {
        maker: "NIKON CORPORATION",
        model: "NIKON D800",
        ..Default::default()
    });
    assert_eq!(
        report["cameras"],
        json!([{ "name": "Nikon D800", "tested": true }])
    );
    assert!(said.contains("Nikon D800, tested"), "{said}");

    let (report, said) = assert_stacks_from_raw(Camera {
        maker: "Canon",
        model: "Canon EOS 6D",
        ..Default::default()
    });
    assert_eq!(
        report["cameras"],
        json!([{ "name": "Canon EOS 6D", "tested": false }])
    );
    assert!(said.contains("Canon EOS 6D, not tested yet"), "{said}");

    // A brand that LibRaw doesn't know.
    let (_, said) = assert_stacks_from_raw(Camera::default());
    assert!(said.contains("Star Line Made-up, not tested yet"), "{said}");
}

/// Some cameras cut off everything below black. Noise then only ever adds light in the dark, most of
/// all in red and blue, which white balance strengthens: a dark foreground turns purple.
#[test]
fn dark_foreground_stays_neutral_when_the_camera_cuts_off_at_black() {
    let foreground = Foreground {
        top: 120,
        light: [0.0010; 3],
        rocks: 0.0,
    };
    let foreground_with = |black_level| {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let night = MadeUpSequence {
            width: 640,
            height: 480,
            foreground: Some(foreground),
            frames: 1,
            camera: Camera {
                black_levels: vec![black_level],
                noise: 25.0,
                ..Default::default()
            },
            ..Default::default()
        };
        night.write(photos.path(), FileType::Raw).unwrap();
        assert_worked(&stack(photos.path(), out.path()));
        let picture = picture(out.path());
        let points = (foreground.top + 16..480).flat_map(|y| (0..640).map(move |x| (x, y)));
        let lights: Vec<_> = points
            .map(|(x, y)| light(&picture, (x.into(), y.into())).unwrap())
            .collect();
        [0, 1, 2].map(|colour| {
            lights.iter().map(|light| light[colour]).sum::<f64>() / lights.len() as f64
        })
    };
    // The foreground's own light isn't quite the right answer here: noise below zero can't be saved in
    // the picture, so even a camera that keeps everything shows a little extra. Compare with that camera.
    let (cut_off, whole) = (foreground_with(0), foreground_with(600));

    for (cut_off, whole) in cut_off.iter().zip(whole) {
        assert!((cut_off / whole - 1.0).abs() < 0.1, "{cut_off} for {whole}");
    }
    for colour in [0, 2] {
        let (tint, expected) = (cut_off[colour] / cut_off[1], whole[colour] / whole[1]);
        assert!(tint <= expected, "purple: {cut_off:?} for {whole:?}");
    }
}

/// Saves a photo one pixel high, with 16-bit sRGB values.
fn save_row<const WIDTH: usize>(file: &Path, pixels: [[u16; 3]; WIDTH]) {
    Picture::from_raw(WIDTH as u32, 1, pixels.concat())
        .unwrap()
        .save(file)
        .unwrap();
}

#[test]
fn the_brighter_light_is_kept_whole_and_its_colours_are_never_mixed() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let (red, green) = ([51_400, 0, 0], [0, 30_840, 0]);
    let (dim, bright) = ([12_345, 23_456, 34_567], [12_346, 23_457, 34_568]);
    save_row(&photos.path().join("1.tif"), [red, dim, bright]);
    save_row(&photos.path().join("2.tif"), [green, bright, dim]);

    assert_worked(&stack(photos.path(), out.path()));

    // As light, this green is brighter than this red, although its number is lower.
    let kept: Vec<_> = picture(out.path()).pixels().map(|pixel| pixel.0).collect();
    assert_eq!(kept, [green, bright, bright]);
}

#[track_caller]
fn report(out: &Path) -> serde_json::Value {
    let text = fs::read_to_string(out.join("report.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn the_report_lists_the_frames_used_and_the_time_taken() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        frames: 3,
        ..Default::default()
    };
    night.write(photos.path(), FileType::Jpeg).unwrap();
    let renamed = photos.path().join("frame-0003.JPEG");
    fs::rename(photos.path().join("frame-0003.jpg"), renamed).unwrap();
    fs::write(photos.path().join("notes.txt"), "cold").unwrap();
    fs::create_dir(photos.path().join("edited.jpg")).unwrap();
    // macOS leaves files like this on memory cards.
    fs::write(photos.path().join("._frame-0001.jpg"), "not a photo").unwrap();

    let started = Instant::now();
    assert_worked(&stack(photos.path(), out.path()));
    let whole_run = started.elapsed().as_secs_f64();

    let report = report(out.path());
    assert_eq!(report["version"], 1);
    assert_eq!(
        report["frames_used"],
        json!(["frame-0001.jpg", "frame-0002.jpg", "frame-0003.JPEG"])
    );
    assert_eq!(report["files_ignored"], json!(["notes.txt"]));
    let seconds = report["stacking_seconds"].as_f64().unwrap();
    assert!(seconds > 0.0 && seconds < whole_run, "{seconds} s");
}

#[test]
fn the_report_says_how_long_each_step_took() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    MadeUpSequence::default()
        .write(photos.path(), FileType::Raw)
        .unwrap();

    assert_worked(&stack(photos.path(), out.path()));

    let report = report(out.path());
    let seconds = |step: &str| {
        let seconds = report["step_seconds"][step].as_f64();
        seconds.unwrap_or_else(|| panic!("no {step} in {report}"))
    };
    assert!(seconds("reading_photos") > 0.0, "{report}");
    assert!(seconds("measuring_photos") > 0.0, "{report}");
    // Both go on while other steps run, so what counts for the whole is how long they waited for it. All other steps are
    // added up, so none can be forgotten here.
    let at_the_same_time = ["reading_photos", "measuring_photos"];
    let steps = report["step_seconds"].as_object().unwrap().keys();
    let steps = steps.filter(|step| !at_the_same_time.contains(&step.as_str()));
    let sum: f64 = steps.map(|step| seconds(step)).sum();
    let whole = report["stacking_seconds"].as_f64().unwrap();
    assert!(sum <= whole && sum > 0.9 * whole, "{sum} s of {whole} s");
}

#[test]
fn the_report_says_where_the_work_was_done() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    save_row(&photos.path().join("1.tif"), [[1, 2, 3]]);

    let output = stack_on("processor", photos.path(), out.path());

    assert_worked(&output);
    assert_eq!(report(out.path())["graphics_card"], json!(null));
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("on the processor"), "{said}");

    if has_graphics_card() {
        let output = stack_on("graphics-card", photos.path(), out.path());

        assert_worked(&output);
        let report = report(out.path());
        let name = report["graphics_card"].as_str().unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        assert!(!name.is_empty() && said.contains(name), "{said}");
    }
}

#[test]
fn only_the_raw_files_are_used_when_there_are_other_photos_too() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        frames: 2,
        ..Default::default()
    };
    night.write(photos.path(), FileType::Raw).unwrap();
    // Even if there are more of the others.
    let longer = MadeUpSequence { frames: 5, ..night };
    let others = longer.write(photos.path(), FileType::Jpeg).unwrap();

    let output = stack(photos.path(), out.path());

    assert_worked(&output);
    let report = report(out.path());
    assert_eq!(
        report["frames_used"],
        json!(["frame-0001.dng", "frame-0002.dng"])
    );
    let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
    let others: Vec<_> = others.iter().map(name).collect();
    assert_eq!(report["files_ignored"], json!(others));
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("aren't RAW files: 5"), "{said}");
}

#[test]
fn the_same_project_always_gives_the_same_picture() {
    let home = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let photos = home.path().join("night");
    fs::create_dir(&photos).unwrap();
    MadeUpSequence::default()
        .write(&photos, FileType::Jpeg)
        .unwrap();
    // The path to the photos counts from the project file.
    let project = home.path().join("night.json");
    // Some editors on Windows put these three bytes in front of the text.
    let text = "\u{feff}{ \"version\": 1, \"photos\": \"night\" }";
    fs::write(&project, text).unwrap();

    let stack_with_threads = |threads: &str, input: &Path| {
        let out = out.path().join(threads);
        let output = star_line()
            .env("RAYON_NUM_THREADS", threads)
            .args(["stack".as_ref(), input, "--out".as_ref(), &out])
            .output()
            .unwrap();
        assert_worked(&output);
        fs::read(out.join("stack.tif")).unwrap()
    };

    let first = stack_with_threads("1", &project);
    let second = stack_with_threads("7", &project);
    let from_folder = stack_with_threads("3", &photos);
    assert!(first == second, "two runs of one project differ");
    assert!(first == from_folder, "the folder and the project differ");
}

/// Every file and folder inside a folder, with its content and when it was last changed.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let changed = fs::metadata(&path).unwrap().modified().unwrap();
        if path.is_dir() {
            found.extend(snapshot(&path));
            found.insert(path, (changed, Vec::new()));
        } else {
            let content = fs::read(&path).unwrap();
            found.insert(path, (changed, content));
        }
    }
    found
}

#[track_caller]
fn assert_failed_saying(output: &Output, words: &[&str]) {
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the command should have failed");
    for word in words {
        assert!(message.contains(word), "no \"{word}\" in: {message}");
    }
}

#[test]
fn nothing_is_written_to_the_photo_folder() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    MadeUpSequence::default()
        .write(photos.path(), FileType::Tiff8)
        .unwrap();
    let before = snapshot(photos.path());

    // Started from inside the photo folder, so a file written to the current folder shows up too.
    let output = star_line()
        .current_dir(photos.path())
        .args(["stack".as_ref(), ".".as_ref(), "--out".as_ref(), out.path()])
        .output()
        .unwrap();

    assert_worked(&output);
    assert!(
        before == snapshot(photos.path()),
        "the photo folder changed"
    );
}

#[test]
fn results_are_never_saved_in_the_photo_folder() {
    let home = tempfile::tempdir().unwrap();
    let photos = home.path().join("night");
    fs::create_dir_all(photos.join("edits")).unwrap();
    MadeUpSequence {
        frames: 2,
        ..Default::default()
    }
    .write(&photos, FileType::Tiff8)
    .unwrap();
    let before = snapshot(&photos);

    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut folders = vec![
        photos.clone(),
        photos.join("edits"),
        photos.join("new"),
        photos.join("edits").join("new"),
        photos.join("edits").join(".."),
        home.path()
            .join("night")
            .join("..")
            .join("night")
            .join("new"),
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&photos, home.path().join("link")).unwrap();
        folders.push(home.path().join("link").join("new"));
    }
    for out in folders {
        assert_failed_saying(&stack(&photos, &out), &["photo folder"]);
        assert!(before == snapshot(&photos), "{out:?} was written to");
    }
}

/// Spoils a folder of two good TIFF frames, and checks that the command stops with these words and
/// leaves no results.
#[track_caller]
fn assert_refused(spoil: impl Fn(&Path), words: &[&str]) {
    assert_type_refused(FileType::Tiff16, spoil, words);
}

/// The same for RAW frames.
#[track_caller]
fn assert_raw_refused(spoil: impl Fn(&Path), words: &[&str]) {
    assert_type_refused(FileType::Raw, spoil, words);
}

#[track_caller]
fn assert_type_refused(file_type: FileType, spoil: impl Fn(&Path), words: &[&str]) {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    MadeUpSequence {
        frames: 2,
        ..Default::default()
    }
    .write(photos.path(), file_type)
    .unwrap();
    spoil(photos.path());

    assert_failed_saying(&stack(photos.path(), out.path()), words);
    assert!(snapshot(out.path()).is_empty(), "there are results");
}

#[test]
fn a_folder_without_photos_is_refused() {
    assert_refused(
        |photos| {
            fs::remove_file(photos.join("frame-0001.tif")).unwrap();
            fs::remove_file(photos.join("frame-0002.tif")).unwrap();
            fs::write(photos.join("notes.txt"), "cold").unwrap();
        },
        &["no RAW, TIFF or JPEG photos"],
    );
}

#[test]
fn a_photo_in_place_of_its_folder_is_explained() {
    let folder = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    save_row(&folder.path().join("1.tif"), [[1, 2, 3]]);
    let project = folder.path().join("project.json");
    fs::write(&project, r#"{ "version": 1, "photos": "1.tif" }"#).unwrap();

    let output = stack(&project, out.path());

    assert_failed_saying(
        &output,
        &["1.tif", "is a file", "folder that holds the photos"],
    );
}

#[test]
fn a_damaged_photo_is_named() {
    assert_refused(
        |photos| fs::write(photos.join("frame-0002.tif"), "a letter, not a photo").unwrap(),
        &["frame-0002.tif", "damaged"],
    );
}

#[test]
fn a_photo_that_is_cut_off_is_named() {
    let cut = |photo: &Path| {
        let whole = fs::read(photo).unwrap();
        fs::write(photo, &whole[..whole.len() / 2]).unwrap();
    };
    assert_refused(
        |photos| cut(&photos.join("frame-0002.tif")),
        &["frame-0002.tif", "cut off"],
    );
    assert_refused(
        |photos| {
            let folder = tempfile::tempdir().unwrap();
            let one_frame = MadeUpSequence {
                frames: 1,
                ..Default::default()
            };
            let jpeg = one_frame.write(folder.path(), FileType::Jpeg).unwrap();
            fs::copy(&jpeg[0], photos.join("frame-0003.jpg")).unwrap();
            cut(&photos.join("frame-0003.jpg"));
        },
        &["frame-0003.jpg", "cut off"],
    );
}

/// Changes the bytes of a file.
fn change(file: &Path, change: impl Fn(&mut Vec<u8>)) {
    let mut bytes = fs::read(file).unwrap();
    change(&mut bytes);
    fs::write(file, bytes).unwrap();
}

/// Replaces a row of 32-bit numbers.
fn replace<const LENGTH: usize>(bytes: &mut [u8], old: [i32; LENGTH], new: [i32; LENGTH]) {
    let (old, new) = (old.map(i32::to_le_bytes), new.map(i32::to_le_bytes));
    let (old, new) = (old.as_flattened(), new.as_flattened());
    let at = bytes.windows(old.len()).position(|part| part == old);
    let at = at.unwrap();
    bytes[at..at + old.len()].copy_from_slice(new);
}

/// Changes a number in the details of a TIFF or DNG file.
fn change_detail(file: &Path, number: u16, value: u16) {
    change(file, |bytes| {
        let is_detail = |part: &[u8]| {
            let (found, rest) = part.split_at(2);
            found == number.to_le_bytes() && matches!(rest, [3 | 4, 0, 1, 0, 0, 0])
        };
        let at = bytes.windows(8).position(is_detail).unwrap();
        bytes[at + 8..at + 10].copy_from_slice(&value.to_le_bytes());
    });
}

#[test]
fn a_raw_file_that_cannot_be_read_is_named_with_the_reason() {
    assert_raw_refused(
        |photos| fs::write(photos.join("frame-0002.dng"), "a letter, not a photo").unwrap(),
        &["frame-0002.dng", "isn't a RAW file"],
    );
    assert_raw_refused(
        |photos| fs::write(photos.join("frame-0003.CR3"), "").unwrap(),
        &["frame-0003.CR3", "isn't a RAW file"],
    );
    assert_raw_refused(
        |photos| change_detail(&photos.join("frame-0002.dng"), 259, 52_546), // JPEG XL
        &["frame-0002.dng", "compressed"],
    );
}

#[test]
fn a_damaged_raw_file_is_named_however_it_is_damaged() {
    let assert_damage_is_found = |damage: &dyn Fn(&Path)| {
        assert_raw_refused(
            |photos| damage(&photos.join("frame-0002.dng")),
            &["frame-0002.dng", "damaged"],
        );
    };
    // Copying stopped halfway, or it filled up the rest of the file with zeros.
    assert_damage_is_found(&|file| change(file, |bytes| bytes.truncate(bytes.len() / 2)));
    assert_damage_is_found(&|file| {
        change(file, |bytes| {
            let half = bytes.len() / 2;
            bytes[half..].fill(0);
        });
    });
    // Values that a camera with a white level of 16,383 can't record.
    assert_damage_is_found(&|file| {
        change(file, |bytes| {
            let half = bytes.len() / 2;
            bytes[half..half + 64].fill(0xF0);
        });
    });
    // The picture is said to start at row 200 of 240, and to be 240 rows high from there.
    assert_damage_is_found(&|file| {
        change(file, |bytes| {
            replace(bytes, [0, 0, 240, 320], [200, 0, 440, 320])
        });
    });
    // White is darker than black.
    assert_damage_is_found(&|file| change_detail(file, 50_717, 500));
    // The camera can't tell red from green.
    assert_damage_is_found(&|file| {
        change(file, |bytes| {
            let red = [8_000, 10_000, -2_500, 10_000, -800, 10_000];
            let green = [-5_500, 10_000, 13_500, 10_000, 2_200, 10_000];
            replace(bytes, green, red);
        });
    });
}

#[test]
fn an_impossible_pattern_of_colours_is_refused() {
    // A pattern like Fujifilm's, but with a fourth colour, or without any blue.
    for (blue, instead) in [(2, 3), (2, 1)] {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let night = MadeUpSequence {
            frames: 1,
            camera: Camera {
                mosaic: Mosaic::XTrans,
                ..Default::default()
            },
            ..Default::default()
        };
        let files = night.write(photos.path(), FileType::Raw).unwrap();
        change(&files[0], |bytes| {
            let first_rows = [1, 2, 1, 1, 0, 1, 0, 1, 0, 2, 1, 2];
            let at = bytes.windows(12).position(|part| part == first_rows);
            let at = at.unwrap();
            for colour in &mut bytes[at..at + 36] {
                if *colour == blue {
                    *colour = instead;
                }
            }
        });

        let output = stack(photos.path(), out.path());

        assert_failed_saying(&output, &["frame-0001.dng", "can't be used yet"]);
    }
}

/// macOS lets a program open 256 files at once, and a night can have more frames than that.
#[cfg(unix)]
#[test]
fn a_long_sequence_of_raw_files_needs_few_open_files() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        width: 64,
        height: 48,
        frames: 60,
        ..Default::default()
    };
    night.write(photos.path(), FileType::Raw).unwrap();

    let output = Command::new("sh")
        .args(["-c", "ulimit -n 40 && exec \"$@\"", "sh"])
        .arg(command::path())
        .args([
            "stack".as_ref(),
            photos.path(),
            "--out".as_ref(),
            out.path(),
        ])
        .env("RAYON_NUM_THREADS", "4")
        .output()
        .unwrap();

    assert_worked(&output);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_missing_photo_is_named() {
    assert_refused(
        |photos| {
            std::os::unix::fs::symlink("gone.tif", photos.join("frame-0003.tif")).unwrap();
        },
        &["frame-0003.tif"],
    );
}

#[test]
fn a_photo_of_another_size_is_named_with_both_sizes() {
    assert_refused(
        |photos| save_row(&photos.join("frame-0002.tif"), [[1, 2, 3], [4, 5, 6]]),
        &["frame-0002.tif", "2 × 1", "320 × 240"],
    );
}

#[test]
fn a_photo_with_an_unknown_bit_depth_is_named() {
    assert_refused(
        |photos| {
            image::Rgb32FImage::new(320, 240)
                .save(photos.join("frame-0002.tif"))
                .unwrap();
        },
        &["frame-0002.tif", "8 or 16 bits"],
    );
}

#[test]
fn a_project_this_version_does_not_understand_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let out = home.path().join("out");
    let photos = home.path().join("night");
    fs::create_dir(&photos).unwrap();
    MadeUpSequence::default()
        .write(&photos, FileType::Tiff8)
        .unwrap();
    let project = home.path().join("night.json");

    let cases: [(&str, &[&str]); 5] = [
        (
            r#"{ "version": 2, "photos": "night", "comet": true }"#,
            &["night.json", "newer version of Star Line"],
        ),
        (
            r#"{ "version": 1, "photos": "night", "comet": true }"#,
            &["night.json", "comet"],
        ),
        (
            r#"{ "version": 0, "photos": "night" }"#,
            &["night.json", "version 0"],
        ),
        (r#"{ "photos": "night" }"#, &["night.json", "version"]),
        ("a letter", &["night.json", "isn't a project file"]),
    ];
    for (text, words) in cases {
        fs::write(&project, text).unwrap();
        println!("case: {text}");
        assert_failed_saying(&stack(&project, &out), words);
        assert!(!out.exists());
    }
}

/// Saves a TIFF with 16 bits per colour in a single strip, as some editors do. Everything is black
/// except the last pixel.
fn save_in_one_strip(file: &Path, width: u32, height: u32, last_pixel: [u16; 3]) {
    let (short, long) = (3, 4);
    let size = width * height * 6;
    let entries = [
        (256, long, 1, width),
        (257, long, 1, height),
        (258, short, 3, 122), // where the three bit depths are
        (259, short, 1, 1),   // not compressed
        (262, short, 1, 2),   // red, green, blue
        (273, long, 1, 128),  // where the strip starts
        (277, short, 1, 3),
        (278, long, 1, height),
        (279, long, 1, size),
    ];
    let mut header = b"II*\0\x08\0\0\0\x09\0".to_vec();
    for (tag, kind, count, value) in entries {
        header.extend(u16::to_le_bytes(tag));
        header.extend(u16::to_le_bytes(kind));
        header.extend(u32::to_le_bytes(count));
        header.extend(u32::to_le_bytes(value));
    }
    header.extend([0; 4]);
    header.extend([16, 0, 16, 0, 16, 0]);
    assert_eq!(header.len(), 128);

    let mut file = fs::File::create(file).unwrap();
    file.write_all(&header).unwrap();
    file.seek(SeekFrom::Start(u64::from(128 + size - 6)))
        .unwrap();
    file.write_all(&last_pixel.map(u16::to_le_bytes).concat())
        .unwrap();
}

#[test]
fn a_large_photo_in_one_piece_is_read() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    // 36 megapixels in 217 MB: more than the image library accepts in one piece unless told to.
    save_in_one_strip(&photos.path().join("1.tif"), 7360, 4912, [100, 200, 300]);

    assert_worked(&stack(photos.path(), out.path()));

    let picture = picture(out.path());
    assert_eq!(picture.get_pixel(7359, 4911).0, [100, 200, 300]);
}

#[test]
fn transparent_parts_of_a_photo_add_no_light() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let (clear_white, solid) = ([65_535, 65_535, 65_535, 0], [9_000, 8_000, 7_000, 65_535]);
    let with_edge: ImageBuffer<Rgba<u16>, _> =
        ImageBuffer::from_raw(2, 1, [clear_white, solid].concat()).unwrap();
    with_edge.save(photos.path().join("1.tif")).unwrap();
    save_row(&photos.path().join("2.tif"), [[500, 600, 700]; 2]);

    for on in all_hardware() {
        assert_worked(&stack_on(on, photos.path(), out.path()));

        let kept: Vec<_> = picture(out.path()).pixels().map(|pixel| pixel.0).collect();
        assert_eq!(kept, [[500, 600, 700], [9_000, 8_000, 7_000]], "{on}");
    }
}

/// A results folder can hold links to photos, or into the photo folder.
#[test]
fn a_photo_linked_from_the_results_folder_is_not_overwritten() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let frames = MadeUpSequence::default()
        .write(photos.path(), FileType::Tiff8)
        .unwrap();
    let before = snapshot(photos.path());

    fs::hard_link(&frames[0], out.path().join("stack.tif")).unwrap();
    assert_worked(&stack(photos.path(), out.path()));
    assert!(
        before == snapshot(photos.path()),
        "written through a hard link"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        for result in ["stack.tif", "report.json"] {
            fs::remove_file(out.path().join(result)).unwrap();
        }
        symlink(&frames[0], out.path().join("stack.tif")).unwrap();
        symlink(photos.path().join("new"), out.path().join("report.json")).unwrap();
        assert_worked(&stack(photos.path(), out.path()));
        assert!(before == snapshot(photos.path()), "written through a link");
    }
}

#[cfg(unix)]
#[test]
fn results_are_never_saved_next_to_linked_originals() {
    let home = tempfile::tempdir().unwrap();
    let (originals, photos) = (home.path().join("originals"), home.path().join("night"));
    fs::create_dir(&originals).unwrap();
    fs::create_dir(&photos).unwrap();
    let frames = MadeUpSequence::default()
        .write(&originals, FileType::Tiff8)
        .unwrap();
    for frame in frames {
        let link = photos.join(frame.file_name().unwrap());
        std::os::unix::fs::symlink(frame, link).unwrap();
    }
    let before = snapshot(&originals);

    let output = stack(&photos, &originals.join("results"));

    assert_failed_saying(&output, &["photo folder"]);
    assert!(before == snapshot(&originals));
    assert_worked(&stack(&photos, &home.path().join("results")));
}

/// macOS shows the same folders a second time under `/System/Volumes/Data`.
#[cfg(target_os = "macos")]
#[test]
fn the_photo_folder_is_recognised_by_its_other_name() {
    let photos = tempfile::tempdir().unwrap();
    MadeUpSequence::default()
        .write(photos.path(), FileType::Tiff8)
        .unwrap();
    let real = photos.path().canonicalize().unwrap();
    let other_name = Path::new("/System/Volumes/Data").join(real.strip_prefix("/").unwrap());
    assert!(other_name.is_dir());

    let output = stack(photos.path(), &other_name.join("results"));

    assert_failed_saying(&output, &["photo folder"]);
}

#[test]
fn a_results_folder_in_a_missing_folder_is_explained() {
    let photos = tempfile::tempdir().unwrap();
    MadeUpSequence::default()
        .write(photos.path(), FileType::Tiff8)
        .unwrap();
    let home = tempfile::tempdir().unwrap();

    let output = stack(photos.path(), &home.path().join("missing").join("results"));

    assert_failed_saying(&output, &["missing", "doesn't exist"]);
}

/// The photos of a night with a noisy camera. Only RAW files get the noise, so the others are drawn without any.
fn write_photos(night: &MadeUpSequence, folder: &Path, file_type: FileType) {
    let mut night = night.clone();
    if file_type != FileType::Raw {
        (night.camera.noise, night.camera.noise_of_light) = (0.0, 0.0);
    }
    night.write(folder, file_type).unwrap();
}

/// Stacks a night on the graphics card and on the processor, and checks that nobody could tell the two
/// pictures apart.
#[track_caller]
fn assert_same_picture_everywhere(night: &MadeUpSequence, file_type: FileType) {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    write_photos(night, photos.path(), file_type);
    let [card, processor] = ["graphics-card", "processor"].map(|on| {
        let out = out.path().join(on);
        assert_worked(&stack_on(on, photos.path(), &out));
        picture(&out)
    });
    assert_eq!(card.dimensions(), processor.dimensions());

    // Both round a little differently. That may move a value by a few steps of 65,535, where the eye
    // needs hundreds. Where two frames were equally bright it can also decide which one is kept.
    let differences = |(card, processor): (&Rgb<u16>, &Rgb<u16>)| {
        let difference = [0, 1, 2].map(|colour| card[colour].abs_diff(processor[colour]));
        difference.into_iter().max().unwrap()
    };
    let differences = card.pixels().zip(processor.pixels()).map(differences);
    let far_off = differences.filter(|&difference| difference > 8).count();
    let points = processor.pixels().len();
    assert!(
        far_off * 10_000 <= points,
        "{far_off} of {points} points differ"
    );
}

#[test]
fn the_graphics_card_and_the_processor_give_the_same_picture() {
    if !has_graphics_card() {
        return;
    }
    let camera = Camera {
        noise: 25.0,
        turned: vec![Turned::Left],
        ..Default::default()
    };
    let foreground = Foreground {
        top: 700,
        light: [0.001; 3],
        rocks: 0.0,
    };
    // Tall enough that the graphics card has to work on it piece by piece.
    let night = MadeUpSequence {
        width: 321,
        height: 1203,
        foreground: Some(foreground),
        frames: 5,
        camera: camera.clone(),
        ..Default::default()
    };
    // With a border there are photosites beyond the edge of the picture, and without one there aren't.
    for (mosaic, border, black_levels) in [
        (Mosaic::Bayer, 0, vec![600, 1024]),
        (Mosaic::Bayer, 12, vec![0]),
        (Mosaic::XTrans, 0, vec![600, 1024]),
        (Mosaic::XTrans, 12, vec![600]),
        (Mosaic::AllColours, 12, vec![600, 1024]),
    ] {
        let camera = Camera {
            mosaic,
            border,
            black_levels,
            ..camera.clone()
        };
        let night = MadeUpSequence {
            camera,
            ..night.clone()
        };
        assert_same_picture_everywhere(&night, FileType::Raw);
    }
    assert_same_picture_everywhere(&night, FileType::Tiff16);
    assert_same_picture_everywhere(&night, FileType::Jpeg);
}

/// At dusk only stars count, and after a settings change every frame is multiplied by something else.
#[test]
fn the_graphics_card_and_the_processor_even_out_a_night_the_same_way() {
    if !has_graphics_card() {
        return;
    }
    let sensitivity = |iso, strength| Sensitivity {
        iso: Some(iso),
        aperture: Some(4.0),
        strength,
    };
    let night = MadeUpSequence {
        width: 321,
        height: 1203,
        frames: 30,
        dusk: Some(Dusk {
            light: [0.08, 0.12, 0.2],
            halves_after: 3.0,
        }),
        sensitivity: sensitivity(400, 0.25),
        later_sensitivity: vec![(10, sensitivity(1600, 1.0))],
        camera: Camera {
            noise: 25.0,
            turned: vec![Turned::Left],
            ..Default::default()
        },
        ..Default::default()
    };
    for file_type in [FileType::Raw, FileType::Tiff16] {
        assert_same_picture_everywhere(&night, file_type);
    }
}

/// The foreground is an average of the dark frames only. The first ones were taken with less light, and in some something
/// lit up the land.
#[test]
fn the_graphics_card_and_the_processor_average_the_same_foreground() {
    if !has_graphics_card() {
        return;
    }
    let sensitivity = |iso, strength| Sensitivity {
        iso: Some(iso),
        aperture: Some(4.0),
        strength,
    };
    let lamp = |y, light| Lamp {
        place: (150.0, y),
        light: [light; 3],
    };
    let night = MadeUpSequence {
        width: 321,
        height: 1203,
        exposure_seconds: 58.0,
        foreground: Some(Foreground {
            top: 700,
            light: [0.006, 0.005, 0.004],
            rocks: 60.0,
        }),
        sensitivity: sensitivity(400, 0.25),
        later_sensitivity: vec![(6, sensitivity(1600, 1.0))],
        lit_frames: vec![9, 15],
        lamps: vec![lamp(800.0, 0.6), lamp(1030.0, 0.2)],
        lamps_lit: 11..14,
        camera: Camera {
            noise: 15.0,
            noise_of_light: 90_000.0,
            turned: vec![Turned::Right],
            ..Default::default()
        },
        ..Default::default()
    };
    for file_type in [FileType::Raw, FileType::Tiff16] {
        let photos = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        write_photos(&night, photos.path(), file_type);
        assert_worked(&stack(photos.path(), out.path()));
        assert!(report(out.path())["skyline"].is_object(), "{file_type:?}");

        assert_same_picture_everywhere(&night, file_type);
    }
}

/// Stars go far between two frames, so the graphics card needs light from the pieces above and below each one. Close to the
/// corners, the lens shows no sky.
#[test]
fn the_graphics_card_and_the_processor_close_the_same_gaps() {
    if !has_graphics_card() {
        return;
    }
    let whole_sky = MadeUpSequence::of_a_whole_sky();
    let view = |projection, focal_length, north_pole| View {
        north_pole,
        lens: Lens {
            projection,
            focal_length,
            centre: (303.0, 598.0),
            distortion: [0.0; 2],
        },
    };
    let night = MadeUpSequence {
        width: 600,
        height: 1203,
        frames: 12,
        exposure_seconds: 118.0,
        camera: Camera {
            noise: 15.0,
            noise_of_light: 40_000.0,
            turned: vec![Turned::Right],
            ..Default::default()
        },
        ..whole_sky
    };
    let long = view(Projection::Rectilinear, 3000.0, [0.95, -0.1, 0.25]);
    let wide = view(Projection::Equidistant, 380.0, [0.2, -0.35, 0.9]);
    let branches = |bright: f64| {
        let walls = (20..600).step_by(60).map(|x| Wall {
            columns: x..x + 2,
            rows: 40..1000,
            hole: None,
        });
        let foreground = Foreground {
            top: 1100,
            light: whole_sky.sky.map(|light| bright * light),
            rocks: 0.0,
        };
        (walls.collect(), Some(foreground))
    };
    let no_branches = || (Vec::new(), None);
    for (view, file_type, dead_seconds, (walls, foreground)) in [
        (long.clone(), FileType::Raw, 9.0, no_branches()),
        (wide, FileType::Tiff16, 9.0, no_branches()),
        // In the middle of such wide gaps, neither frame shows a star, and without noise there is nothing at all.
        (long.clone(), FileType::Tiff16, 90.0, no_branches()),
        // The night sky shows the branches there, both dark and lit ones.
        (long.clone(), FileType::Tiff16, 90.0, branches(0.35)),
        (long, FileType::Tiff16, 90.0, branches(2.5)),
    ] {
        let night = MadeUpSequence {
            view: Some(view),
            dead_seconds,
            walls,
            foreground,
            ..night.clone()
        };
        assert_same_picture_everywhere(&night, file_type);
    }
}

/// No graphics card works on a picture this wide, so this is a sure way to get one into trouble.
#[test]
fn the_processor_takes_over_from_a_graphics_card_in_trouble() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let light = |x: u32| [(x % 60_000) as u16, 500, 600];
    let wide = ImageBuffer::from_fn(600_000, 1, |x, _| Rgb(light(x)));
    wide.save(photos.path().join("1.tif")).unwrap();

    assert_worked(&stack(photos.path(), out.path()));

    assert!(picture(out.path()) == wide, "the picture isn't the photo");
    let trouble = &report(out.path())["graphics_card_trouble"];
    if has_graphics_card() {
        let output = stack_on("graphics-card", photos.path(), out.path());
        assert_failed_saying(&output, &["can't use the graphics card"]);
        // A stand-in made of software only works if it is asked for, so there it wasn't in trouble.
        let small = tempfile::tempdir().unwrap();
        save_row(&small.path().join("1.tif"), [[1, 2, 3]]);
        assert_worked(&stack(small.path(), out.path()));
        let is_used = report(out.path())["graphics_card"].is_string();
        assert_eq!(trouble.is_string(), is_used, "{trouble}");
    }
}

/// Runs the command and measures the most memory it had in use, in bytes, the graphics card's included.
#[cfg(target_os = "macos")]
fn most_memory(command: &mut Command) -> (Output, u64) {
    // `ps` leaves out what the graphics card uses.
    let output = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(command.get_program())
        .args(command.get_args())
        .envs(
            command
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    let most = said
        .lines()
        .find_map(|line| line.trim().strip_suffix("peak memory footprint"))
        .unwrap_or_else(|| panic!("no memory in {said}"));
    let most = most.trim().parse().unwrap();
    (output, most)
}

/// Runs the command and measures the most memory it had in use, in bytes. A stand-in for a graphics card
/// uses the same memory. It is asked often while the command runs.
#[cfg(all(unix, not(target_os = "macos")))]
fn most_memory(command: &mut Command) -> (Output, u64) {
    let mut run = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut most = 0;
    while run.try_wait().unwrap().is_none() {
        let asked = Command::new("ps")
            .args(["-o", "rss=", "-p", &run.id().to_string()])
            .output()
            .unwrap();
        let kilobytes = String::from_utf8(asked.stdout).unwrap();
        most = most.max(kilobytes.trim().parse().unwrap_or(0) * 1024);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (run.wait_with_output().unwrap(), most)
}

/// Fills a folder with a photo under each of these names. The files end differently, after the picture, because
/// duplicates are only used once.
#[cfg(unix)]
fn write_often(photo: &Path, folder: &Path, names: impl Iterator<Item = String>) {
    let photo = fs::read(photo).unwrap();
    for name in names {
        fs::write(folder.join(&name), [&photo, name.as_bytes()].concat()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_longer_sequence_needs_no_more_memory() {
    let home = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        width: 2000,
        height: 1500,
        frames: 1,
        ..Default::default()
    };
    let photo = night.write(home.path(), FileType::Jpeg).unwrap();
    let night_of = |frames: usize| {
        let folder = home.path().join(frames.to_string());
        fs::create_dir(&folder).unwrap();
        let names = (0..frames).map(|frame| format!("{frame:03}.jpg"));
        write_often(&photo[0], &folder, names);
        folder
    };
    let (short, long) = (night_of(20), night_of(120));
    // The frames that are only in the longer one take up this much once they are read.
    let more = 100 * 2000 * 1500 * 6;

    for on in all_hardware() {
        let [short, long] = [(&short, 20), (&long, 120)].map(|(photos, frames)| {
            let out = tempfile::tempdir().unwrap();
            let (output, most) = most_memory(&mut stack_command(&["--on", on], photos, out.path()));
            assert_worked(&output);
            let report = report(out.path());
            assert_eq!(report["frames_used"].as_array().unwrap().len(), frames);
            most
        });
        assert!(long < short + more / 10, "{on}: {short} bytes, then {long}");
    }
}

/// How many photos are read at once depends on their size, and the first one may be the odd one out.
#[cfg(unix)]
#[test]
fn a_tiny_first_photo_does_not_make_the_others_need_more_memory() {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let large = home.path().join("large.jpg");
    // 100 megapixels: 300 MB each when they are read, and then 600 MB.
    ImageBuffer::from_pixel(10_000, 10_000, Rgb([20_u8; 3]))
        .save(&large)
        .unwrap();
    save_row(&photos.path().join("0.tif"), [[1, 2, 3]]);
    let names = (1..=8).map(|frame| format!("{frame}.jpg"));
    write_often(&large, photos.path(), names);

    let mut command = stack_command(&["--on", "processor"], photos.path(), out.path());
    let (output, most) = most_memory(command.env("RAYON_NUM_THREADS", "8"));

    assert_failed_saying(&output, &["1.jpg", "10000"]);
    assert!(most < 4_000_000_000, "{most} bytes");
}
