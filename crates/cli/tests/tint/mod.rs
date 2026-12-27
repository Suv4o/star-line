//! The tint that `--draw-skyline` lays over the foreground.

use crate::srgb::to_light;

/// Whether a point is foreground, by the red of the stack there and of the tinted picture. The line is a little soft,
/// so on dark land about half of the whole tint is enough. Land whose own red is above 0.19 looks like sky here, because
/// even the whole tint adds less than `ENOUGH` to it.
pub fn is_tinted(stack: u16, tinted: u16) -> bool {
    const ENOUGH: f64 = 0.08;
    to_light(tinted) - to_light(stack) > ENOUGH
}
