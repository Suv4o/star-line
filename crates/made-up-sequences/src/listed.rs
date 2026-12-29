//! Nights that are written down as a list, so that nobody has to write a program to draw one.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::{Details, FileType, MadeUpSequence, Sensitivity};

/// The dead time between two photos, if the list doesn't say more.
const DEAD_SECONDS: f64 = 2.0;

/// A night from a list. The first line of a list names its columns, and each further line stands for some photos in a
/// row that were taken alike:
///
/// ```csv
/// # Three test shots, and then the night. Two of its photos are missing.
/// count, pause, exposure, aperture, iso, missing
/// 3, 0, 10, 2.8, 6400, 0
/// 20, 260, 58, 2.8, 1600, 0
/// 40, 0, 58, 2.8, 1600, 2
/// ```
///
/// Only `exposure` has to be there. The columns can have any order:
///
/// - `count`: how many photos, 1 if it is missing.
/// - `pause`: how many seconds the camera paused before the first of them, on top of the usual dead time of 2.
/// - `exposure`: for how many seconds each is exposed. The camera writes it down to a thousandth of a second.
/// - `aperture` and `iso`: without a number, the camera didn't write them down.
/// - `missing`: how many more photos were taken like these before the first of them, and aren't in the folder. If there
///   is such a column, the camera also writes how many photos it has taken in its life, as Nikon's do. Only then a
///   missing photo can be told from a pause.
/// - `clock`: how many seconds somebody set the camera's clock ahead before the first of them, or back if it is less
///   than 0.
/// - `duplicates`: how often the last of them is in the folder once more, under another name.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedNight {
    rows: Vec<Row>,
    counts_photos: bool,
}

/// Some photos in a row that were taken alike.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    count: u32,
    pause: f64,
    exposure: f64,
    aperture: Option<f64>,
    iso: Option<u32>,
    missing: u32,
    clock: f64,
    duplicates: u32,
}

impl Row {
    fn sensitivity(&self, normal: &Row) -> Sensitivity {
        // A setting that the camera didn't write down is the same as in the rest of the night.
        let iso = |row: &Row| row.iso.or(normal.iso).map_or(1.0, f64::from);
        let aperture = |row: &Row| row.aperture.or(normal.aperture).unwrap_or(1.0);
        let light = |row: &Row| row.exposure * iso(row) / aperture(row).powi(2);
        Sensitivity {
            iso: self.iso,
            aperture: self.aperture,
            strength: light(self) / light(normal),
        }
    }
}

impl ListedNight {
    /// Reads a list. If something in it can't be understood, the error says what.
    pub fn read(list: &str) -> Result<Self, String> {
        let lines = list.lines().map(str::trim).enumerate();
        let mut lines = lines.filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
        let cells = |line: &str| -> Vec<String> {
            line.split(',').map(|cell| cell.trim().to_owned()).collect()
        };
        let (_, first) = lines.next().ok_or("the list is empty")?;
        let columns = cells(first);
        const KNOWN: [&str; 8] = [
            "count",
            "pause",
            "exposure",
            "aperture",
            "iso",
            "missing",
            "clock",
            "duplicates",
        ];
        for (place, column) in columns.iter().enumerate() {
            if columns[..place].contains(column) {
                return Err(format!("the column {column} is there twice"));
            }
            if !KNOWN.contains(&column.as_str()) {
                let known = KNOWN.join(", ");
                return Err(format!(
                    "there is no column called {column:?}, only {known}"
                ));
            }
        }
        let rows = lines.map(|(number, line)| {
            let read = Cells {
                columns: &columns,
                cells: cells(line),
            };
            read.row()
                .map_err(|trouble| format!("line {}: {trouble}", number + 1))
        });
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        if rows.is_empty() {
            return Err("the list has no photos".to_owned());
        }
        Ok(Self {
            rows,
            counts_photos: columns.iter().any(|column| column == "missing"),
        })
    }

