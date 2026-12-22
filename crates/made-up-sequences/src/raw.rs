//! RAW files, as DNG: what each photosite recorded, in the made-up camera's own colours.

use std::fs;
use std::io;
use std::path::Path;
use std::slice;

use exif::{Context, Field, Rational, SRational, Tag, Value};

use crate::photo::{Photo, field, text, tiff};

/// The camera that takes the RAW files. Other kinds of file don't use it.
#[derive(Clone, Debug)]
pub struct Camera {
    pub maker: &'static str,
    pub model: &'static str,
    pub mosaic: Mosaic,
    /// The value of a photosite without light: one per frame, starting again after the last. 0 means
    /// that the camera cuts off everything below black.
    pub black_levels: Vec<u16>,
    /// The value of a photosite that is fully exposed.
    pub white_level: u16,
    /// How far each frame's own white balance is off, as factors for red, green and blue: one per
    /// frame, starting again after the last. Only the note in the file changes, not the light.
    pub white_balance_errors: Vec<[f64; 3]>,
    /// The noise of every photosite: the sigma of a Gaussian, in values.
    pub noise: f64,
    /// Whether each frame's note says that the camera was turned a quarter anticlockwise, for a
    /// portrait: one per frame, starting again after the last. The file always holds the picture as the
    /// sensor saw it.
    pub portrait: Vec<bool>,
    /// How many rows and columns the camera records beyond each edge of the picture. The file holds
    /// them, with a note on where the picture is. They repeat the light at the edge. An even number,
    /// as in real cameras.
    pub border: u32,
}

/// Which colour each photosite sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mosaic {
    /// Red and green over green and blue.
    Bayer,
    /// Fujifilm's pattern of six by six.
    XTrans,
    /// All three colours everywhere, as in a DNG that some program has already worked on.
    AllColours,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            maker: "Star Line",
            model: "Made-up",
            mosaic: Mosaic::Bayer,
            black_levels: vec![600],
            white_level: 16_383,
            white_balance_errors: vec![[1.0; 3]],
            noise: 0.0,
            portrait: vec![false],
            border: 0,
        }
    }
}

/// From CIE XYZ to the camera's red, green and blue. Real cameras have numbers much like these.
const XYZ_TO_CAMERA: [[f64; 3]; 3] = [
    [0.80, -0.25, -0.08],
    [-0.55, 1.35, 0.22],
    [-0.10, 0.18, 0.70],
];

/// From linear sRGB to CIE XYZ, as the sRGB standard gives it.
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.4124, 0.3576, 0.1805],
    [0.2126, 0.7152, 0.0722],
    [0.0193, 0.1192, 0.9505],
];

fn times(matrix: [[f64; 3]; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * x + row[1] * y + row[2] * z)
}

impl Camera {
    pub(crate) fn write(&self, photo: &Photo, file: &Path) -> io::Result<()> {
        let frame = photo.number as usize;
        let black = self.black_levels[frame % self.black_levels.len()];
        let error = self.white_balance_errors[frame % self.white_balance_errors.len()];

        let see = |light| times(XYZ_TO_CAMERA, times(SRGB_TO_XYZ, light));
        let white = see([1.0; 3]);
        // The most sensitive colour is fully exposed first.
        let strongest = white.into_iter().fold(0.0, f64::max);
        let range = f64::from(self.white_level) - f64::from(black);
        let mut noise = Noise::new(photo.number);
        let (width, height) = (
            photo.width + 2 * self.border,
            photo.height + 2 * self.border,
        );
        let inside = |place: u32, size: u32| place.saturating_sub(self.border).min(size - 1);
        let mut values = Vec::new();
        for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
            let at = inside(y, photo.height) * photo.width + inside(x, photo.width);
            let seen = see(photo.light[at as usize]);
            for &colour in self.mosaic.colours(x, y) {
                let signal = seen[usize::from(colour)] / strongest * range;
                let value = f64::from(black) + signal + self.noise * noise.next();
                let value = value.round().clamp(0.0, f64::from(self.white_level));
                values.extend((value as u16).to_le_bytes());
            }
        }

