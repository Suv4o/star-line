//! The sRGB curve, worked out here and not taken from the engine, so that a mistake there is noticed.

/// The linear light of a value in a picture with 16 bits per colour.
pub fn to_light(value: u16) -> f64 {
    let value = f64::from(value) / f64::from(u16::MAX);
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
