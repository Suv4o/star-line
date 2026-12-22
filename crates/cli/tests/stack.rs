//! Runs the real command: photos and settings go in, a picture and a report come out.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Instant, SystemTime};

use image::{DynamicImage, ImageBuffer, Rgb, Rgba};
use made_up_sequences::{FileType, MadeUpSequence, Star};
use serde_json::json;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

fn star_line() -> Command {
    Command::new(env!("CARGO_BIN_EXE_star-line"))
}

fn stack(photos: &Path, out: &Path) -> Output {
    star_line()
        .arg("stack")
        .arg(photos)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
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
    Some(pixel.0.map(|value| {
        let value = f64::from(value) / 65_535.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }))
}

/// How much of a star's light is at a point, if everything there is sky and that star's own colour.
fn share_of(star: &Star, sky: [f64; 3], light: [f64; 3]) -> Option<f64> {
    let shares = [0, 1, 2].map(|channel| (light[channel] - sky[channel]) / star.colour[channel]);
    let same = shares.iter().all(|share| (share - shares[0]).abs() < 0.001);
    same.then_some(shares[0])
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
        // Trails are 7 px apart, so halfway to the next one there is only sky.
        let mut between = star.clone();
        between.distance += 3.5;
        for frame in 0..night.frames {
            let middle = night.capture_time(frame) + night.exposure_seconds / 2.0;
            if let Some(light) = light(&picture, night.star_position(star, middle)) {
                let share = share_of(star, night.sky, light).unwrap_or_else(|| {
                    panic!("{star:?} changed colour in frame {frame}: {light:?}")
                });
                assert!(share > 0.25, "{star:?} is missing from frame {frame}");
            }
            if let Some(light) = light(&picture, night.star_position(&between, middle)) {
                let extra = light[1] - night.sky[1];
                assert!(
                    extra.abs() < 0.005,
                    "light beside {star:?} in frame {frame}"
                );
            }
        }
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

/// Spoils a folder of two good frames, and checks that the command stops with these words and leaves
/// no results.
#[track_caller]
fn assert_refused(spoil: impl Fn(&Path), words: &[&str]) {
    let photos = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    MadeUpSequence {
        frames: 2,
        ..Default::default()
    }
    .write(photos.path(), FileType::Tiff16)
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
        &["no TIFF or JPEG photos"],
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

    assert_worked(&stack(photos.path(), out.path()));

    let kept: Vec<_> = picture(out.path()).pixels().map(|pixel| pixel.0).collect();
    assert_eq!(kept, [[500, 600, 700], [9_000, 8_000, 7_000]]);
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
