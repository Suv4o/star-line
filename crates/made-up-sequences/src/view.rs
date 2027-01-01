//! A camera with a real lens under a whole sky. Without it, a sequence's sky turns like a flat disc, which no
//! lens shows.

/// Where the camera looks, and through which lens.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The direction of the sky's northern pole, as the camera sees it: how far to the right, how far down and
    /// how far ahead. Only the direction counts. In the south that pole is behind the camera or below it, and
    /// the sky turns clockwise around the other one.
    pub north_pole: [f64; 3],
    pub lens: Lens,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub projection: Projection,
    /// In pixels.
    pub focal_length: f64,
    /// The point of the picture that the lens looks at.
    pub centre: (f64, f64),
    /// How far the lens is from its [`Projection`]. A point that belongs at a distance r from the centre is at
    /// r (1 + a q² + b q⁴), where q is r as a share of half the picture's diagonal.
    pub distortion: [f64; 2],
}

/// A turn of the camera, as the stars show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation {
    /// How far to the right, down and ahead it points, as the camera sees it. Only the direction counts.
    pub axis: [f64; 3],
    /// How far the stars turn clockwise around it.
    pub degrees: f64,
}

/// How far from the centre a lens shows a star that is an angle t away from where it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    /// An ordinary lens, which keeps straight lines straight: f tan t.
    Rectilinear,
    /// A fisheye with 2 f tan (t / 2).
    Stereographic,
    /// A fisheye with f t.
    Equidistant,
    /// A fisheye with 2 f sin (t / 2), the most common kind.
    Equisolid,
}

impl View {
    /// Where the lens shows a star, by its distance from the northern pole and its direction from there, both in
    /// radians.
    pub(crate) fn place(
        &self,
        distance: f64,
        angle: f64,
        half_diagonal: f64,
        rotated: Option<Rotation>,
    ) -> (f64, f64) {
        let pole = unit(self.north_pole);
        // From the pole to the right, or down if the pole itself is on the right.
        let start = if pole[0].abs() < 0.99 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let along = dot(start, pole);
        let right = unit([0, 1, 2].map(|i| start[i] - along * pole[i]));
        let up = cross(right, pole);
        let star = [0, 1, 2].map(|i| {
            distance.cos() * pole[i]
                + distance.sin() * (angle.cos() * right[i] + angle.sin() * up[i])
        });
        let star = rotated.map_or(star, |rotation| rotation.turn(star));
        self.lens.place(star, half_diagonal)
    }
}

/// Where something that is shown at a place is shown after the camera was turned like this, one turn after the other.
/// Infinitely far away if the lens can't show it.
pub(crate) fn place_after(
    lens: &Lens,
    place: (f64, f64),
    half_diagonal: f64,
    rotations: impl Iterator<Item = Rotation>,
) -> (f64, f64) {
    let direction = lens.direction(place, half_diagonal);
    let direction = rotations.fold(direction, |direction, rotation| rotation.turn(direction));
    lens.place(direction, half_diagonal)
}

impl Lens {
    fn place(&self, [right, down, ahead]: [f64; 3], half_diagonal: f64) -> (f64, f64) {
        const NOWHERE: (f64, f64) = (f64::INFINITY, f64::INFINITY);
        let aside = right.hypot(down);
        let angle = aside.atan2(ahead);
        let radius = match self.projection {
            Projection::Rectilinear if ahead < 0.05 => return NOWHERE,
            Projection::Rectilinear => angle.tan(),
            _ if angle > 3.0 => return NOWHERE, // right behind the camera
            Projection::Stereographic => 2.0 * (angle / 2.0).tan(),
            Projection::Equidistant => angle,
            Projection::Equisolid => 2.0 * (angle / 2.0).sin(),
        };
        let radius = self.focal_length * radius;
        let share = radius / half_diagonal;
        if share > 1.5 {
            return NOWHERE; // far outside the picture, where the distortion means nothing
        }
        let [a, b] = self.distortion;
        let radius = radius * (1.0 + a * share.powi(2) + b * share.powi(4));
        let (x, y) = if aside > 0.0 {
            (right / aside, down / aside)
        } else {
            (0.0, 0.0)
        };
        (self.centre.0 + radius * x, self.centre.1 + radius * y)
    }

    /// What `place` undoes: the direction of what is shown somewhere in the picture.
    fn direction(&self, (x, y): (f64, f64), half_diagonal: f64) -> [f64; 3] {
        let (x, y) = (x - self.centre.0, y - self.centre.1);
        let shown = x.hypot(y);
        if shown == 0.0 {
            return [0.0, 0.0, 1.0];
        }
        let [a, b] = self.distortion;
        let mut radius = shown;
        for _ in 0..20 {
            let share = radius / half_diagonal;
            radius = shown / (1.0 + a * share.powi(2) + b * share.powi(4));
        }
        let radius = radius / self.focal_length;
        let angle = match self.projection {
            Projection::Rectilinear => radius.atan(),
            Projection::Stereographic => 2.0 * (radius / 2.0).atan(),
            Projection::Equidistant => radius,
            Projection::Equisolid => 2.0 * (radius / 2.0).asin(),
        };
        let aside = angle.sin() / shown;
        [x * aside, y * aside, angle.cos()]
    }
}

impl Rotation {
    /// Where a star is afterwards (Rodrigues' formula).
    fn turn(&self, star: [f64; 3]) -> [f64; 3] {
        let axis = unit(self.axis);
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let (along, aside) = (dot(axis, star), cross(axis, star));
        [0, 1, 2].map(|i| star[i] * cos + aside[i] * sin + axis[i] * along * (1.0 - cos))
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let length = dot(a, a).sqrt();
    a.map(|part| part / length)
}
