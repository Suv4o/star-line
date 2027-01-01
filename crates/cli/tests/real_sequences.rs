//! Stacks real sequences, read in place from the folder in `STAR_LINE_TEST_DATA`: one folder per
//! sequence. Without it, these tests have nothing to do and pass.

use std::collections::HashMap;
use std::env;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::thread;

use image::{ImageBuffer, Rgb};
use made_up_sequences::{FileType, MadeUpSequence, Star};

mod command;
#[path = "real_sequences/joins.rs"]
mod joins;
#[path = "real_sequences/lost_light.rs"]
mod lost_light;
mod srgb;
mod tint;

use tint::is_tinted;

type Picture = ImageBuffer<Rgb<u16>, Vec<u16>>;

const RAW: [&str; 2] = [".nef", ".dng"];
const FINISHED: [&str; 4] = [".tif", ".tiff", ".jpg", ".jpeg"];

/// How far a measured value is from a perfect one, and how far it may be.
struct Off {
    what: &'static str,
    by: f64,
    most: f64,
}

impl Off {
    /// A value that isn't a number is too much as well.
    fn is_too_much(&self) -> bool {
        self.by.is_nan() || self.by > self.most
    }
}

impl Display for Off {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Self { what, by, most } = self;
        write!(f, "{what}: {by:.5}, and at most {most:.5} may be")
    }
}

/// Values that pass, but only just. The next change can take them over the limit, so `scripts/check.sh` shows these lines
/// although the test passes.
fn only_just(name: &str, values: &[Off]) -> Vec<String> {
    /// With a smaller part, `scripts/check.sh` would list values in every run, and nobody would read them. With a larger one,
    /// a value could go over its limit without ever having been listed.
    const PART: f64 = 0.9;
    let close = values.iter().filter(|off| off.by > PART * off.most);
    close
        .map(|off| format!("only just: {off}: {name}"))
        .collect()
}

#[test]
fn values_close_to_a_limit_are_said() {
    let off = |by| Off {
        what: "",
        by,
        most: 0.3,
    };
    let said = |by| only_just("a night", &[off(0.1), off(by)]).len();
    assert_eq!([said(0.26), said(0.28), said(0.2986)], [0, 1, 1]);
    let is_too_much = |by| off(by).is_too_much();
    assert_eq!([0.29, 0.31, f64::NAN].map(is_too_much), [false, true, true]);
}

/// The sequences whose frames are of these types, each with its frames in order.
fn sequences(types: &[&str]) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let parent = env::var_os("STAR_LINE_TEST_DATA").filter(|parent| !parent.is_empty());
    let Some(parent) = parent else {
        println!("skipped: STAR_LINE_TEST_DATA isn't set");
        return Vec::new();
    };
    let found: Vec<_> = files(Path::new(&parent))
        .into_iter()
        .filter(|folder| folder.is_dir())
        .map(|folder| {
            let all = files(&folder);
            // Next to RAW files, other photos aren't used.
            let used = if all.iter().any(|file| is_photo(file, &RAW)) {
                &RAW[..]
            } else {
                &FINISHED[..]
            };
            let is_wanted = |file: &PathBuf| used == types && is_photo(file, types);
            (folder, all.into_iter().filter(is_wanted).collect())
        })
        .filter(|(_, frames): &(_, Vec<_>)| !frames.is_empty())
        .collect();
    if found.is_empty() {
        println!("skipped: no {types:?} sequences in {}", parent.display());
    }
    found
}

/// Runs a test on several sequences at once. Each can need 3 GB of memory, so only on three, and one test after
/// the other.
fn for_each_sequence(types: &[&str], test: fn(&Path, &[PathBuf])) {
    static ONE_TEST: Mutex<()> = Mutex::new(());
    // The turn of a test that failed is over too.
    let _turn = ONE_TEST.lock().unwrap_or_else(PoisonError::into_inner);
    let left = Mutex::new(sequences(types).into_iter());
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                loop {
                    let next = left.lock().unwrap().next();
                    let Some((folder, frames)) = next else { break };
                    test(&folder, &frames);
                }
            });
        }
    });
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

