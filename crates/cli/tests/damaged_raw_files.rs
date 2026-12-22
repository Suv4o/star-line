//! Damages RAW files in thousands of ways. The command may stack such a file or refuse it by name, but
//! it may never crash.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Mutex;
use std::thread;

use made_up_sequences::{Camera, FileType, MadeUpSequence, Mosaic};

const FILE: &str = "frame-0001.dng";

/// What was done to a file, and the file after that.
type Damaged = (String, Vec<u8>);

fn stack(photos: &Path, out: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_star-line"));
    command.arg("stack").arg(photos).arg("--out").arg(out);
    command
}

/// Makes macOS and Linux fill memory with a number before a program gets it, apart from its stack. If that
/// changes a result, it was read before anything was written there, and depends on chance.
const FILLED_MEMORY: [(&str, &str); 3] = [
    ("MallocPreScribble", "1"),
    ("MallocScribble", "1"),
    ("MALLOC_PERTURB_", "85"),
];

/// The size of a picture, and its file.
type Stacked = ((u32, u32), Vec<u8>);

/// Runs the command on one file, on the processor. The results are in `out` in that folder.
fn run_alone(file: &[u8], folder: &Path, settings: &[(&str, &str)]) -> Output {
    let photos = folder.join("photos");
    fs::create_dir_all(&photos).unwrap();
    fs::write(photos.join(FILE), file).unwrap();
    stack(&photos, &folder.join("out"))
        .args(["--on", "processor"])
        .env("RAYON_NUM_THREADS", "1") // thousands of runs, and each has very little to do
        .envs(settings.iter().copied())
        .output()
        .unwrap()
}

/// Stacks one damaged file. Returns the picture, nothing if the file was refused by name, or else what went
/// wrong.
fn stack_alone(
    damaged: &[u8],
    folder: &Path,
    settings: &[(&str, &str)],
) -> Result<Option<Stacked>, String> {
    let output = run_alone(damaged, folder, settings);
    let said = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => {
            let picture = folder.join("out/stack.tif");
            let size = image::image_dimensions(&picture).unwrap();
            Ok(Some((size, fs::read(&picture).unwrap())))
        }
        Some(1) if said.contains(FILE) => Ok(None),
        Some(1) => Err(format!("the file isn't named: {said}")),
        _ => Err(format!("{}: {said}", output.status)),
    }
}

/// Stacks damaged files together, on the graphics card if there is one. Returns what went wrong and with
/// which file, if anything did.
fn problem_together(damaged: &[Damaged]) -> Option<String> {
    let folder = tempfile::tempdir().unwrap();
    let (photos, out) = (folder.path().join("photos"), folder.path().join("out"));
    fs::create_dir(&photos).unwrap();
    for (number, (_, file)) in damaged.iter().enumerate() {
        fs::write(photos.join(format!("{number:04}.dng")), file).unwrap();
    }
    let output = stack(&photos, &out).output().unwrap();
    let problem = if output.status.success() {
        // The processor takes over from a card in trouble, so only the report tells.
        let report = fs::read(out.join("report.json")).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
        report["graphics_card_trouble"].as_str()?.to_owned()
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        format!("{}: {said}", output.status)
    };
    let (first, second) = damaged.split_at(damaged.len() / 2);
    let in_a_half = [first, second]
        .into_iter()
        .filter(|half| !half.is_empty() && half.len() < damaged.len())
        .find_map(problem_together);
    in_a_half.or_else(|| {
        let what = match damaged {
            [(what, _)] => what.clone(),
            _ => format!("{} files together, not one alone", damaged.len()),
        };
        Some(format!("{what}: {problem}"))
    })
}

/// A small RAW file with nothing wrong.
fn healthy(mosaic: Mosaic) -> Vec<u8> {
    let photos = tempfile::tempdir().unwrap();
    let night = MadeUpSequence {
        width: 64,
        height: 48,
        frames: 1,
        camera: Camera {
            mosaic,
            ..Default::default()
        },
        ..Default::default()
    };
    night.write(photos.path(), FileType::Raw).unwrap();
    fs::read(photos.path().join(FILE)).unwrap()
}

