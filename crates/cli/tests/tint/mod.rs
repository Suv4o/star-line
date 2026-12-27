//! The tint that `--draw-skyline` lays over the foreground.

use crate::srgb::to_light;

/// Whether a point is foreground, by the red of the stack there and of the tinted picture. The line is a little soft,
/// so at least half of the whole tint is needed.
pub fn is_tinted(stack: u16, tinted: u16) -> bool {
    to_light(tinted) - to_light(stack) > 0.08
}