        let tag = |number, value| field(Tag(Context::Tiff, number), value);
        let neutral = [0, 1, 2].map(|colour| white[colour] / strongest / error[colour]);
        let portrait = self.portrait[frame % self.portrait.len()];
        let turn = if portrait { 8 } else { 1 };
        let samples = self.mosaic.colours(0, 0).len();
        let mut fields = vec![
            field(Tag::ImageWidth, Value::Long(vec![width])),
            field(Tag::ImageLength, Value::Long(vec![height])),
            field(Tag::BitsPerSample, Value::Short(vec![16; samples])),
            field(Tag::Compression, Value::Short(vec![1])),
            field(Tag::Make, text(self.maker.to_owned())),
            field(Tag::Model, text(self.model.to_owned())),
            field(Tag::Orientation, Value::Short(vec![turn])),
            field(Tag::SamplesPerPixel, Value::Short(vec![samples as u16])),
            field(Tag::RowsPerStrip, Value::Long(vec![height])),
            tag(50_706, Value::Byte(vec![1, 4, 0, 0])), // DNGVersion
            tag(50_708, text(format!("{} {}", self.maker, self.model))), // UniqueCameraModel
            tag(50_714, Value::Short(vec![black; samples])), // BlackLevel
            tag(50_717, Value::Short(vec![self.white_level; samples])), // WhiteLevel
            tag(50_719, Value::Long(vec![self.border; 2])), // DefaultCropOrigin
            tag(50_720, Value::Long(vec![photo.width, photo.height])), // DefaultCropSize
            tag(50_721, matrix(XYZ_TO_CAMERA)),         // ColorMatrix1
            tag(50_829, Value::Long(vec![0, 0, height, width])), // ActiveArea
            tag(50_728, fractions(neutral)),            // AsShotNeutral
            tag(50_778, Value::Short(vec![21])),        // CalibrationIlluminant1: daylight, D65
        ];
        fields.extend(self.mosaic.fields());
        fields.extend(photo.details());
        fs::write(file, tiff(&fields, Some(&values))?)
    }
}

const BAYER: [[u8; 2]; 2] = [[0, 1], [1, 2]];

const X_TRANS: [[u8; 6]; 6] = [
    [1, 2, 1, 1, 0, 1],
    [0, 1, 0, 2, 1, 2],
    [1, 2, 1, 1, 0, 1],
    [1, 0, 1, 1, 2, 1],
    [2, 1, 2, 0, 1, 0],
    [1, 0, 1, 1, 2, 1],
];

impl Mosaic {
    /// The colours a photosite sees: 0 is red, 1 green, 2 blue.
    fn colours(self, x: u32, y: u32) -> &'static [u8] {
        let (x, y) = (x as usize, y as usize);
        match self {
            Mosaic::Bayer => slice::from_ref(&BAYER[y % 2][x % 2]),
            Mosaic::XTrans => slice::from_ref(&X_TRANS[y % 6][x % 6]),
            Mosaic::AllColours => &[0, 1, 2],
        }
    }

    /// What the file says about it.
    fn fields(self) -> Vec<Field> {
        let tag = |number, value| field(Tag(Context::Tiff, number), value);
        let kind = |number| field(Tag::PhotometricInterpretation, Value::Short(vec![number]));
        let pattern = |size, colours| {
            vec![
                kind(32_803),
                tag(33_421, Value::Short(vec![size, size])), // CFARepeatPatternDim
                tag(33_422, Value::Byte(colours)),           // CFAPattern
                tag(50_710, Value::Byte(vec![0, 1, 2])),     // CFAPlaneColor
            ]
        };
        match self {
            Mosaic::Bayer => pattern(2, BAYER.concat()),
            Mosaic::XTrans => pattern(6, X_TRANS.concat()),
            Mosaic::AllColours => vec![kind(34_892)],
        }
    }
}

fn matrix(values: [[f64; 3]; 3]) -> Value {
    let fraction = |value: f64| SRational {
        num: (value * 10_000.0).round() as i32,
        denom: 10_000,
    };
    Value::SRational(values.into_iter().flatten().map(fraction).collect())
}

fn fractions(values: [f64; 3]) -> Value {
    let fraction = |value: f64| Rational {
        num: (value * 1_000_000.0).round() as u32,
        denom: 1_000_000,
    };
    Value::Rational(values.map(fraction).to_vec())
}

/// Random numbers that are the same on every computer: Gaussian, with a sigma of 1.
struct Noise(u64);

impl Noise {
    fn new(seed: u32) -> Self {
        Self(u64::from(seed))
    }

    /// Between 0 and 1, never 0 (the SplitMix64 generator).
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        bits ^= bits >> 31;
        ((bits >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    /// The Box-Muller transform.
    fn next(&mut self) -> f64 {
        let (size, turn) = (self.uniform(), self.uniform());
        (-2.0 * size.ln()).sqrt() * (std::f64::consts::TAU * turn).cos()
    }
}