/// Every byte before the values of the photosites is replaced: what the file says about its size, its
/// colours, its levels and where everything is.
#[test]
fn no_damage_to_the_details_of_a_raw_file_crashes_the_command() {
    let mut damages = Vec::new();
    for (mosaic, bytes_per_point) in [
        (Mosaic::Bayer, 2),
        (Mosaic::XTrans, 2),
        (Mosaic::AllColours, 6),
    ] {
        let healthy = healthy(mosaic);
        let details = healthy.len() - 64 * 48 * bytes_per_point;
        for at in 0..details {
            // Nothing, a little and a lot. 3 is also a fourth colour, where there are only three.
            for value in [0, 3, 255] {
                if healthy[at] != value {
                    let mut damaged = healthy.clone();
                    damaged[at] = value;
                    damages.push((format!("{mosaic:?}, byte {at} is {value}"), damaged));
                }
            }
        }
    }
    let tried = damages.len();
    assert!(tried > 3_000, "only {tried} damaged files");

    let left = Mutex::new(damages);
    let problems = Mutex::new(Vec::new());
    let stacked = Mutex::new(BTreeMap::<_, Vec<Damaged>>::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| {
                let folder = tempfile::tempdir().unwrap();
                loop {
                    let next = left.lock().unwrap().pop();
                    let Some((what, damaged)) = next else { break };
                    let mut result = stack_alone(&damaged, folder.path(), &[]);
                    if cfg!(unix) && result != stack_alone(&damaged, folder.path(), &FILLED_MEMORY)
                    {
                        result = Err("the result depends on chance".to_owned());
                    }
                    match result {
                        Ok(None) => {}
                        Ok(Some((size, _))) => {
                            let mut stacked = stacked.lock().unwrap();
                            stacked.entry(size).or_default().push((what, damaged));
                        }
                        Err(problem) => problems.lock().unwrap().push(format!("{what}: {problem}")),
                    }
                }
            });
        }
    });

    let mut problems = problems.into_inner().unwrap();
    // Starting the graphics card takes far longer than one of these files does, so it gets all of the same
    // size at once.
    let stacked = stacked.into_inner().unwrap();
    problems.extend(
        stacked
            .values()
            .filter_map(|same_size| problem_together(same_size)),
    );
    let some = &problems[..problems.len().min(5)];
    assert!(
        problems.is_empty(),
        "{} of {tried} damaged files, such as:\n{}",
        problems.len(),
        some.join("\n")
    );
}

const CFA_PATTERN: u16 = 33_422;
const CFA_PLANE_COLOR: u16 = 50_710;
const KODAK_PATTERN: u16 = 64_777;
const CALIBRATION_ILLUMINANT: u16 = 50_778;

const BYTE: u16 = 1;
const LONG: u16 = 4;

/// Where the file's first directory starts, and how many entries it has.
fn directory(file: &[u8]) -> (usize, usize) {
    let start = u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize;
    let entries = u16::from_le_bytes([file[start], file[start + 1]]);
    (start, entries.into())
}

/// An entry of a directory: a tag with up to four bytes.
fn entry(tag: u16, kind: u16, count: u32, value: [u8; 4]) -> Vec<u8> {
    let mut entry = [tag.to_le_bytes(), kind.to_le_bytes()].concat();
    entry.extend(count.to_le_bytes());
    entry.extend(value);
    entry
}

/// Puts other entries in the places of those with these tags.
fn replace(file: &mut [u8], changes: &[(u16, Vec<u8>)]) {
    let (start, entries) = directory(file);
    let place = |tag: u16| {
        (0..entries)
            .map(|number| start + 2 + 12 * number)
            .find(|&at| file[at..at + 2] == tag.to_le_bytes())
            .unwrap()
    };
    // All places first, because a new entry can have a tag that is looked for next.
    let places: Vec<_> = changes.iter().map(|(tag, _)| place(*tag)).collect();
    for (at, (_, new)) in places.into_iter().zip(changes) {
        file[at..at + 12].copy_from_slice(new);
    }
}

