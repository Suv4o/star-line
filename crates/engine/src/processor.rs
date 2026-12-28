//! Develops and stacks frames on the processor.

use rayon::prelude::*;

use crate::Picture;
use crate::balance::{ForegroundShare, Share};
use crate::photo::Frame;
use crate::stack::{Layers, Stacker, Trouble};
use crate::stars::StarPlaces;

#[derive(Default)]
pub(crate) struct Processor {
    developed: Option<Picture>,
    night: Option<Picture>,
    /// The sum of the light of all frames at each point, and how much they count together.
    foreground: Vec<[f32; 4]>,
    trails: Option<Picture>,
}

impl Stacker for Processor {
    fn develop(&mut self, frame: &Frame) -> Result<(), Trouble> {
        self.developed = Some(frame.develop());
        Ok(())
    }

    fn add_to_night(&mut self, share: &Share) -> Result<(), Trouble> {
        let mut developed = self.developed.take().expect("a frame was developed");
        for_each_row(&mut developed, share, |_, light, shares| {
            for (light, share) in light.iter_mut().zip(shares) {
                *light = of_share(share, *light, [0.0; 3]);
            }
        });
        match &mut self.night {
            None => self.night = Some(developed),
            Some(night) => {
                (night.light.par_iter_mut())
                    .zip(&developed.light)
                    .for_each(|(night, light)| {
                        *night = std::array::from_fn(|colour| night[colour] + light[colour]);
                    })
            }
        }
        Ok(())
    }

    fn add_to_foreground(&mut self, share: &ForegroundShare) -> Result<(), Trouble> {
        /// A light that moves is at least so many times as bright as the night. `stacking.wgsl` has it too.
        const MOVING: f32 = 1.5;
        let developed = self.developed.as_ref().expect("a frame was developed");
        let width = developed.width as usize;
        let night = self.night.as_ref().expect("the night sky comes first");
        self.foreground.resize(developed.light.len(), [0.0; 4]);
        let rows = (self.foreground.par_chunks_exact_mut(width))
            .zip(developed.light.par_chunks_exact(width))
            .zip(night.light.par_chunks_exact(width));
        rows.enumerate().for_each_init(
            || vec![[0.0; 3]; width],
            |shares, (y, ((sums, light), night))| {
                share.row(y, shares);
                let points = sums.iter_mut().zip(light).zip(night).zip(shares);
                for (((sums, light), night), [weight, times, most]) in points {
                    let light = light.map(|light| *times * light);
                    if brightness(light) > MOVING * brightness(*night).max(0.0) + *most {
                        continue;
                    }
                    let [red, green, blue] = light;
                    let more = [red, green, blue, 1.0].map(|more| *weight * more);
                    *sums = std::array::from_fn(|n| sums[n] + more[n]);
                }
            },
        );
        Ok(())
    }

    fn keep_brightest(&mut self, share: &Share, stars: Option<&StarPlaces>) -> Result<(), Trouble> {
        let mut developed = self.developed.take().expect("a frame was developed");
        let width = developed.width as usize;
        let night = self.night.as_ref();
        for_each_row(&mut developed, share, |y, light, shares| {
            let night = night.map(|night| &night.light[y * width..][..width]);
            for (x, (light, share)) in light.iter_mut().zip(shares).enumerate() {
                let [.., only_stars] = share;
                let of_star = stars.map_or(1.0, |stars| {
                    let across = (x / stars.points).min(stars.across - 1);
                    let down = (y / stars.points).min(stars.shares.len() / stars.across - 1);
                    f32::from(stars.shares[down * stars.across + across]) / 255.0
                });
                let night = night.map_or([0.0; 3], |night| night[x]);
                let counts = 1.0 - only_stars * (1.0 - of_star);
                *light = of_share(share, *light, night).map(|light| light * counts);
            }
        });
        match &mut self.trails {
            None => self.trails = Some(developed),
            Some(trails) => (trails.light.par_iter_mut())
                .zip(&developed.light)
                .for_each(|(kept, light)| {
                    if brightness(*light) > brightness(*kept) {
                        *kept = *light;
                    }
                }),
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<Layers, Trouble> {
        let foreground = self.night.as_ref().filter(|_| !self.foreground.is_empty());
        let foreground = foreground.map(|night| {
            let sums = self.foreground.par_iter().zip(&night.light);
            Picture {
                light: sums.map(|(sums, night)| average(*sums, *night)).collect(),
                ..*night
            }
        });
        Ok(Layers {
            night: self.night,
            foreground,
            trails: self.trails.expect("there is at least one frame"),
        })
    }
}

/// Runs `work` for each row of a picture, with the number of the row and the share of each point.
fn for_each_row(
    picture: &mut Picture,
    share: &Share,
    work: impl Fn(usize, &mut [[f32; 3]], &[[f32; 6]]) + Sync,
) {
    let width = picture.width as usize;
    (picture.light.par_chunks_exact_mut(width))
        .enumerate()
        .for_each_init(
            || vec![[0.0; 6]; width],
            |shares, (y, light)| {
                share.row(y, shares);
                work(y, light, shares);
            },
        );
}

/// What goes into the stack of the light at one point.
fn of_share(share: &[f32; 6], light: [f32; 3], night: [f32; 3]) -> [f32; 3] {
    let [times, red, green, blue, nights, _] = *share;
    let glow = [red, green, blue];
    std::array::from_fn(|colour| times * light[colour] - glow[colour] - nights * night[colour])
}

/// The light of the foreground at one point, or that of the night where hardly any frame counts.
pub(crate) fn average([red, green, blue, weight]: [f32; 4], night: [f32; 3]) -> [f32; 3] {
    const HARDLY: f32 = 1e-3;
    if weight < HARDLY {
        return night;
    }
    [red, green, blue].map(|sum| sum / weight)
}

/// How bright linear sRGB light looks (the Rec. 709 weights).
pub(crate) fn brightness([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// How light is compared: by how many times brighter one place is than another. In nearly black places, noise alone
/// changes it many times over, so a small part of what is `usual` in the sky is added.
pub(crate) fn logarithm(usual: f32) -> impl Fn(f32) -> f32 {
    let faint = 0.02 * usual.max(1e-6);
    move |light| (light.max(0.0) + faint).ln()
}
