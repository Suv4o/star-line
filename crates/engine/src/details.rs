//! Reads what a camera wrote into a photo next to the picture. Only those few bytes are read, because a RAW
//! file can be 80 MB. They are in the parts of a TIFF file, which most RAW files are and a JPEG contains.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// What a photo says about when it was taken. Anything can be missing, and everything is if the file is
/// damaged or of an unknown kind. Reading its picture then tells what is wrong.
#[derive(Clone, Default)]
pub(crate) struct Details {
    pub time: Option<Time>,
    /// The same for people to read, such as "2026-01-31 22:15:00".
    pub time_shown: Option<String>,
    /// How many seconds the clock is ahead of UTC.
    pub ahead_of_utc: Option<i64>,
    /// How many photos the camera has taken in its life.
    pub shutter_count: Option<u32>,
    /// The number of the folder on the memory card, and that of the file in it. Renaming doesn't change them.
    pub file_number: Option<(u16, u16)>,
    pub exposure_seconds: Option<f64>,
    /// The f-number. Lenses that don't tell the camera leave it out.
    pub aperture: Option<f64>,
    pub iso: Option<f64>,
    pub camera: CameraBody,
}

/// What tells one camera from another. It has no way to be printed or saved, because a serial number leads to
/// its owner.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct CameraBody {
    maker: Option<String>,
    model: Option<String>,
    serial_number: Option<String>,
}

/// What the camera's clock showed when the exposure started.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Time {
    /// Since the start of 1970, in the clock's own time zone.
    pub seconds: i64,
    /// Not every camera gives it.
    pub nanoseconds: Option<u32>,
}

impl CameraBody {
    /// Whether the other one could be the same camera, and says at least as much about itself.
    pub fn could_be(&self, other: &Self) -> bool {
        let agree = |own: &Option<String>, others| own.is_none() || own == others;
        agree(&self.maker, &other.maker)
            && agree(&self.model, &other.model)
            && agree(&self.serial_number, &other.serial_number)
    }
}

impl Time {
    /// Compares two times as exactly as both of them are known.
    pub fn compare(self, other: Self) -> Ordering {
        let seconds = self.seconds.cmp(&other.seconds);
        match (self.nanoseconds, other.nanoseconds) {
            (Some(own), Some(others)) => seconds.then(own.cmp(&others)),
            _ => seconds,
        }
    }

    /// The seconds from another time to this one, as exactly as both are known.
    pub fn seconds_after(self, other: Self) -> f64 {
        let fraction = match (self.nanoseconds, other.nanoseconds) {
            (Some(own), Some(others)) => (f64::from(own) - f64::from(others)) / 1e9,
            _ => 0.0,
        };
        (self.seconds - other.seconds) as f64 + fraction
    }
}

impl Details {
    pub fn read(file: &Path) -> Self {
        Self::find(file).unwrap_or_default()
    }

    fn find(file: &Path) -> Option<Self> {
        let file = &File::open(file).ok()?;
        let (tiff, first) = Tiff::open(file, 0).or_else(|| Tiff::open(file, in_jpeg(file)?))?;
        let mut parts = tiff.parts(first);
        if let Some(more) = parts.number(EXIF) {
            parts.entries.extend(tiff.parts(more).entries);
        }
        let note = nikon_note(&parts);
        let note = note.as_ref();
        let (time, time_shown) = time(&parts).unzip();
        Some(Self {
            time,
            time_shown,
            ahead_of_utc: ahead_of_utc(&parts),
            shutter_count: note
                .and_then(|note| note.number(NIKON_SHUTTER_COUNT))
                // Cameras that don't count write zero or a number no camera reaches.
                .filter(|count| (1..=100_000_000).contains(count)),
            file_number: note.and_then(file_number),
            exposure_seconds: exposure_seconds(&parts),
            aperture: aperture(&parts),
            iso: iso(&parts),
            camera: CameraBody {
                maker: parts.text(MAKER),
                model: parts.text(MODEL),
                serial_number: note
                    .and_then(|note| note.text(NIKON_SERIAL_NUMBER))
                    .or_else(|| parts.text(BODY_SERIAL_NUMBER))
                    .or_else(|| parts.text(CAMERA_SERIAL_NUMBER)),
            },
        })
    }
}

