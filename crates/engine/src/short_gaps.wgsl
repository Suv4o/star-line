// Closes a short gap on the graphics card. It does the same as `close_gap` in `processor.rs` and has to stay the same. A
// test compares the two pictures. The card works on a strip of rows at a time.

// `GapSettings` in `graphics_card.rs` has the same order.
struct Settings {
    // The size of the picture.
    columns: u32,
    height: u32,
    // The first row of the strip, and how many there are.
    top: u32,
    rows: u32,
    // The first row of `before` and `after`. They have all rows that the strip needs.
    first_row: u32,
    // How many points of `gap` are in each row.
    across: u32,
}

// So many points are from one of `gap` to the next.
override APART: u32;
// The same as in `stars.rs`.
override UNSEEN_NOISE: f32;

@group(0) @binding(0) var<uniform> strip: Settings;
// `Gap` in `short_gaps.rs`: ten numbers for each of its points.
@group(0) @binding(1) var<storage, read> gap: array<f32>;
// Red, green and blue for each point of the two frames, without the night sky.
@group(0) @binding(2) var<storage, read> before: array<f32>;
@group(0) @binding(3) var<storage, read> after: array<f32>;
// The same for each point of the strip.
@group(0) @binding(4) var<storage, read_write> trails: array<f32>;
@group(0) @binding(5) var<storage, read> night_sky: array<f32>;

struct Gap {
    // How far away the point's light is in the frame before the gap (the first two) and in the one after it.
    shifts: vec4<f32>,
    noise: f32,
    // How much of the night sky comes from each of the two frames.
    of_night: vec2<f32>,
    // How much of a star's light both frames together show at the point itself, at least.
    shown: f32,
    // How bright the night sky is there, at least.
    darkest_sky: f32,
    // How bright its glow is around the point.
    glow: f32,
}

fn one_of_gap(place: vec2<u32>) -> Gap {
    let at = (place.y * strip.across + place.x) * 10;
    return Gap(
        vec4(gap[at], gap[at + 1], gap[at + 2], gap[at + 3]),
        gap[at + 4],
        vec2(gap[at + 5], gap[at + 6]),
        gap[at + 7],
        gap[at + 8],
        gap[at + 9],
    );
}

fn blend(a: Gap, b: Gap, share: f32) -> Gap {
    return Gap(
        a.shifts + (b.shifts - a.shifts) * share,
        a.noise + (b.noise - a.noise) * share,
        a.of_night + (b.of_night - a.of_night) * share,
        a.shown + (b.shown - a.shown) * share,
        a.darkest_sky + (b.darkest_sky - a.darkest_sky) * share,
        a.glow + (b.glow - a.glow) * share,
    );
}

fn gap_at(place: vec2<u32>) -> Gap {
    let first = place / APART;
    let between = vec2<f32>(place % APART) / f32(APART);
    let left = blend(one_of_gap(first), one_of_gap(first + vec2(0, 1)), between.y);
    let right = blend(one_of_gap(first + vec2(1, 0)), one_of_gap(first + vec2(1, 1)), between.y);
    return blend(left, right, between.x);
}

fn brightness(light: vec3<f32>) -> f32 {
    return dot(light, vec3(0.2126, 0.7152, 0.0722));
}

const BEFORE = 0u;
const AFTER = 1u;

fn light_of(frame: u32, column: i32, row: i32) -> vec3<f32> {
    let x = u32(clamp(column, 0, i32(strip.columns) - 1));
    let y = u32(clamp(row, 0, i32(strip.height) - 1)) - strip.first_row;
    let at = (y * strip.columns + x) * 3;
    if frame == BEFORE {
        return vec3(before[at], before[at + 1], before[at + 2]);
    }
    return vec3(after[at], after[at + 1], after[at + 2]);
}

struct Light {
    light: vec3<f32>,
    // False outside the picture.
    is_inside: bool,
}