fn is_photo(file: &Path, types: &[&str]) -> bool {
    let name = file.file_name().unwrap().to_string_lossy().to_lowercase();
    !name.starts_with('.') && types.iter().any(|end| name.ends_with(end))
}

/// Makes a photo appear in another folder. Windows lets only some users make links, so there it is a copy.
fn link(photo: &Path, place: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(photo.canonicalize().unwrap(), place).unwrap();
    #[cfg(not(unix))]
    fs::copy(photo, place).map(drop).unwrap();
}

fn open(file: &Path) -> Picture {
    image::open(file).unwrap().into_rgb16()
}

/// Stacks a folder and returns the picture and the report.
#[track_caller]
fn stack(folder: &Path) -> (Picture, serde_json::Value) {
    stack_with(&[], folder)
}

#[track_caller]
fn stack_with(options: &[&str], folder: &Path) -> (Picture, serde_json::Value) {
    let (out, report) = results_of(options, folder);
    (open(&out.path().join("stack.tif")), report)
}

/// A project with all photos of a folder, also those that would be left out.
fn with_every_photo(photos: &Path) -> tempfile::NamedTempFile {
    let is_wanted = |file: &PathBuf| is_photo(file, &RAW) || is_photo(file, &FINISHED);
    let files = files(photos).into_iter().filter(is_wanted);
    let names: Vec<_> = files
        .map(|file| file.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    let project = serde_json::json!({ "version": 1, "photos": photos, "bring_back": names });
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(&file, project.to_string()).unwrap();
    file
}

/// The folder with everything that the command wrote, and the report.
#[track_caller]
fn results_of(options: &[&str], folder: &Path) -> (tempfile::TempDir, serde_json::Value) {
    let out = tempfile::tempdir().unwrap();
    let run = Command::new(command::path())
        .args(["stack".as_ref(), folder, "--out".as_ref(), out.path()])
        .args(options)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}: {}",
        folder.display(),
        String::from_utf8_lossy(&run.stderr)
    );
    let report = fs::read_to_string(out.path().join("report.json")).unwrap();
    (out, serde_json::from_str(&report).unwrap())
}

#[test]
fn no_light_is_lost_from_real_sequences() {
    for_each_sequence(&FINISHED, |folder, frames| {
        let name = folder.display();
        let (stack, report) = stack_with(&["--plain"], with_every_photo(folder).path());
        let used = report["frames_used"].as_array().unwrap().len();
        assert_eq!(used, frames.len(), "{name}: frames used");
        println!(
            "tested {name}: {used} frames in {} s",
            report["stacking_seconds"]
        );

        // The first, middle and last frame: nowhere brighter than the stack in all three colours.
        for frame in [0, frames.len() / 2, frames.len() - 1] {
            let frame = &frames[frame];
            let photo = open(frame);
            assert_eq!(photo.dimensions(), stack.dimensions(), "{name}: size");
            let lost = photo
                .pixels()
                .zip(stack.pixels())
                .filter(|(photo, stack)| (0..3).all(|channel| photo[channel] > stack[channel]))
                .count();
            assert_eq!(
                lost,
                0,
                "{}: points missing from the stack",
                frame.display()
            );
        }
    });
}

