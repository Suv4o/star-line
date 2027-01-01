//! Develops and stacks frames on the processor.

use rayon::prelude::*;

use crate::Picture;
use crate::balance::{ForegroundShare, Share};
use crate::photo::Frame;
use crate::short_gaps::Gap;
use crate::stack::{Layers, Stacker, Trouble};
use crate::stars::{StarPlaces, UNSEEN_NOISE};
use crate::straighten::Shifts;

#[derive(Default)]
pub(crate) struct Processor {
    developed: Option<Picture>,
    /// What was compared of the frame before the gap that is closed next.
    before: Option<Picture>,
    night: Option<Picture>,
    /// The sum of the light of all frames at each point, and how much they count together.
    foreground: Vec<[f32; 4]>,
    trails: Option<Picture>,
    /// What [`Layers`] says. It is there as soon as there are trails.
    noise: Option<Picture>,
}

impl Stacker for Processor {
    fn develop(&mut self, frame: &Frame, shifts: Option<&Shifts>) -> Result<(), Trouble> {
        self.developed = None; // both together would need more memory
        let developed = frame.develop();
        self.developed = Some(match shifts {
            Some(shifts) => straighten(&developed, shifts),
            None => developed,
        });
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
        let developed = self.developed.as_mut().expect("a frame was developed");
        let width = developed.width as usize;
        let night = self.night.as_ref();
        for_each_row(developed, share, |y, light, shares| {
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
        let developed = &*developed;
        let (Some(trails), Some(noise)) = (&mut self.trails, &mut self.noise) else {
            self.noise = Some(every_second_point(developed));
            self.trails = Some(developed.clone());
            return Ok(());
        };
        let keep = |(kept, light): (&mut [f32; 3], &[f32; 3])| {
            if brightness(*light) > brightness(*kept) {
                *kept = *light;
            }
        };
        (trails.light.par_iter_mut())
            .zip(&developed.light)
            .for_each(keep);
        let rows = noise.light.par_chunks_exact_mut(noise.width as usize);
        rows.enumerate().for_each(|(y, noise)| {
            let light = &developed.light[2 * y * width..][..width];
            noise.iter_mut().zip(light.iter().step_by(2)).for_each(keep);
        });
        Ok(())
    }

    fn remember(&mut self) -> Result<(), Trouble> {
        self.before = self.developed.take();
        Ok(())
    }

    fn close_gap(&mut self, gap: &Gap) -> Result<(), Trouble> {
        let [before, after] = [&self.before, &self.developed].map(|frame| {
            frame
                .as_ref()
                .expect("there are frames on both sides of a gap")
        });
        let night_sky =
            (self.night.as_ref()).expect("only frames without a glow have no night sky");
        let trails = self.trails.as_mut().expect("both frames were kept");
        let width = trails.width as usize;
        let rows = trails.light.par_chunks_exact_mut(width);
        rows.enumerate().for_each_init(
            || vec![[0.0; 10]; width],
            |row, (y, trails)| {
                gap.row(y, row);
                for (x, (kept, values)) in trails.iter_mut().zip(&*row).enumerate() {
                    let [
                        right,
                        down,
                        later_right,
                        later_down,
                        noise,
                        first,
                        second,
                        shown,
                        darkest_sky,
                        glow,
                    ] = *values;
                    let here = [before, after].map(|frame| frame.light[y * width + x]);
                    let night = in_night([first, second], here);
                    let least = brightness(*kept) + brightness(night);
                    let light = whole_light(before, after, (x, y), [right, down], [first, second]);
                    let Some(light) = light.filter(|light| brightness(*light) > least) else {
                        continue; // whatever the other frame shows, both together don't show more
                    };
                    let shift = [later_right, later_down];
                    let Some(later) = whole_light(after, before, (x, y), shift, [second, first])
                    else {
                        continue;
                    };
                    let shared = shared(light, later, noise);
                    let of_both = here.map(|light| brightness(light) + brightness(night));
                    let is_sky = if shown < HARDLY_SHOWN {
                        let night_sky = brightness(night_sky.light[y * width + x]);
                        is_open_sky(night_sky, of_both, darkest_sky, glow)
                    } else {
                        is_in_view(brightness(shared), of_both, least, shown)
                    };
                    if is_sky && brightness(shared) > least {
                        *kept = std::array::from_fn(|colour| shared[colour] - night[colour]);
                    }
                }
            },
        );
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
            noise: self.noise.expect("there is at least one frame"),
        })
    }
}

