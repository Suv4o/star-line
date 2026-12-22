use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use made_up_sequences::{FileType, MadeUpSequence, Star};

/// Two frames, a quarter of a sidereal day (21,541 s) apart, with one star 40 px right of the pole.
fn quarter_turn() -> MadeUpSequence {
    MadeUpSequence {
        width: 121,
        height: 111,
        pole: (60.0, 50.0),
        stars: vec![Star {
            distance: 40.0,
            angle: 0.0,
            colour: [0.8, 0.8, 0.8],
        }],
        sky: [0.0; 3],
        frames: 2,
        exposure_seconds: 10.0,
        dead_seconds: 21_531.0,
        ..Default::default()
    }
}

fn brightest_point(file: &Path) -> (u32, u32) {
    let picture = image::open(file).unwrap().into_rgb16();
    let (x, y, _) = picture
        .enumerate_pixels()
        .max_by_key(|(_, _, pixel)| pixel[1])
        .unwrap();
    (x, y)
}

#[test]
fn stars_turn_anticlockwise_around_the_pole_once_per_sidereal_day() {
    let folder = tempfile::tempdir().unwrap();

    let files = quarter_turn()
        .write(folder.path(), FileType::Tiff16)
        .unwrap();

    assert_eq!(brightest_point(&files[0]), (100, 50));
    assert_eq!(brightest_point(&files[1]), (60, 10));
}

/// `DateTimeOriginal` and `SubSecTimeOriginal`, as a photo tool shows them.
fn capture_time(file: &Path) -> (String, String) {
    let mut reader = BufReader::new(File::open(file).unwrap());
    let details = exif::Reader::new()
        .read_from_container(&mut reader)
        .unwrap();
    let text = |tag| {
        let field = details.get_field(tag, exif::In::PRIMARY).unwrap();
        field.display_value().to_string().replace('"', "")
    };
    (
        text(exif::Tag::DateTimeOriginal),
        text(exif::Tag::SubSecTimeOriginal),
    )
}

#[test]
fn every_kind_of_file_carries_its_capture_time() {
    let sequence = MadeUpSequence {
        dead_seconds: 21_531.25,
        ..quarter_turn()
    };

    for file_type in [FileType::Tiff8, FileType::Tiff16, FileType::Jpeg] {
        let folder = tempfile::tempdir().unwrap();
        let files = sequence.write(folder.path(), file_type).unwrap();

        let times: Vec<_> = files.iter().map(|file| capture_time(file)).collect();
        assert_eq!(
            times,
            [
                ("2024-01-10 20:00:00".into(), "000".into()),
                ("2024-01-11 01:59:01".into(), "250".into()),
            ],
            "{file_type:?}"
        );
        assert_eq!(brightest_point(&files[0]), (100, 50), "{file_type:?}");
    }
}