fn light_beside(frame: u32, place: vec2<u32>, shift: vec2<f32>) -> Light {
    let first = vec2<i32>(place) + vec2<i32>(floor(shift));
    if any(first < vec2(0)) || first.x + 1 >= i32(strip.columns) || first.y + 1 >= i32(strip.height) {
        return Light(vec3(0.0), false);
    }
    let across = weights(shift.x - floor(shift.x));
    let along = weights(shift.y - floor(shift.y));
    var sum = vec3(0.0);
    for (var down = 0; down < 4; down++) {
        for (var right = 0; right < 4; right++) {
            sum += along[down] * across[right] * light_of(frame, first.x + right - 1, first.y + down - 1);
        }
    }
    return Light(sum, true);
}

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

fn in_night(shares: vec2<f32>, first: vec3<f32>, second: vec3<f32>) -> vec3<f32> {
    return (shares.x * first + shares.y * second) / (1 - shares.x - shares.y);
}

fn whole_light(frame: u32, other: u32, place: vec2<u32>, shift: vec2<f32>, shares: vec2<f32>) -> Light {
    let light = light_beside(frame, place, shift);
    if !light.is_inside || all(shares == vec2(0.0)) {
        return light;
    }
    let night = in_night(shares, light.light, light_beside(other, place, shift).light);
    return Light(light.light + night, true);
}

// The same as in `processor.rs`.
const UNEVEN = 1.2;

fn shared_light(a: vec3<f32>, b: vec3<f32>, noise: f32) -> vec3<f32> {
    let a_is_darker = brightness(a) < brightness(b);
    let darker = select(b, a, a_is_darker);
    let other = select(a, b, a_is_darker);
    let faint = vec3(max(noise, UNSEEN_NOISE));
    let times = max(darker, faint) / max(other, faint);
    let middle = max(min(times.r, times.g), min(max(times.r, times.g), times.b));
    return min(darker, UNEVEN * middle * other + noise);
}

// The same as in `processor.rs`.
const TAKEN_AWAY = 0.125;
const HARDLY_SHOWN = 0.15;
const LIT_BRANCH = 1.5;

fn is_open_sky(night_sky: f32, of_both: f32, darkest_sky: f32, glow: f32) -> bool {
    let is_lit = night_sky > LIT_BRANCH * glow && abs(of_both) < night_sky - glow;
    return night_sky >= darkest_sky && !is_lit;
}

fn is_in_view(both: f32, of_both: f32, kept: f32, shown: f32) -> bool {
    return of_both + TAKEN_AWAY * max(kept, 0.0) >= shown * both;
}

@compute @workgroup_size(8, 8)
fn close_gap(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= strip.columns || id.y >= strip.rows {
        return;
    }
    let place = vec2(id.x, id.y + strip.top);
    let gap = gap_at(place);
    let here = vec2<i32>(place);
    let light_before = light_of(BEFORE, here.x, here.y);
    let light_after = light_of(AFTER, here.x, here.y);
    let night = in_night(gap.of_night, light_before, light_after);
    let at = (id.y * strip.columns + id.x) * 3;
    let least = brightness(vec3(trails[at], trails[at + 1], trails[at + 2])) + brightness(night);
    let light = whole_light(BEFORE, AFTER, place, gap.shifts.xy, gap.of_night);
    if !light.is_inside || brightness(light.light) <= least {
        return;
    }
    let later = whole_light(AFTER, BEFORE, place, gap.shifts.zw, gap.of_night.yx);
    if !later.is_inside {
        return;
    }
    let both = shared_light(light.light, later.light, gap.noise);
    let of_both = brightness(light_before) + brightness(light_after) + 2.0 * brightness(night);
    var is_sky = is_in_view(brightness(both), of_both, least, gap.shown);
    if gap.shown < HARDLY_SHOWN {
        let light = vec3(night_sky[at], night_sky[at + 1], night_sky[at + 2]);
        is_sky = is_open_sky(brightness(light), of_both, gap.darkest_sky, gap.glow);
    }
    if is_sky && brightness(both) > least {
        trails[at] = both.r - night.r;
        trails[at + 1] = both.g - night.g;
        trails[at + 2] = both.b - night.b;
    }
}