    /// Draws the photos and writes them to `folder`. How the sky and the land look comes from `look`, and everything
    /// about time and settings from the list. Returns the files in the order they were taken, without the duplicates.
    pub fn write(
        &self,
        folder: &Path,
        look: MadeUpSequence,
        file_type: FileType,
    ) -> io::Result<Vec<PathBuf>> {
        let normal = self.rows.iter().rev().max_by_key(|row| row.count);
        let normal = normal.expect("a list has at least one line");
        // For each photo: its number in the camera, and how far the clock was set ahead by then.
        let mut photos = Vec::new();
        let (mut taken, mut ahead) = (0, 0.0);
        let mut night = MadeUpSequence {
            exposure_seconds: self.rows[0].exposure,
            later_exposures: Vec::new(),
            sensitivity: self.rows[0].sensitivity(normal),
            later_sensitivity: Vec::new(),
            dead_seconds: DEAD_SECONDS,
            pauses: Vec::new(),
            ..look
        };
        let mut duplicates = Vec::new();
        for row in &self.rows {
            let first = photos.len() as u32;
            let missing = f64::from(row.missing) * (row.exposure + DEAD_SECONDS);
            night.pauses.push((first, row.pause + missing));
            night.later_exposures.push((first, row.exposure));
            night
                .later_sensitivity
                .push((first, row.sensitivity(normal)));
            taken += row.missing;
            ahead += row.clock;
            for _ in 0..row.count {
                taken += 1;
                photos.push((taken, ahead));
            }
            let again = (1..=row.duplicates).map(|number| (photos.len() - 1, number));
            duplicates.extend(again);
        }
        night.frames = photos.len() as u32;

        let files = night.write_with(folder, file_type, |frame, details: &mut Details| {
            let (number, ahead) = photos[frame as usize];
            details.name = format!("DSC_{number:04}");
            details.clock = details.clock.map(|clock| clock + ahead);
            details.shutter_count = self.counts_photos.then_some(20_000 + number);
        })?;
        for (photo, number) in duplicates {
            let original = &files[photo];
            let name = original.file_stem().expect("it has a name").display();
            let duplicate = format!("{name}-{number}.{}", file_type.extension());
            fs::copy(original, folder.join(duplicate))?;
        }
        Ok(files)
    }
}

/// One line of a list.
struct Cells<'a> {
    columns: &'a [String],
    cells: Vec<String>,
}

impl Cells<'_> {
    fn row(&self) -> Result<Row, String> {
        if self.cells.len() > self.columns.len() {
            return Err("it has more numbers than the list has columns".to_owned());
        }
        let row = Row {
            count: self.number("count")?.unwrap_or(1),
            pause: self.number("pause")?.unwrap_or(0.0),
            exposure: self.number("exposure")?.ok_or("it has no exposure")?,
            aperture: self.number("aperture")?,
            iso: self.number("iso")?,
            missing: self.number("missing")?.unwrap_or(0),
            clock: self.number("clock")?.unwrap_or(0.0),
            duplicates: self.number("duplicates")?.unwrap_or(0),
        };
        if row.count == 0 {
            return Err("it needs at least one photo".to_owned());
        }
        // The camera would write down 0, and that says that it doesn't know.
        if row.exposure < 0.001 {
            return Err("the exposure has to be at least 0.001 seconds".to_owned());
        }
        if row.aperture.is_some_and(|aperture| aperture <= 0.0) || row.iso == Some(0) {
            return Err("the aperture and the ISO have to be more than 0, or empty".to_owned());
        }
        Ok(row)
    }

    /// What is in a column, or `None` if nothing is.
    fn number<T: std::str::FromStr>(&self, column: &str) -> Result<Option<T>, String> {
        let place = self.columns.iter().position(|name| name == column);
        let cell = place.and_then(|place| self.cells.get(place));
        cell.filter(|cell| !cell.is_empty())
            .map(|cell| {
                // Rust also reads "inf" and "nan" as numbers.
                let number = cell.parse().ok();
                let number = number.filter(|_| !cell.contains(char::is_alphabetic));
                number.ok_or_else(|| format!("{cell:?} isn't a number for {column}"))
            })
            .transpose()
    }
}
