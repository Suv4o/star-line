//! What a camera writes into a file next to the picture.

use exif::{Context, Field, Rational, Tag, Value};

use crate::photo::{field, text};

/// What the camera writes into one frame's file, next to the picture. The picture doesn't depend on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// The file's name, without its ending.
    pub name: String,
    pub maker: Option<&'static str>,
    pub model: Option<&'static str>,
    /// What the camera's clock shows when the exposure starts, in seconds after 10 January 2024, 20:00:00.
    pub clock: Option<f64>,
    /// Whether the time has fractions of a second.
    pub sub_seconds: bool,
    /// How far the clock is ahead of UTC, such as "+01:00".
    pub time_zone: Option<&'static str>,
    pub exposure_seconds: Option<f64>,
    pub iso: Option<u32>,
    /// The f-number.
    pub aperture: Option<f64>,
    /// How many photos the camera has taken in its life. This and the file number are in a note like Nikon's.
    pub shutter_count: Option<u32>,
    /// The number of the folder on the memory card, and that of the file in it.
    pub file_number: Option<(u16, u16)>,
    /// The camera's own number. It is in the note if there is one.
    pub serial_number: Option<&'static str>,
    /// Whether Adobe's converter made this DNG. It moves the note to another place.
    pub converted: bool,
    /// Whether the numbers next to a JPEG's picture start with their big end, as in Nikon's own files.
    pub big_end_first: bool,
}

const SERIAL_NUMBER: Tag = Tag(Context::Tiff, 50_735); // CameraSerialNumber
const PRIVATE_DATA: Tag = Tag(Context::Tiff, 50_740); // DNGPrivateData

impl Details {
    pub(crate) fn fields(&self) -> Vec<Field> {
        let mut fields = Vec::new();
        let mut add = |tag, value| fields.push(field(tag, value));
        if let Some(maker) = self.maker {
            add(Tag::Make, text(maker.to_owned()));
        }
        if let Some(model) = self.model {
            add(Tag::Model, text(model.to_owned()));
        }
        if let Some(clock) = self.clock {
            let milliseconds = (clock * 1000.0).round() as i64;
            add(
                Tag::DateTimeOriginal,
                text(date_and_time(milliseconds.div_euclid(1000))),
            );
            if self.sub_seconds {
                let fraction = milliseconds.rem_euclid(1000);
                add(Tag::SubSecTimeOriginal, text(format!("{fraction:03}")));
            }
        }
        if let Some(zone) = self.time_zone {
            add(Tag::OffsetTimeOriginal, text(zone.to_owned()));
        }
        if let Some(seconds) = self.exposure_seconds {
            let fraction = Rational {
                num: (seconds * 1000.0).round() as u32,
                denom: 1000,
            };
            add(Tag::ExposureTime, Value::Rational(vec![fraction]));
        }
        if let Some(iso) = self.iso {
            // The part for it has no room for more. Cameras then write the number a second time.
            const MOST: u32 = 65_535;
            add(
                Tag::PhotographicSensitivity,
                Value::Short(vec![iso.min(MOST) as u16]),
            );
            if iso > MOST {
                add(Tag::RecommendedExposureIndex, Value::Long(vec![iso]));
            }
        }
        if let Some(aperture) = self.aperture {
            let fraction = Rational {
                num: (aperture * 10.0).round() as u32,
                denom: 10,
            };
            add(Tag::FNumber, Value::Rational(vec![fraction]));
        }
        let note = self.note();
        match (note, self.converted) {
            (Some(note), true) => add(PRIVATE_DATA, Value::Byte(adobe(&note))),
            (Some(note), false) => add(Tag::MakerNote, Value::Undefined(note, 0)),
            _ => {}
        }
        if let Some(serial) = self.serial_number {
            if self.converted {
                add(SERIAL_NUMBER, text(serial.to_owned()));
            } else if self.shutter_count.is_none() && self.file_number.is_none() {
                add(Tag::BodySerialNumber, text(serial.to_owned()));
            }
        }
        fields
    }

    /// A note like Nikon's: a small TIFF file of its own, with the bytes of each number the other way round
    /// from the file around it.
    fn note(&self) -> Option<Vec<u8>> {
        const TEXT: u16 = 2;
        const LONG: u16 = 4;
        const UNDEFINED: u16 = 7;
        let turned = |mut bytes: Vec<u8>| {
            if self.big_end_first {
                bytes.reverse();
            }
            bytes
        };
        let short = |number: u16| turned(number.to_be_bytes().to_vec());
        let long = |number: u32| turned(number.to_be_bytes().to_vec());
        let mut entries: Vec<(u16, u16, Vec<u8>)> = Vec::new();
        if self.shutter_count.is_none() && self.file_number.is_none() {
            return None;
        }
        if let Some(serial) = self.serial_number {
            entries.push((0x001D, TEXT, [serial.as_bytes(), b"\0"].concat()));
        }
        if let Some(count) = self.shutter_count {
            entries.push((0x00A7, LONG, long(count)));
        }
        if let Some((folder, file)) = self.file_number {
            let card = 1_u16;
            let numbers = [card, folder, file].map(short).concat();
            entries.push((0x00B8, UNDEFINED, [b"0100", &numbers[..]].concat()));
        }

        let start = if self.big_end_first { "II" } else { "MM" };
        let mut note = [start.as_bytes(), &short(42), &long(8)].concat();
        note.extend(short(entries.len() as u16));
        let mut values_at = 8 + 2 + 12 * entries.len() + 4;
        let mut values = Vec::new();
        for (tag, kind, value) in entries {
            let count = if kind == LONG { 1 } else { value.len() };
            note.extend(short(tag));
            note.extend(short(kind));
            note.extend(long(count as u32));
            if value.len() <= 4 {
                note.extend(&value);
            } else {
                note.extend(long(values_at as u32));
                values_at += value.len();
                values.extend(value);
            }
        }
        note.extend([0; 4]);
        note.extend(values);
        Some([b"Nikon\0\x02\x10\0\0", &note[..]].concat())
    }
}

/// How Adobe's converter keeps a camera's note.
fn adobe(note: &[u8]) -> Vec<u8> {
    let place_before: u32 = 4711; // where it was in the original file. It doesn't matter for Nikon's
    let mut data = b"Adobe\0MakN".to_vec();
    data.extend((note.len() as u32 + 6).to_be_bytes());
    data.extend(b"MM");
    data.extend(place_before.to_be_bytes());
    data.extend(note);
    data
}

/// The date and time as a photo has it, a number of seconds after 10 January 2024, 20:00:00.
fn date_and_time(seconds: i64) -> String {
    let seconds = 20 * 3600 + seconds;
    let mut day = 9 + seconds.div_euclid(86_400); // after 1 January
    let mut year = 2024;
    let is_leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in = |year| if is_leap(year) { 366 } else { 365 };
    while day < 0 {
        year -= 1;
        day += days_in(year);
    }
    while day >= days_in(year) {
        day -= days_in(year);
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for days in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < days {
            break;
        }
        day -= days;
        month += 1;
    }
    let second = seconds.rem_euclid(86_400);
    let (hour, minute) = (second / 3600, second / 60 % 60);
    format!(
        "{year}:{month:02}:{:02} {hour:02}:{minute:02}:{:02}",
        day + 1,
        second % 60
    )
}
