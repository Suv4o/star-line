//! Measures the glow of a frame: the light of its empty sky, and of everything else that is wide. It is measured
//! from the photosites, before the frame is developed, so that the graphics card and the processor take away
//! exactly the same.

use libraw::Layout;

use crate::coarse::Coarse;
use crate::photo::{FinishedFrame, Frame};
use crate::raw::{RawFrame, colour_at, times};

/// How many points wide and high the squares are.
const SQUARE: usize = 16;

/// The glow of a frame that has room for a few squares, in linear sRGB light and before the picture is turned
/// upright.
pub(crate) fn measure(frame: &Frame) -> Coarse<3> {
    let squares = match frame {
        Frame::Raw(frame) => of_raw(frame),
        Frame::Finished(frame) => of_finished(frame),
    };
    squares.without_stars()
}

/// The squares that a frame of this size is measured in, still without values.
pub(crate) fn squares((width, height): (usize, usize)) -> Coarse<0> {
    let (across, down) = (width / SQUARE, height / SQUARE);
    Coarse {
        across,
        down,
        size: SQUARE,
        values: vec![[]; across * down],
    }
}

/// The light in one row of squares, before it is divided by how many photosites there are.
struct Row {
    sums: Vec<[f32; 3]>,
    counts: Vec<[f32; 3]>,
}

fn of_raw(frame: &RawFrame) -> Coarse<3> {
    let (across, down) = (frame.crop.width / SQUARE, frame.crop.height / SQUARE);
    let levels = &frame.levels;
    let is_simple = matches!(frame.layout, Layout::Bayer(_)) && 2 % levels.columns == 0;
    let mut values = Vec::with_capacity(across * down);
    for square_down in 0..down {
        let mut found = Row {
            sums: vec![[0.0; 3]; across],
            counts: vec![[0.0; 3]; across],
        };
        let top = frame.crop.top + square_down * SQUARE;
        for row in top..top + SQUARE {
            if is_simple {
                found.add_bayer(frame, row);
            } else {
                found.add_any(frame, row);
            }
        }
        values.extend(found.sums.iter().zip(&found.counts).map(|(sum, count)| {
            let average = std::array::from_fn(|colour| sum[colour] / count[colour].max(1.0));
            times(frame.to_srgb, average)
        }));
    }
    Coarse {
        across,
        down,
        size: SQUARE,
        values,
    }
}

impl Row {
    /// Adds a row of a sensor on which two colours take turns, as on most. All photosites of a colour in the row have
    /// the same level, so their numbers can be added up before they become light, which is much faster.
    fn add_bayer(&mut self, frame: &RawFrame, row: usize) {
        let (left, levels) = (frame.crop.left, &frame.levels);
        let recorded = &frame.values[row * frame.width + left..][..self.sums.len() * SQUARE];
        // For the first photosite of each two, and for the second.
        let sides: [_; 2] = std::array::from_fn(|side| {
            let column = left + side;
            let level = row % levels.rows * levels.columns + column % levels.columns;
            let [black, strength] = levels.black_and_strength[level];
            let brightest = (black + 1.0 / strength).min(f32::from(u16::MAX)) as u16;
            let colour = colour_at(frame.layout, row, column);
            (colour, black, strength, brightest)
        });
        let brightest = sides.map(|(.., brightest)| brightest);
        for (square, recorded) in recorded.as_chunks::<SQUARE>().0.iter().enumerate() {
            let (mut sums, mut zeros) = ([0_u32; 2], [0_u32; 2]);
            for pair in recorded.as_chunks::<2>().0 {
                for side in 0..2 {
                    sums[side] += u32::from(pair[side].min(brightest[side]));
                    zeros[side] += u32::from(pair[side] == 0);
                }
            }
            for (side, (colour, black, strength, _)) in sides.into_iter().enumerate() {
                const COUNT: f32 = (SQUARE / 2) as f32;
                let mut light = (sums[side] as f32 - COUNT * black) * strength;
                if let Some(cut_off) = frame.cut_off.as_ref().filter(|_| zeros[side] > 0) {
                    let column = left + square * SQUARE + SQUARE / 2 + side;
                    light += zeros[side] as f32 * cut_off.light_of_zero(row, column);
                }
                self.sums[square][colour] += light;
                self.counts[square][colour] += COUNT;
            }
        }
    }

    /// Adds a row of any sensor. The cut-off at black is only undone for those above.
    fn add_any(&mut self, frame: &RawFrame, row: usize) {
        let has_all_colours = matches!(frame.layout, Layout::AllColours);
        let colours = if has_all_colours { 3 } else { 1 };
        let per_row = frame.width * frame.values_per_point;
        let recorded = &frame.values[row * per_row..][..per_row];
        let mut light = vec![0.0; frame.width * colours];
        (frame.levels).light_in_row(row, recorded, frame.values_per_point, &mut light);
        // Every pattern starts again after 6 columns.
        let pattern: [usize; 6] = std::array::from_fn(|column| match frame.layout {
            Layout::AllColours => column % 3,
            layout => colour_at(layout, row, frame.crop.left + column),
        });
        let light = light[frame.crop.left * colours..].chunks_exact(SQUARE * colours);
        for (square, light) in light.take(self.sums.len()).enumerate() {
            for (place, light) in light.iter().enumerate() {
                let colour = pattern[(square * SQUARE * colours + place) % 6];
                self.sums[square][colour] += light;
                self.counts[square][colour] += 1.0;
            }
        }
    }
}

fn of_finished(frame: &FinishedFrame) -> Coarse<3> {
    let (across, down) = (frame.width / SQUARE, frame.height / SQUARE);
    let average = |place: usize| {
        let (left, top) = (place % across * SQUARE, place / across * SQUARE);
        let mut sum = [0.0_f32; 3];
        for y in top..top + SQUARE {
            for x in left..left + SQUARE {
                let light = frame.light(x, y);
                (0..3).for_each(|colour| sum[colour] += light[colour]);
            }
        }
        sum.map(|sum| sum / (SQUARE * SQUARE) as f32)
    };
    Coarse {
        across,
        down,
        size: SQUARE,
        values: (0..across * down).map(average).collect(),
    }
}
