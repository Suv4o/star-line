//! A small copy of each frame that only shows its relief: how much brighter or darker each place is than what is around
//! it. However bright a frame is, the land has the same relief in it, so it tells how far the camera moved.

use crate::glow::light_in_squares;
use crate::photo::Frame;
use crate::processor::brightness;

/// The relief of a frame, before its picture is turned upright. It takes little memory, because a night has hundreds.
pub(crate) struct Relief {
    pub across: usize,
    pub down: usize,
    /// How many points wide and high a cell is.
    pub points: usize,
    /// Row by row from the top left. 127 is much brighter than what is around it, and -127 much darker.
    values: Vec<i8>,
}

/// The longer side of a relief has at least this many cells if the photo is large enough. With fewer, a movement of half a
/// pixel would drown in noise, and with more, a long night would need much more memory.
const CELLS: usize = 800;

/// The relief that is written down as half of the most there is. Without a limit, only the strongest edges would count.
const HALF: f32 = 0.25;

/// How strong the relief is that is written down as this number: about 0.1 if a place is a tenth brighter than around it.
pub(crate) fn unlimited(value: f32) -> f32 {
    let part = value / 127.0;
    HALF * part / (1.0 - part.abs()).max(0.01)
}

impl Relief {
    pub fn of(frame: &Frame) -> Self {
        let (width, height) = frame.size();
        // Always an even number, because of the pattern of colours on most sensors.
        let points = 2 * (width.max(height) / (2 * CELLS)).clamp(1, 4);
        let squares = match points {
            2 => light_in_squares::<2>(frame),
            4 => light_in_squares::<4>(frame),
            6 => light_in_squares::<6>(frame),
            _ => light_in_squares::<8>(frame),
        };
        let (across, down) = (squares.across, squares.down);
        let light = squares.values.iter().map(|light| brightness(*light));
        let light = without_hot_pixels(&light.collect::<Vec<_>>(), across);
        Self {
            across,
            down,
            points,
            values: relief(&light, across),
        }
    }

    pub fn values(&self) -> &[i8] {
        &self.values
    }

    /// The relief at a place between the cells, or at the edge if it is outside.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let between = |at: f32, cells: usize| {
            let at = at.clamp(0.0, (cells - 1) as f32);
            let first = (at as usize).min(cells - 2);
            (first, at - first as f32)
        };
        let ((left, right), (top, down)) = (between(x, self.across), between(y, self.down));
        let row = |row: usize| {
            let at = row * self.across + left;
            let [a, b] = [self.values[at], self.values[at + 1]].map(f32::from);
            a + (b - a) * right
        };
        let (above, below) = (row(top), row(top + 1));
        above + (below - above) * down
    }
}

/// Makes each cell that is brighter than the third brightest of those around it as bright as they usually are. On dark land,
/// hot pixels would be the strongest relief, and they stay where they are when the camera moves. Often, two of them are next
/// to each other.
fn without_hot_pixels(light: &[f32], across: usize) -> Vec<f32> {
    let down = light.len() / across;
    let calm = |(cell, &here): (usize, &f32)| {
        let (x, y) = (cell % across, cell / across);
        let mut around = [0.0; 8];
        let mut count = 0;
        for row in y.saturating_sub(1)..(y + 2).min(down) {
            for column in x.saturating_sub(1)..(x + 2).min(across) {
                if (column, row) != (x, y) {
                    around[count] = light[row * across + column];
                    count += 1;
                }
            }
        }
        // Most cells are found to be calm without sorting.
        let brighter = around[..count].iter().filter(|&&light| light >= here);
        if brighter.count() >= 3 {
            return here;
        }
        let (_, usual, _) = around[..count].select_nth_unstable_by(count / 2, f32::total_cmp);
        *usual
    };
    light.iter().enumerate().map(calm).collect()
}

/// How far noise takes the black parts of a picture below black: there, it makes the light negative as often as not. If hardly
/// anything is black, it's nothing.
fn noise_below_black(light: &[f32]) -> f32 {
    /// One in so many cells is darker than that. Single points that light up in one colour can seem to be far below black,
    /// and they would change it from frame to frame.
    const DARKEST: usize = 100;
    let mut light = light.to_vec();
    let place = light.len() / DARKEST;
    let (_, darkest, _) = light.select_nth_unstable_by(place, f32::total_cmp);
    (-*darkest).max(0.0)
}

/// How much brighter or darker than around it each place is.
fn relief(light: &[f32], across: usize) -> Vec<i8> {
    /// The sigmas of two Gaussians, in cells. Whatever is smaller than the first is mostly noise, and what is larger than
    /// the second is glow.
    const FINE: f32 = 1.0;
    const WIDE: f32 = 4.0;
    /// So little light, of 1, is as good as black. It keeps noise in black places from looking like strong relief.
    const BLACK: f32 = 2.5e-4;
    /// And so many times as much as noise takes the black parts below black. With more, small changes of the noise from frame to
    /// frame would look like changes of the light.
    const NOISE: f32 = 4.0;

    // With the logarithm, a skyline looks the same however bright the sky is, only stronger. Otherwise it would seem to move
    // while the dusk fades.
    let black = BLACK + NOISE * noise_below_black(light);
    let light: Vec<_> = (light.iter())
        .map(|light| (light.max(0.0) + black).ln())
        .collect();
    let [fine, wide] = [FINE, WIDE].map(|sigma| smooth(&light, across, sigma));
    (fine.iter().zip(&wide))
        .map(|(fine, wide)| {
            let relief = fine - wide;
            (127.0 * relief / (relief.abs() + HALF)).round() as i8
        })
        .collect()
}

/// Blurs a picture. Beyond its edge, it goes on as at the edge.
fn smooth(light: &[f32], across: usize, sigma: f32) -> Vec<f32> {
    let reach = (3.0 * sigma).ceil() as usize;
    let weights: Vec<_> = (0..=2 * reach)
        .map(|place| (-0.5 * ((place as f32 - reach as f32) / sigma).powi(2)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    let weights: Vec<_> = weights.iter().map(|weight| weight / sum).collect();
    let down = light.len() / across;
    let mut along = vec![0.0; light.len()];
    let mut padded = vec![0.0; across + 2 * reach];
    for (row, blurred) in light
        .chunks_exact(across)
        .zip(along.chunks_exact_mut(across))
    {
        padded[..reach].fill(row[0]);
        padded[reach..reach + across].copy_from_slice(row);
        padded[reach + across..].fill(row[across - 1]);
        for (blurred, near) in blurred.iter_mut().zip(padded.windows(weights.len())) {
            *blurred = near
                .iter()
                .zip(&weights)
                .map(|(light, weight)| light * weight)
                .sum();
        }
    }
    let mut blurred = vec![0.0; light.len()];
    for (y, blurred) in blurred.chunks_exact_mut(across).enumerate() {
        for (place, weight) in weights.iter().enumerate() {
            let from = (y + place).saturating_sub(reach).min(down - 1);
            let row = &along[from * across..][..across];
            for (blurred, light) in blurred.iter_mut().zip(row) {
                *blurred += weight * light;
            }
        }
    }
    blurred
}
