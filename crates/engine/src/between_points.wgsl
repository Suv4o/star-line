// How much each of the four points around a place counts for the light between them. `straighten.wgsl` and
// `short_gaps.wgsl` both begin with this.

// The same as in `processor.rs`.
const SHARP = -0.75;

fn weights(share: f32) -> vec4<f32> {
    return vec4(outer(1 + share), inner(share), inner(1 - share), outer(2 - share));
}

fn inner(away: f32) -> f32 {
    return ((SHARP + 2) * away - (SHARP + 3)) * away * away + 1;
}

fn outer(away: f32) -> f32 {
    return SHARP * (((away - 5) * away + 8) * away - 4);
}