/// RAW frames take longer, so this uses a few from each sequence, spread over the night.
#[test]
fn no_light_is_lost_from_real_raw_sequences() {
    const FRAMES: usize = 6;
    for_each_sequence(&RAW, |folder, frames| {
        let name = folder.display();
        let some = tempfile::tempdir().unwrap();
        let mut alone = Vec::new();
        let last = FRAMES.min(frames.len()) - 1;
        for place in 0..=last {
            let frame = &frames[place * (frames.len() - 1) / last.max(1)];
            let folder = tempfile::tempdir().unwrap();
            for folder in [&some, &folder] {
                link(frame, &folder.path().join(frame.file_name().unwrap()));
            }
            alone.push((frame, folder));
        }
        let some = with_every_photo(some.path());
        let (whole, report) = stack(some.path());
        println!(
            "tested {name}: {}, {}, on {}",
            report["cameras"], report["white_balance"], report["graphics_card"]
        );
        assert!(
            report["graphics_card_trouble"].is_null(),
            "{name}: {report}"
        );
        if !report["graphics_card"].is_null() {
            // Give or take a few steps of 65,535, except where two frames were equally bright.
            let (on_processor, _) = stack_with(&["--on", "processor"], some.path());
            let far_off = whole
                .pixels()
                .zip(on_processor.pixels())
                .filter(|(card, other)| (0..3).any(|c| card[c].abs_diff(other[c]) > 8))
                .count();
            println!("  the processor differs at {far_off} points");
            assert!(
                far_off * 100_000 <= whole.pixels().len(),
                "{name}: {far_off}"
            );
        }

        let (whole, _) = stack_with(&["--plain"], some.path());
        for (frame, folder) in [&alone[0], &alone[last / 2], &alone[last]] {
            let (photo, _) = stack_with(&["--plain"], folder.path());
            assert_eq!(photo.dimensions(), whole.dimensions(), "{name}: size");
            // On its own a frame has its own white balance, so its colours differ a little. Compare all
            // three: a hot pixel can have a lot of one and less than none of another.
            let light = |value: u16| (f32::from(value) / f32::from(u16::MAX)).powf(2.2);
            let lost = photo
                .pixels()
                .zip(whole.pixels())
                .filter(|(photo, stack)| {
                    (0..3).all(|channel| {
                        let light_in_photo = light(photo[channel]);
                        light_in_photo > 0.02 && light_in_photo > 2.0 * light(stack[channel])
                    })
                })
                .count();
            assert_eq!(
                lost,
                0,
                "{}: points missing from the stack",
                frame.display()
            );
        }
    });
}

/// Evening out the frames must not lose a star, and neither must a wrong skyline. The plain stack has them all, next to
/// everything that isn't one. Between the frames, the trails have to go on without the dark joins of the plain stack.
#[test]
fn no_trail_of_the_plain_stack_is_missing() {
    for types in [&RAW[..], &FINISHED] {
        for_each_sequence(types, |folder, _| {
            let name = folder.display();
            let (out, report) = results_of(&["--draw-skyline"], folder);
            let stack = open(&out.path().join("stack.tif"));
            let (plain, _) = stack_with(&["--plain", "--straighten"], folder);
            if report["sky_model"].is_null() {
                println!(
                    "skipped: the trails of {name}, because no sky model tells them from other lights"
                );
                return;
            }

            let tinted = open(&out.path().join("skyline.tif"));
            let is_foreground = |x, y| is_tinted(stack.get_pixel(x, y).0, tinted.get_pixel(x, y).0);
            let light = lost_light::compare(&plain, &stack, &report["sky_model"], is_foreground);

            println!(
                "compared {name}: {light}, in {} s and {}",
                report["stacking_seconds"], report["night_sky_from"]
            );
            assert_eq!(light.trouble(), None, "{name}");
            let joins = joins::compare(&plain, &stack, &report["sky_model"]);
            println!("  {name}: {joins}");
            assert_eq!(joins.trouble(), None, "{name}");
            // Whole nights have enough stars and steady land for that. What can get in the way over hours hardly shows in drawn
            // nights, and those would have to be very long.
            assert!(
                report["camera_movement"].is_object(),
                "{name}: nobody can tell how the camera moved"
            );
            let name = name.to_string();
            for line in [
                only_just(&name, &light.off()),
                only_just(&name, &joins.off()),
            ]
            .concat()
            {
                println!("{line}");
            }
        });
    }
}

