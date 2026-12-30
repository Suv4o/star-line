//! Joins the sky and the foreground, and lays the trails over the night sky.

use rayon::prelude::*;

use crate::coarse::Coarse;
use crate::processor::brightness;
use crate::stars::UNSEEN_NOISE;
use crate::{Picture, Skyline};

/// How many points wide and high the squares are in which the noise is measured.
const SQUARE: usize = 32;

/// Lays the trails over the night sky. What is no trail is noise: of hundreds of frames, the brightest noise was
/// kept at each point, which would make the sky brighter and give it a tint. So the light that is everywhere is taken
/// away, and what hardly stands out from it fades. `noise` is what [`Layers`](crate::stack::Layers) says.
///
/// If the skyline is known, everything below it comes from the picture of the foreground, and no trail is laid there.
pub(crate) fn lay_over(
    mut night: Picture,
    trails: Picture,
    noise: &Picture,
    foreground: Option<(&Skyline, Picture)>,
) -> Picture {
    /// From how many times the noise on light starts to count, and from how many times on all of it does.
    const FADED: f32 = 0.6;
    const WHOLE: f32 = 2.8;
    /// Light that is so many times as strong is no noise at all.
    const STRONG: f32 = 5.0;
    let floor = floor(noise, [trails.width, trails.height]);
    let width = night.width as usize;
    let rows = (night.light.par_chunks_exact_mut(width)).zip(trails.light.par_chunks_exact(width));
    rows.enumerate().for_each_init(
        || (vec![[0.0; 4]; width], vec![[1.0]; width]),
        |(floors, skies), (y, (night, trails))| {
            floor.row(y, floors);
            if let Some((skyline, foreground)) = &foreground {
                skyline.sky.row(y, skies);
                let foreground = &foreground.light[y * width..][..width];
                for ((night, foreground), [sky]) in night.iter_mut().zip(foreground).zip(&*skies) {
                    *night =
                        std::array::from_fn(|n| foreground[n] + sky * (night[n] - foreground[n]));
                }
            }
            for (((night, trail), floor), [sky]) in
                night.iter_mut().zip(trails).zip(floors).zip(skies)
            {
                let [red, green, blue, noise] = *floor;
                let floor = [red, green, blue];
                let above = (brightness(*trail) - brightness(floor)) / noise;
                let share = ((above - FADED) / (WHOLE - FADED)).clamp(0.0, 1.0);
                // A trail ends where the foreground starts, so nothing may be missing right before it.
                let share = share * share * (3.0 - 2.0 * share) * (2.0 * *sky).min(1.0);
                let under = 1.0 - (above / STRONG).clamp(0.0, 1.0);
                for colour in 0..3 {
                    night[colour] += share * (trail[colour] - under * floor[colour]);
                }
            }
        },
    );
    night
}

/// The light that the brightest noise has around each place of a picture of this `size`, and the sigma of its brightness.
///
/// Every second point is enough to know. In a RAW frame the others are partly made from their neighbours, so they have
/// less noise.
fn floor(noise: &Picture, size: [u32; 2]) -> Coarse<4> {
    const POINTS: usize = SQUARE / 2;
    let [across, down] = size.map(|size| (size as usize / SQUARE).max(1));
    let (width, height) = (noise.width as usize, noise.height as usize);
    let of_square = |square: usize| {
        let columns = square % across * POINTS..((square % across + 1) * POINTS).min(width);
        let rows = square / across * POINTS..((square / across + 1) * POINTS).min(height);
        let points: Vec<_> = rows
            .flat_map(|y| &noise.light[y * width..][columns.clone()])
            .collect();
        let from_the_darkest = |value: &dyn Fn(&[f32; 3]) -> f32| {
            let mut values: Vec<_> = points.iter().map(|light| value(light)).collect();
            values.sort_unstable_by(f32::total_cmp);
            values
        };
        let place = |share: f32| (share * points.len() as f32) as usize;
        // Trails are brighter than most of the square, so the darker part shows the noise. If two frames are equally
        // bright at a point, either may be kept, and their colours differ. That moves the order of the others by one, so
        // no value counts alone, neither here nor below.
        let [red, green, blue] = [0, 1, 2].map(|colour| {
            let values = from_the_darkest(&|light| light[colour]);
            let around = &values[place(0.25)..=place(0.35)];
            around.iter().sum::<f32>() / around.len() as f32
        });
        // In a Gaussian, 30% and 10% are 0.76 sigma apart.
        let values = from_the_darkest(&|light| brightness(*light));
        let noise = (values[place(0.3)] - values[place(0.1)]) / 0.76;
        [red, green, blue, noise.max(UNSEEN_NOISE)]
    };
    let squares = Coarse {
        across,
        down,
        size: SQUARE,
        values: (0..across * down).into_par_iter().map(of_square).collect(),
    };
    squares.middle_ones::<4>()
}