// The numbers of the parts, as the TIFF and Exif standards give them.
const MAKER: u16 = 0x010F;
const MODEL: u16 = 0x0110;
const EXIF: u16 = 0x8769;
const EXPOSURE_TIME: u16 = 0x829A;
const F_NUMBER: u16 = 0x829D;
const ISO: u16 = 0x8827;
const HIGH_ISO: [u16; 2] = [0x8832, 0x8831]; // where cameras write a number that is too large for the usual part
const DATE_TIME_ORIGINAL: u16 = 0x9003;
const OFFSET_TIME_ORIGINAL: u16 = 0x9011;
const SUB_SEC_TIME_ORIGINAL: u16 = 0x9291;
const MAKER_NOTE: u16 = 0x927C;
const BODY_SERIAL_NUMBER: u16 = 0xA431;
const CAMERA_SERIAL_NUMBER: u16 = 0xC62F; // only in DNG files
const DNG_PRIVATE_DATA: u16 = 0xC634;

// The numbers of the parts in Nikon's note, as ExifTool lists them:
// https://exiftool.org/TagNames/Nikon.html
const NIKON_SERIAL_NUMBER: u16 = 0x001D;
const NIKON_SHUTTER_COUNT: u16 = 0x00A7;
const NIKON_FILE_INFO: u16 = 0x00B8;

/// Where the details in a JPEG start.
fn in_jpeg(file: &File) -> Option<u64> {
    const MOST_SEGMENTS: usize = 64; // they are in one of the first
    const DETAILS: u8 = 0xE1;
    const START: &[u8] = b"Exif\0\0";
    let mut at = 2;
    for _ in 0..MOST_SEGMENTS {
        let [0xFF, marker, high, low] = *bytes(file, at, 4)? else {
            return None;
        };
        if marker == DETAILS && bytes(file, at + 4, START.len())? == START {
            return Some(at + 4 + START.len() as u64);
        }
        at += 2 + u64::from(u16::from_be_bytes([high, low]));
    }
    None
}

/// Some bytes of a file, unless it ends before them.
fn bytes(mut file: &File, at: u64, length: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// A TIFF file, or one inside another file. All places in it count from its start.
#[derive(Clone, Copy)]
struct Tiff<'a> {
    file: &'a File,
    start: u64,
    big_end_first: bool,
}

/// Some parts of a TIFF file, by their numbers.
struct Parts<'a> {
    tiff: Tiff<'a>,
    entries: Vec<Entry>,
}

struct Entry {
    number: u16,
    /// What kind of values there are, and how many.
    kind: u16,
    count: u32,
    /// The values if they fit, and otherwise where they are.
    value: [u8; 4],
}

impl<'a> Tiff<'a> {
    /// Also returns where its first parts are listed.
    fn open(file: &'a File, start: u64) -> Option<(Self, u32)> {
        let header = bytes(file, start, 8)?;
        let big_end_first = match header[..4] {
            [b'M', b'M', 0, 42] => true,
            [b'I', b'I', 42, 0] => false,
            _ => return None,
        };
        let tiff = Self {
            file,
            start,
            big_end_first,
        };
        Some((tiff, tiff.long(&header[4..])))
    }

    fn short(self, bytes: &[u8]) -> u16 {
        let bytes = [bytes[0], bytes[1]];
        if self.big_end_first {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        }
    }