/// The comparison above is only worth something if it notices trails that are gone.
#[test]
fn the_comparison_with_the_plain_stack_notices_lost_trails() {
    let night = MadeUpSequence {
        stars: Star::all_over_the_sky(20_000, 0.05, 1),
        frames: 60,
        ..MadeUpSequence::of_a_whole_sky()
    };
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path(), FileType::Tiff16).unwrap();
    let (plain, report) = stack_with(&["--plain"], photos.path());
    type Part = fn(u32, u32) -> bool;
    let without = |is_gone: Part, is_foreground: Part| {
        let mut stack = plain.clone();
        for (x, y, pixel) in stack.enumerate_pixels_mut() {
            if is_gone(x, y) {
                *pixel = Rgb([6500, 7300, 9800]); // about as dark as the sky
            }
        }
        lost_light::compare(&plain, &stack, &report["sky_model"], is_foreground)
    };

    let nothing = without(|_, _| false, |_, _| false);
    assert_eq!(nothing.trouble(), None, "{nothing}");
    // The foreground may hide a few pieces, as twigs do, but no more.
    let parts: [(&str, bool, Part); 7] = [
        ("some pieces", true, |x, y| {
            (500..540).contains(&x) && (300..340).contains(&y)
        }),
        ("the middle", false, |x, y| {
            (472..728).contains(&x) && (272..528).contains(&y)
        }),
        ("a corner on the left", false, |x, y| x < 400 && y < 300),
        ("a corner on the right", false, |x, y| x >= 800 && y < 300),
        ("the lowest rows", false, |_, y| y >= 672),
        ("half", false, |x, _| x < 600),
        ("almost all", false, |x, _| x < 1000),
    ];
    for (name, may_be_hidden, is_gone) in parts {
        let light = without(is_gone, |_, _| false);
        assert!(light.trouble().is_some(), "without {name}: {light}");
        let light = without(is_gone, |_, _| true);
        let is_fine = light.trouble().is_none();
        assert_eq!(is_fine, may_be_hidden, "behind {name}: {light}");
    }
}

/// The same goes for the joins between the frames.
#[test]
fn the_comparison_with_the_plain_stack_notices_dark_joins() {
    let night = MadeUpSequence {
        stars: Star::all_over_the_sky(3_000, 0.2, 1),
        exposure_seconds: 178.0,
        dead_seconds: 12.0,
        ..MadeUpSequence::of_a_whole_sky()
    };
    let photos = tempfile::tempdir().unwrap();
    night.write(photos.path(), FileType::Tiff16).unwrap();
    let (plain, _) = stack_with(&["--plain"], photos.path());
    let (stack, report) = stack(photos.path());

    let open = joins::compare(&plain, &plain, &report["sky_model"]);
    assert!(open.trouble().is_some(), "open: {open}");
    let closed = joins::compare(&plain, &stack, &report["sky_model"]);
    assert_eq!(closed.trouble(), None, "closed: {closed}");
}

/// Stacks frames from the whole of every sequence, from links with random names. The original names are in the
/// order the frames were taken.
#[test]
fn real_sequences_are_put_in_order_whatever_the_files_are_called() {
    // Unpacking all frames takes minutes, and the order doesn't depend on what is in them.
    const EVERY: usize = 4;
    for types in [&RAW[..], &FINISHED] {
        for_each_sequence(types, |folder, frames| {
            let name = folder.display();
            let last = frames.len() - 1;
            let is_used = |(place, _): &(usize, _)| place % EVERY == 0 || *place == last;
            let frames = frames.iter().enumerate().filter(is_used);
            let frames: Vec<_> = frames.map(|(_, frame)| frame.clone()).collect();
            let renamed = tempfile::tempdir().unwrap();
            let mut originals = HashMap::new();
            for frame in &frames {
                let mut random = DefaultHasher::new();
                frame.hash(&mut random);
                let end = frame.extension().unwrap().to_str().unwrap();
                let new_name = format!("{:016x}.{end}", random.finish());
                link(frame, &renamed.path().join(&new_name));
                originals.insert(new_name, frame.clone());
            }

            let (_, report) = stack(renamed.path());

            // Test shots and stray frames have their place in the order too.
            let line = report["time_line"].as_array().unwrap().iter();
            let line: Vec<_> = line
                .map(|photo| originals[photo["file"].as_str().unwrap()].clone())
                .collect();
            println!("ordered {name}: {} frames, {}", line.len(), report["order"]);
            assert!(line == frames, "{name}: the order is wrong");
            assert_eq!(report["order"]["sure"], true, "{name}");
            if report["order"]["confirmed_by"][0] == "shutter_count" {
                // Between the frames that are used here, the camera took three others.
                let breaks = report["breaks"].as_array().unwrap().len();
                let used = report["frames_used"].as_array().unwrap().len();
                assert!(breaks + 2 >= used, "{name}: missing frames weren't noticed");
            }
        });
    }
}

