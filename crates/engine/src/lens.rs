//! What a lens does with the sky: from directions to places in the picture, and back.

use std::f64::consts::PI;

use serde::Serialize;

/// A direction as the camera sees it: how far to the right, how far down and how far ahead. Its length is 1.
pub(crate) type Direction = [f64; 3];

/// A lens, as the stars show it. One formula covers ordinary lenses and fisheyes, because it works on
/// directions. Places are in pixels from the centre of the top left one, in the upright picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Lens {
    pub projection: Projection,
    /// In pixels.
    pub focal_length: f64,
    /// The place the lens looks at, usually near the middle of the picture.
    pub centre: [f64; 2],
    /// How the lens differs from its [`Projection`]. A star that belongs at a distance r from the centre is at
    /// r (1 + a q² + b q⁴), where q is r divided by half the picture's diagonal.
    pub distortion: [f64; 2],
    #[serde(skip)]
    half_diagonal: f64,
    /// Up to which q that formula makes sense. Further out it would bring stars back into the picture.
    #[serde(skip)]
    limit: f64,
}

/// How far from the centre a lens shows a star that is an angle t away from where it looks, if f is the focal
/// length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    /// An ordinary lens: f tan t.
    Rectilinear,
    /// A fisheye with 2 f tan (t / 2).
    Stereographic,
    /// A fisheye with f t.
    Equidistant,
    /// A fisheye with 2 f sin (t / 2). Most are close to this.
    Equisolid,
}

impl Projection {
    /// An ordinary lens first, because of two that fit equally well the first is chosen.
    pub(crate) const ALL: [Self; 4] = [
        Self::Rectilinear,
        Self::Stereographic,
        Self::Equidistant,
        Self::Equisolid,
    ];

    /// The distance from the centre for an angle, with a focal length of 1. `None` if it can't be shown.
    fn radius(self, angle: f64) -> Option<f64> {
        const WIDEST: f64 = 1.52; // 87°, where an ordinary lens would need a picture 40 focal lengths wide
        const BEHIND: f64 = 3.0;
        match self {
            Self::Rectilinear => (angle < WIDEST).then(|| angle.tan()),
            _ if angle > BEHIND => None,
            Self::Stereographic => Some(2.0 * (angle / 2.0).tan()),
            Self::Equidistant => Some(angle),
            Self::Equisolid => Some(2.0 * (angle / 2.0).sin()),
        }
    }

    /// The angle for a distance from the centre. `None` outside the round picture of a fisheye.
    fn angle(self, radius: f64) -> Option<f64> {
        match self {
            Self::Rectilinear => Some(radius.atan()),
            Self::Stereographic => Some(2.0 * (radius / 2.0).atan()),
            Self::Equidistant => (radius < PI).then_some(radius),
            Self::Equisolid => (radius < 2.0).then(|| 2.0 * (radius / 2.0).asin()),
        }
    }
}

impl Lens {
    /// `size` is the picture's.
    pub(crate) fn new(
        projection: Projection,
        focal_length: f64,
        centre: [f64; 2],
        distortion: [f64; 2],
        size: [f64; 2],
    ) -> Self {
        // Where the formula for the distortion stops growing: 1 + 3 a q² + 5 b q⁴ = 0.
        let [a, b] = distortion;
        let (half, square) = (1.5 * a, 5.0 * b);
        let root = half * half - square;
        let limit = if b.abs() < 1e-12 {
            if a < 0.0 {
                (-1.0 / (3.0 * a)).sqrt()
            } else {
                f64::INFINITY
            }
        } else if root < 0.0 {
            f64::INFINITY
        } else {
            let roots = [-half - root.sqrt(), -half + root.sqrt()].map(|top| top / square);
            let positive = roots.into_iter().filter(|&root| root > 0.0);
            positive.fold(f64::INFINITY, f64::min).sqrt()
        };
        Self {
            projection,
            focal_length,
            centre,
            distortion,
            half_diagonal: size[0].hypot(size[1]) / 2.0,
            // Nothing beyond that is near the picture.
            limit: limit.min(3.0),
        }
    }

    /// Whether anybody could have such a lens. Next to a full-frame sensor, fisheyes go up to about 16 mm, and
    /// the longest lenses to about 1200 mm. A picture that is cropped makes them longer.
    pub(crate) fn could_exist(&self) -> bool {
        let longest = match self.projection {
            Projection::Rectilinear => 60.0,
            Projection::Stereographic | Projection::Equidistant | Projection::Equisolid => 1.5,
        };
        self.focal_length < longest * self.half_diagonal
    }

    /// Where something in this direction is shown. That can be outside the picture. `None` if the lens can't
    /// show it.
    pub(crate) fn place(&self, [right, down, ahead]: Direction) -> Option<[f64; 2]> {
        let aside = right.hypot(down);
        let radius = self.focal_length * self.projection.radius(aside.atan2(ahead))?;
        let share = radius / self.half_diagonal;
        if share >= self.limit {
            return None;
        }
        let radius = radius * self.stretch(share);
        let per_aside = if aside > 0.0 { radius / aside } else { 0.0 };
        Some([
            self.centre[0] + per_aside * right,
            self.centre[1] + per_aside * down,
        ])
    }

    /// The direction of what is shown at a place. `None` if the lens shows nothing there.
    pub(crate) fn direction(&self, place: [f64; 2]) -> Option<Direction> {
        let (x, y) = (place[0] - self.centre[0], place[1] - self.centre[1]);
        let distance = x.hypot(y);
        if distance == 0.0 {
            return Some([0.0, 0.0, 1.0]);
        }
        let [a, b] = self.distortion;
        let shown = distance / self.half_diagonal;
        let mut share = shown.min(self.limit * 0.99);
        // Newton's method. It is exact after three or four rounds.
        for _ in 0..8 {
            let squared = share * share;
            let slope = 1.0 + 3.0 * a * squared + 5.0 * b * squared * squared;
            let next = share - (share * self.stretch(share) - shown) / slope.max(0.05);
            share = next.clamp(0.0, self.limit * 0.999);
        }
        let angle = (self.projection).angle(share * self.half_diagonal / self.focal_length)?;
        let aside = angle.sin() / distance;
        Some([aside * x, aside * y, angle.cos()])
    }

    fn stretch(&self, share: f64) -> f64 {
        let squared = share * share;
        1.0 + self.distortion[0] * squared + self.distortion[1] * squared * squared
    }
}

pub(crate) fn dot(a: Direction, b: Direction) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Direction, b: Direction) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `None` if it has no length.
pub(crate) fn unit(a: [f64; 3]) -> Option<Direction> {
    let length = dot(a, a).sqrt();
    (length > 0.0 && length.is_finite()).then(|| a.map(|part| part / length))
}

/// Turns a direction about an axis. Seen along the axis, that is clockwise in the picture.
pub(crate) fn turned(direction: Direction, axis: Direction, angle: f64) -> Direction {
    let (sine, cosine) = angle.sin_cos();
    let aside = cross(axis, direction);
    let along = dot(axis, direction) * (1.0 - cosine);
    [0, 1, 2].map(|i| direction[i] * cosine + aside[i] * sine + axis[i] * along)
}
