//! Lays the trails over the night sky.

use rayon::prelude::*;

use crate::Picture;
use crate::coarse::Coarse;
use crate::processor::brightness;
use crate::stars::UNSEEN_NOISE;

/// How many points wide and high the squares are in which the noise is measured.
const SQUARE: usize = 32;

/// Lays the trails over the night sky. What is no trail is noise: of hundreds of frames, the brightest noise was
/// kept at each point, which would make the sky brighter and give it a tint. So the light that is everywhere is taken
/// away, and what hardly stands out from it fades.
pub(crate) fn lay_over(mut night: Picture, trails: Picture) -> Picture {
    /// From how many times the noise on light starts to count, and from how many times on all of it does.
    const FADED: f32 = 0.6;
    const WHOLE: f32 = 2.8;
    /// Light that is so many times as strong is no noise at all.
    const STRONG: f32 = 5.0;
    let floor = floor(&trails);
    let width = night.width as usize;
    let rows = (night.light.par_chunks_exact_mut(width)).zip(trails.light.par_chunks_exact(width));
    rows.enumerate().for_each_init(
        || vec![[0.0; 4]; width],
        |floors, (y, (night, trails))| {
            floor.row(y, floors);
            for ((night, trail), floor) in night.iter_mut().zip(trails).zip(floors) {
                let [red, green, blue, noise] = *floor;
                let floor = [red, green, blue];
                let above = (brightness(*trail) - brightness(floor)) / noise;
                let share = ((above - FADED) / (WHOLE - FADED)).clamp(0.0, 1.0);
                let share = share * share * (3.0 - 2.0 * share);
                let under = 1.0 - (above / STRONG).clamp(0.0, 1.0);
                for colour in 0..3 {
                    night[colour] += share * (trail[colour] - under * floor[colour]);
                }
            }
        },
    );
    night
}

/// The light that the brightest noise has around each place, and the sigma of its brightness.
fn floor(trails: &Picture) -> Coarse<4> {
    let (width, height) = (trails.width as usize, trails.height as usize);
    let (across, down) = ((width / SQUARE).max(1), (height / SQUARE).max(1));
    let of_square = |square: usize| {
        let columns = square % across * SQUARE..((square % across + 1) * SQUARE).min(width);
        let rows = square / across * SQUARE..((square / across + 1) * SQUARE).min(height);
        // Every second point is enough to know.
        let points: Vec<_> = (rows.step_by(2))
            .flat_map(|y| trails.light[y * width..][columns.clone()].iter().step_by(2))
            .collect();
        let part = |value: &dyn Fn(&[f32; 3]) -> f32, share: f32| {
            let mut values: Vec<_> = points.iter().map(|light| value(light)).collect();
            let place = (share * values.len() as f32) as usize;
            *values.select_nth_unstable_by(place, f32::total_cmp).1
        };
        // Trails are brighter than most of the square, so the darker part shows the noise.
        let [red, green, blue] = [0, 1, 2].map(|colour| part(&|light| light[colour], 0.3));
        // In a Gaussian, 30% and 10% are 0.76 sigma apart.
        let brightness = |light: &[f32; 3]| brightness(*light);
        let noise = (part(&brightness, 0.3) - part(&brightness, 0.1)) / 0.76;
        [red, green, blue, noise.max(UNSEEN_NOISE)]
    };
    let squares = Coarse {
        across,
        down,
        size: SQUARE,
        values: (0..across * down).into_par_iter().map(of_square).collect(),
    };
    // If two frames are equally bright at a point, either may be kept, and their colours differ. That can move all of a
    // square a little. As one of nine it can't be seen any more.
    squares.middle_ones::<4>()
}