    fn long(self, bytes: &[u8]) -> u32 {
        let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if self.big_end_first {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn bytes(self, at: u32, length: usize) -> Option<Vec<u8>> {
        bytes(self.file, self.start + u64::from(at), length)
    }

    /// The parts that are listed at a place. If the list is cut off, there are none.
    fn parts(self, at: u32) -> Parts<'a> {
        const LENGTH: usize = 12; // of each entry
        let list = || {
            let count = self.short(&self.bytes(at, 2)?);
            self.bytes(at.checked_add(2)?, usize::from(count) * LENGTH)
        };
        let entries = list().unwrap_or_default();
        let entries = entries.as_chunks::<LENGTH>().0.iter().map(|entry| Entry {
            number: self.short(entry),
            kind: self.short(&entry[2..]),
            count: self.long(&entry[4..]),
            value: [entry[8], entry[9], entry[10], entry[11]],
        });
        Parts {
            tiff: self,
            entries: entries.collect(),
        }
    }
}

impl Parts<'_> {
    /// A part of one of these kinds, and how many bytes it has.
    fn find(&self, number: u16, kinds: &[u16]) -> Option<(&Entry, usize)> {
        let is_wanted = |entry: &&Entry| entry.number == number && kinds.contains(&entry.kind);
        let entry = self.entries.iter().find(is_wanted)?;
        let each = match entry.kind {
            SHORT => 2,
            LONG => 4,
            FRACTION => 8,
            _ => 1,
        };
        Some((entry, (entry.count as usize).saturating_mul(each)))
    }

    /// The bytes of a part, or as many of them as are wanted.
    fn bytes(&self, number: u16, kinds: &[u16], most: usize) -> Option<Vec<u8>> {
        let (entry, length) = self.find(number, kinds)?;
        if length <= 4 {
            Some(entry.value[..length].to_vec())
        } else {
            let at = self.tiff.long(&entry.value);
            self.tiff.bytes(at, length.min(most))
        }
    }

    /// Where a part is that is too long to be in the list itself.
    fn place(&self, number: u16, kinds: &[u16]) -> Option<u32> {
        let (entry, length) = self.find(number, kinds)?;
        (length > 4).then(|| self.tiff.long(&entry.value))
    }

    /// A single whole number.
    fn number(&self, number: u16) -> Option<u32> {
        if let Some(bytes) = self.bytes(number, &[LONG], 4) {
            return (bytes.len() == 4).then(|| self.tiff.long(&bytes));
        }
        let bytes = self.bytes(number, &[SHORT], 2)?;
        (bytes.len() == 2).then(|| self.tiff.short(&bytes).into())
    }

    /// A line of text, without the spaces around it. `None` if there is nothing in it.
    fn text(&self, number: u16) -> Option<String> {
        const MOST: usize = 100;
        let bytes = self.bytes(number, &[TEXT], MOST)?;
        let bytes = bytes.split(|&byte| byte == 0).next()?;
        let text = String::from_utf8_lossy(bytes).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
}

// The kinds of values.
const BYTE: u16 = 1;
const TEXT: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const FRACTION: u16 = 5;
const UNDEFINED: u16 = 7;

/// The note in which Nikon's cameras keep what the standards have no place for. It is a TIFF file of its own,
/// after ten bytes that say whose it is.
fn nikon_note<'a>(parts: &Parts<'a>) -> Option<Parts<'a>> {
    let Tiff { file, start, .. } = parts.tiff;
    let is_nikon = |at| bytes(file, at, 7).is_some_and(|name| name == b"Nikon\0\x02");
    let place = |number| parts.place(number, &[BYTE, UNDEFINED]);
    let at = match place(MAKER_NOTE).map(|at| start + u64::from(at)) {
        Some(at) if is_nikon(at) => at,
        _ => {
            // Adobe's converter moves it here, and puts 20 bytes in front.
            let at = start + u64::from(place(DNG_PRIVATE_DATA)?);
            let is_note = bytes(file, at, 10)? == b"Adobe\0MakN" && is_nikon(at + 20);
            is_note.then_some(at + 20)?
        }
    };
    let (tiff, first) = Tiff::open(file, at + 10)?;
    Some(tiff.parts(first))
}

