//! The sRGB curve, which JPEG and TIFF files use to store light. Only developing such photos and writing
//! the picture need it: everything in between works on linear light, from 0 to 1.

use std::sync::LazyLock;

/// The linear light of every 16-bit sRGB value.
pub(crate) static LIGHT: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..=u16::MAX)
        .map(|value| {
            let value = f64::from(value) / f64::from(u16::MAX);
            let light = if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            };
            light as f32
        })
        .collect()
});

/// The linear light of a 16-bit sRGB value.
pub(crate) fn decode(value: u16) -> f32 {
    LIGHT[usize::from(value)]
}

/// The 16-bit sRGB value of linear light. Light outside 0 to 1 is clipped.
pub(crate) fn encode(light: f32) -> u16 {
    let light = f64::from(light).clamp(0.0, 1.0);
    let value = if light <= 0.003_130_8 {
        12.92 * light
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (value * f64::from(u16::MAX)).round() as u16
}
