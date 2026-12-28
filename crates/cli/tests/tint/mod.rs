//! The tint that `--draw-skyline` lays over the foreground.

use crate::srgb::to_light;

/// Whether a point is foreground, by its colours in the stack and in the tinted picture. The line is a little soft, so
/// about half of the whole tint is enough.
pub fn is_tinted(stack: [u16; 3], tinted: [u16; 3]) -> bool {
    /// The engine mixes the picture's own light with this colour (`Skyline::draw`).
    const COLOUR: [f64; 3] = [0.35, 0.0, 0.08];
    /// This is how much of the mix the colour is where there is nothing but foreground.
    const WHOLE: f64 = 0.5;
    /// With less, the soft border would count as foreground, and with more, thin masts wouldn't.
    const ENOUGH: f64 = 0.45;
    let (stack, tinted) = (stack.map(to_light), tinted.map(to_light));
    // Bright land gets less red, dark land more. All three colours together tell how much of the tint is there.
    let way = [0, 1, 2].map(|colour| WHOLE * (COLOUR[colour] - stack[colour]));
    let gone = [0, 1, 2].map(|colour| tinted[colour] - stack[colour]);
    let along = way.iter().zip(gone).map(|(way, gone)| way * gone);
    along.sum::<f64>() > ENOUGH * way.iter().map(|way| way * way).sum::<f64>()
}