/// Adds a second directory, for a preview, with one entry about colours.
fn add_preview(file: &mut Vec<u8>, about_colours: Vec<u8>) {
    let (start, entries) = directory(file);
    let next = start + 2 + 12 * entries;
    let end = file.len() as u32;
    file[next..next + 4].copy_from_slice(&end.to_le_bytes());
    file.extend(4_u16.to_le_bytes());
    file.extend(entry(254, LONG, 1, [1, 0, 0, 0])); // NewSubfileType: a preview
    file.extend(entry(256, LONG, 1, [16, 0, 0, 0])); // ImageWidth
    file.extend(entry(257, LONG, 1, [12, 0, 0, 0])); // ImageLength
    file.extend(about_colours);
    file.extend([0; 4]); // no third directory
}

/// For these, LibRaw uses memory that it hasn't written to, so the file must be refused before that matters.
#[test]
fn a_raw_file_with_colours_that_libraw_can_not_look_up_is_always_refused() {
    let pattern = |tag, colours| entry(tag, BYTE, 4, colours);
    let planes = |colours| entry(CFA_PLANE_COLOR, BYTE, 3, colours);
    let bayer = [0, 1, 1, 2];
    let files = [
        (
            "a fourth colour",
            vec![(CFA_PATTERN, pattern(CFA_PATTERN, [0, 1, 1, 3]))],
        ),
        (
            "another colour first, and then the pattern",
            vec![
                (CFA_PATTERN, planes([9, 1, 2, 0])),
                (CFA_PLANE_COLOR, pattern(CFA_PATTERN, bayer)),
            ],
        ),
        (
            "another colour first, and then only Kodak's pattern",
            vec![
                (CFA_PATTERN, entry(0, BYTE, 1, [0; 4])),
                (CFA_PLANE_COLOR, planes([9, 1, 2, 0])),
                (CALIBRATION_ILLUMINANT, pattern(KODAK_PATTERN, bayer)),
            ],
        ),
    ];
    let folder = tempfile::tempdir().unwrap();
    for (what, changes) in files {
        let mut file = healthy(Mosaic::Bayer);
        replace(&mut file, &changes);
        let output = run_alone(&file, folder.path(), &[]);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("damaged"), "{what}: {said}");
    }
}

/// What a file says about colours only matters where LibRaw uses it.
#[test]
fn a_raw_file_is_not_refused_for_colours_that_do_not_matter() {
    let folder = tempfile::tempdir().unwrap();
    let planes = || entry(CFA_PLANE_COLOR, BYTE, 3, [0, 1, 2, 0]);
    let picture = |what: &str, file: &[u8]| match stack_alone(file, folder.path(), &[]) {
        Ok(Some((_, picture))) => picture,
        Ok(None) => panic!("{what} was refused"),
        Err(problem) => panic!("{what}: {problem}"),
    };

    let mut all_colours = healthy(Mosaic::AllColours);
    let expected = picture("a file with all colours", &all_colours);
    replace(&mut all_colours, &[(CALIBRATION_ILLUMINANT, planes())]);
    let what = "a file with all colours that also lists them";
    assert!(picture(what, &all_colours) == expected, "{what}");

    let expected = picture("a file with a pattern", &healthy(Mosaic::Bayer));
    let other_colour = entry(CFA_PATTERN, BYTE, 4, [0, 1, 9, 1]);
    for (what, about_colours) in [
        ("a preview that lists colours", planes()),
        ("a preview with another colour in its pattern", other_colour),
    ] {
        let mut file = healthy(Mosaic::Bayer);
        add_preview(&mut file, about_colours);
        assert!(picture(what, &file) == expected, "{what}");
    }
}
