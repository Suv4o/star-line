//! RAW files, as DNG: what each photosite recorded, in the made-up camera's own colours.

use std::fs;
use std::io;
use std::path::Path;
use std::slice;

use exif::{Context, Field, Rational, SRational, Tag, Value};

use crate::photo::{Photo, field, text, tiff};
use crate::random::Random;

/// The camera that takes the photos. Only RAW files show more of it than its maker and model.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub maker: &'static str,
    pub model: &'static str,
    pub mosaic: Mosaic,
    /// The value of a photosite without light: one per frame, starting again after the last. 0 means
    /// that the camera cuts off everything below black.
    pub black_levels: Vec<u16>,
    /// By how many values photosites without light really are below that, because no camera knows it exactly.
    pub below_black: f64,
    /// The value of a photosite that is fully exposed.
    pub white_level: u16,
    /// How far each frame's own white balance is off, as factors for red, green and blue: one per
    /// frame, starting again after the last. Only the note in the file changes, not the light.
    pub white_balance_errors: Vec<[f64; 3]>,
    /// The noise of every photosite: the sigma of a Gaussian, in values. Only RAW files can have noise.
    pub noise: f64,
    /// More noise where there is more light: what a fully exposed photosite adds to the square of the sigma.
    /// Light comes in portions, so real cameras can't avoid it.
    pub noise_of_light: f64,
    /// How each frame's note says that the camera was turned: one per frame, starting again after the last.
    /// The file always holds the picture as the sensor saw it.
    pub turned: Vec<Turned>,
    /// How many rows and columns the camera records beyond each edge of the picture. The file holds
    /// them, with a note on where the picture is. They repeat the light at the edge. An even number,
    /// as in real cameras.
    pub border: u32,
}

/// How a camera was turned. Its picture has to be turned the same way to be upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turned {
    No,
    /// A quarter anticlockwise, for a portrait.
    Left,
    /// A quarter clockwise, for a portrait.
    Right,
    UpsideDown,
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
            below_black: 0.0,
            white_level: 16_383,
            white_balance_errors: vec![[1.0; 3]],
            noise: 0.0,
            noise_of_light: 0.0,
            turned: vec![Turned::No],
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
        let mut noise = Random::new(photo.number);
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
                let share = seen[usize::from(colour)] / strongest;
                let sigma =
                    (self.noise.powi(2) + self.noise_of_light * share.clamp(0.0, 1.0)).sqrt();
                let value =
                    f64::from(black) - self.below_black + share * range + sigma * noise.gaussian();
                let value = value.round().clamp(0.0, f64::from(self.white_level));
                values.extend((value as u16).to_le_bytes());
            }
        }

        let tag = |number, value| field(Tag(Context::Tiff, number), value);
        let neutral = [0, 1, 2].map(|colour| white[colour] / strongest / error[colour]);
        let turn = match self.turned[frame % self.turned.len()] {
            Turned::No => 1,
            Turned::UpsideDown => 3,
            Turned::Right => 6,
            Turned::Left => 8,
        };
        let samples = self.mosaic.colours(0, 0).len();
        let mut fields = vec![
            field(Tag::ImageWidth, Value::Long(vec![width])),
            field(Tag::ImageLength, Value::Long(vec![height])),
            field(Tag::BitsPerSample, Value::Short(vec![16; samples])),
            field(Tag::Compression, Value::Short(vec![1])),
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
        fields.extend(photo.details.fields());
        fs::write(file, tiff(&fields, Some(&values), false)?)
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