/// Finds the sky model twice for each sequence, from two stretches of the night that have no frame in common. Both
/// have to fit their own stars, and to be about the same: nobody changed the lens in between.
#[test]
fn real_stars_are_where_the_sky_model_puts_them() {
    const FRAMES: usize = 17;
    for types in [&RAW[..], &FINISHED] {
        for_each_sequence(types, |folder, frames| {
            let name = folder.display();
            if frames.len() < 3 * FRAMES {
                println!("too short for the sky model: {name}");
                return;
            }
            // Later than the dusk that many nights start with, and as far apart as they can be.
            let mut longer_side = 0;
            let some_from = |first: usize, count: usize| {
                let some = tempfile::tempdir().unwrap();
                for frame in &frames[first..first + count] {
                    link(frame, &some.path().join(frame.file_name().unwrap()));
                }
                stack(some.path())
            };
            let models = [frames.len() / 3, frames.len() - FRAMES].map(|first| {
                let (picture, report) = some_from(first, FRAMES);
                longer_side = picture.width().max(picture.height());
                let model = report["sky_model"].clone();
                assert!(model.is_object(), "{name}: there is no sky model");
                if report["camera_movement"].is_null() {
                    // A few dark frames with waves in front may not be enough to tell how the camera moved, but more are.
                    const MORE: usize = 3 * FRAMES;
                    let first = first.min(frames.len() - MORE);
                    let (_, report) = some_from(first, MORE);
                    let is_known = report["camera_movement"].is_object();
                    assert!(
                        is_known,
                        "{name}: nobody can tell how the camera moved after frame {first}"
                    );
                }
                model
            });

            let number = |value: &serde_json::Value| value.as_f64().unwrap();
            let [error, focal_length] =
                [["", "typical_error"], ["lens", "focal_length"]].map(|at| {
                    models.each_ref().map(|model| match at {
                        ["", name] => number(&model[name]),
                        [part, name] => number(&model[part][name]),
                    })
                });
            let poles = models
                .each_ref()
                .map(|model| [0, 1, 2].map(|i| number(&model["north_pole"][i])));
            let cosine: f64 = (0..3).map(|i| poles[0][i] * poles[1][i]).sum();
            let apart = cosine.min(1.0).acos().to_degrees();
            println!(
                "followed {name}: {error:.2?} px off, {} of {focal_length:.0?} px, poles {apart:.2}° apart",
                models[0]["lens"]["projection"]
            );
            // A very long lens also shows how the camera trembles from frame to frame, which nothing can predict.
            let is_very_long = focal_length[0] > 2.0 * f64::from(longer_side);
            let most = if is_very_long { 0.65 } else { 0.5 };
            assert_eq!(
                models[0]["lens"]["projection"], models[1]["lens"]["projection"],
                "{name}"
            );
            let stars_off = |by| Off {
                what: "pixels that stars are off",
                by,
                most,
            };
            let values = [
                stars_off(error[0]),
                stars_off(error[1]),
                Off {
                    what: "difference between the focal lengths",
                    by: (focal_length[0] / focal_length[1] - 1.0).abs(),
                    most: 0.06,
                },
                Off {
                    what: "degrees between the poles",
                    by: apart,
                    most: 1.0,
                },
            ];
            for value in &values {
                assert!(!value.is_too_much(), "{name}: {value}");
            }
            for line in only_just(&name.to_string(), &values) {
                println!("{line}");
            }
        });
    }
}