fn file_number(note: &Parts) -> Option<(u16, u16)> {
    let info = note.bytes(NIKON_FILE_INFO, &[UNDEFINED], 10)?;
    // After four bytes for its version and two for the memory card.
    let (folder, file) = (info.get(6..8)?, info.get(8..10)?);
    let (folder, file) = (note.tiff.short(folder), note.tiff.short(file));
    // No camera goes further.
    (file <= 9999).then_some((folder, file))
}

/// The capture time, and how to show it.
fn time(parts: &Parts) -> Option<(Time, String)> {
    let text = parts.text(DATE_TIME_ORIGINAL)?;
    let (date, time) = text.split_once(' ')?;
    let numbers = |text: &str| {
        let numbers: Option<Vec<i64>> = text.split(':').map(|number| number.parse().ok()).collect();
        <[i64; 3]>::try_from(numbers?).ok()
    };
    let ([year, month, day], [hour, minute, second]) = (numbers(date)?, numbers(time)?);
    // A camera whose clock was never set may write zeros.
    let is_real = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=60).contains(&second);
    let time = Time {
        seconds: days_since_1970(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second,
        nanoseconds: nanoseconds(parts),
    };
    let shown = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}");
    is_real.then_some((time, shown))
}

/// The camera writes "+01:00" or "-03:30".
fn ahead_of_utc(parts: &Parts) -> Option<i64> {
    let zone = parts.text(OFFSET_TIME_ORIGINAL)?;
    let (sign, time) = zone.split_at_checked(1)?;
    let (hours, minutes) = time.split_once(':')?;
    let (hours, minutes): (u8, u8) = (hours.parse().ok()?, minutes.parse().ok()?);
    let seconds = (i64::from(hours) * 60 + i64::from(minutes)) * 60;
    match sign {
        "+" => Some(seconds),
        "-" => Some(-seconds),
        _ => None,
    }
}

/// The camera writes "25" for 0.25 seconds.
fn nanoseconds(parts: &Parts) -> Option<u32> {
    let digits = parts.text(SUB_SEC_TIME_ORIGINAL)?;
    let is_number = digits.bytes().all(|digit| digit.is_ascii_digit());
    is_number.then(|| format!("{digits:0<9}")[..9].parse().ok())?
}

fn exposure_seconds(parts: &Parts) -> Option<f64> {
    // No exposure takes longer than a day.
    fraction(parts, EXPOSURE_TIME).filter(|seconds| *seconds < 86_400.0)
}

/// A lens that doesn't tell the camera has the number 0, or one that no lens has.
fn aperture(parts: &Parts) -> Option<f64> {
    fraction(parts, F_NUMBER).filter(|number| (0.5..200.0).contains(number))
}

fn iso(parts: &Parts) -> Option<f64> {
    /// The largest number that fits. It means that the real one is somewhere else.
    const TOO_LARGE: u32 = 65_535;
    // Some cameras write two numbers. The first one counts.
    let usual = parts.bytes(ISO, &[SHORT], 2)?;
    let usual = u32::from(parts.tiff.short(usual.get(..2)?));
    let mut high = HIGH_ISO.iter().filter_map(|&part| parts.number(part));
    let iso = if usual == TOO_LARGE {
        high.next().unwrap_or(usual)
    } else {
        usual
    };
    (iso > 0).then(|| iso.into())
}

/// A fraction above 0.
fn fraction(parts: &Parts, number: u16) -> Option<f64> {
    let fraction = parts.bytes(number, &[FRACTION], 8)?;
    let (above, below) = (fraction.get(..4)?, fraction.get(4..8)?);
    let value = f64::from(parts.tiff.long(above)) / f64::from(parts.tiff.long(below));
    (value > 0.0 && value.is_finite()).then_some(value)
}

fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    // Counted from March, a leap day is at the end of its year.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let before_year = 365 * year + year / 4 - year / 100 + year / 400;
    let before_month = (153 * month + 2) / 5;
    before_year + before_month + day - 719_469
}