/// The picture of a frame after it is turned back. At its edge, where the frame shows nothing, it goes on as at the edge.
fn straighten(frame: &Picture, shifts: &Shifts) -> Picture {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let mut straight = Picture::black(frame.width, frame.height);
    let rows = straight.light.par_chunks_exact_mut(width);
    rows.enumerate().for_each_init(
        || vec![[0.0; 2]; width],
        |row, (y, straight)| {
            shifts.row(y, row);
            for (x, (light, [right, down])) in straight.iter_mut().zip(&*row).enumerate() {
                let right = right.clamp(-(x as f32), (width - 1 - x) as f32);
                let down = down.clamp(-(y as f32), (height - 1 - y) as f32);
                *light = light_around(frame, (x, y), [right, down]);
            }
        },
    );
    straight
}

/// The points of every second row and column.
fn every_second_point(picture: &Picture) -> Picture {
    let rows = picture.light.par_chunks_exact(picture.width as usize);
    Picture {
        width: picture.width.div_ceil(2),
        height: picture.height.div_ceil(2),
        light: rows
            .step_by(2)
            .flat_map_iter(|row| row.iter().step_by(2).copied())
            .collect(),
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

/// How much light of two frames is in the night sky at a place, if they are these `shares` of it. The night sky was already
/// taken away from the lights given here, and with it a little of the frames themselves.
fn in_night([first, second]: [f32; 2], lights: [[f32; 3]; 2]) -> [f32; 3] {
    let others = 1.0 - first - second;
    std::array::from_fn(|colour| (first * lights[0][colour] + second * lights[1][colour]) / others)
}

/// The light of a frame beside a point, with what [`in_night`] says was taken away. `None` outside the picture.
fn whole_light(
    frame: &Picture,
    other: &Picture,
    point: (usize, usize),
    shift: [f32; 2],
    shares: [f32; 2],
) -> Option<[f32; 3]> {
    let light = light_beside(frame, point, shift)?;
    if shares == [0.0; 2] {
        return Some(light);
    }
    let night = in_night(shares, [light, light_beside(other, point, shift)?]);
    Some(std::array::from_fn(|colour| light[colour] + night[colour]))
}

/// The light that two frames both show at a point: that of the darker one.
///
/// A satellite or a hot pixel can be in that one if its star is weaker, as behind thin cloud, because red and blue hardly
/// count in the brightness. A star is as many times weaker in every colour, and such a light mostly has one colour. So the
/// middle colour says how many times that is, and no other one may be brighter than that by more than `noise` explains.
/// The weaker light of each colour would be simpler, but with noise it tints faint trails green.
fn shared(a: [f32; 3], b: [f32; 3], noise: f32) -> [f32; 3] {
    /// The colour filter of a camera makes red and blue uneven, so they can differ by this much. With less room, every gap
    /// would lose a little of both. With more, such a light would show.
    const UNEVEN: f32 = 1.2;
    let (darker, other) = if brightness(a) < brightness(b) {
        (a, b)
    } else {
        (b, a)
    };
    let least = noise.max(UNSEEN_NOISE);
    let [red, green, blue]: [f32; 3] =
        std::array::from_fn(|colour| darker[colour].max(least) / other[colour].max(least));
    let times = red.min(green).max(red.max(green).min(blue)); // the middle one
    std::array::from_fn(|colour| darker[colour].min(UNEVEN * times * other[colour] + noise))
}

/// In a wide gap, both frames together show less than this part of a star's light, which can't be told from noise. The
/// night sky says whether there is a branch then. In narrower gaps the stars are the better evidence, because they also show
/// branches that are as bright as the sky.
const HARDLY_SHOWN: f32 = 0.15;

/// Whether the `night_sky` at a point is as bright as the sky, which has at least so much light and this `glow` around it,
/// and not as a branch. `of_both` is how much more light the two frames show there.
///
/// A branch that is about as bright as the sky can't be told from it.
fn is_open_sky(night_sky: f32, of_both: [f32; 2], darkest_sky: f32, glow: f32) -> bool {
    /// Lit branches are so many times as bright as the sky around them. With less, uneven sky and noise would count as such
    /// a branch, and with more, trails would run in front of more of them.
    const LIT_BRANCH: f32 = 1.5;
    // A star that passed there in one of the frames of the night sky makes it brighter too. But these two frames don't show
    // that light, and a branch is the same in all of them.
    let too_bright = night_sky - glow;
    let is_lit = night_sky > LIT_BRANCH * glow && (of_both[0] + of_both[1]).abs() < too_bright;
    night_sky >= darkest_sky && !is_lit
}

/// Whether a point shows the sky, so that the light that two frames `shared` belongs there, and not a branch.
///
/// Behind a branch, a star is on one side of it in the frame before the gap and on the other side in the one after it, but
/// neither of them shows it on the branch itself. In front of the sky, both together show at least the part `shown` of
/// it there, unless other stars came by at other times: a little of their light was taken away with the night sky. They
/// are in the light `kept` so far, which says how much that can be. It is no evidence of its own, because light from
/// closed gaps is in it too.
fn is_in_view(shared: f32, of_both: [f32; 2], kept: f32, shown: f32) -> bool {
    /// How much of the light of other stars can be missing: that of two of them in a night sky made from 16 frames.
    const TAKEN_AWAY: f32 = 0.125;
    of_both[0] + of_both[1] + TAKEN_AWAY * kept.max(0.0) >= shown * shared
}

/// The light at a place between the points of a frame, which is so far to the right of a point and below it. `None`
/// outside the picture.
fn light_beside(
    frame: &Picture,
    (x, y): (usize, usize),
    [right, down]: [f32; 2],
) -> Option<[f32; 3]> {
    let is_inside = |place: usize, shift: f32, size: u32| {
        let first = place as i64 + shift.floor() as i64;
        first >= 0 && first + 1 < i64::from(size)
    };
    let is_inside = is_inside(x, right, frame.width) && is_inside(y, down, frame.height);
    is_inside.then(|| light_around(frame, (x, y), [right, down]))
}

/// The light at a place in the picture that is so far to the right of a point and below it.
///
/// It goes smoothly through the light of the 16 points around. A straight blend of the closest four would make trails wider
/// and darker.
fn light_around(frame: &Picture, (x, y): (usize, usize), [right, down]: [f32; 2]) -> [f32; 3] {
    let (width, height) = (frame.width as i64, frame.height as i64);
    let (first_x, first_y) = (
        x as i64 + right.floor() as i64,
        y as i64 + down.floor() as i64,
    );
    let across = weights(right - right.floor());
    let along = weights(down - down.floor());
    let mut sum = [0.0; 3];
    for (row, down) in (first_y - 1..).zip(along) {
        let row = row.clamp(0, height - 1) * width;
        for (column, right) in (first_x - 1..).zip(across) {
            let light = frame.light[(row + column.clamp(0, width - 1)) as usize];
            (0..3).for_each(|n| sum[n] += down * right * light[n]);
        }
    }
    sum
}

/// How much each of four points in a row counts at a place between the two in the middle.
fn weights(share: f32) -> [f32; 4] {
    // How much the outer two take away. With less, sharp stars would lose more of their brightness halfway between points.
    // With more, trails would get dark edges.
    const SHARP: f32 = -0.75;
    let inner = |away: f32| ((SHARP + 2.0) * away - (SHARP + 3.0)) * away * away + 1.0;
    let outer = |away: f32| SHARP * (((away - 5.0) * away + 8.0) * away - 4.0);
    [
        outer(1.0 + share),
        inner(share),
        inner(1.0 - share),
        outer(2.0 - share),
    ]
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
