// Stacks developed frames on the graphics card. Each function does the same as one in `processor.rs` or `coarse.rs`
// and has to stay the same. A test compares the two pictures. The card works on a strip of rows at a time.

// `StackSettings` in `graphics_card.rs` has the same order.
struct Settings {
    // The first row of the strip, and its size.
    top: u32,
    columns: u32,
    rows: u32,
    // The squares of `shares`: how many there are, and how many points wide and high each is.
    squares_across: u32,
    squares_down: u32,
    square: u32,
    // The cells of `stars`: how many there are, and how many points wide and high each is. That is 0 if all light
    // counts.
    cells_across: u32,
    cells_down: u32,
    cell: u32,
    // 1 for the first frame, which is brighter than nothing.
    is_first: u32,
}

@group(0) @binding(0) var<uniform> strip: Settings;
// `Share` in `balance.rs`: six numbers for each square.
@group(0) @binding(1) var<storage, read> shares: array<f32>;
// Four cells in each number.
@group(0) @binding(2) var<storage, read> stars: array<u32>;
// Red, green and blue for each point of the strip.
@group(0) @binding(3) var<storage, read> developed: array<f32>;
@group(0) @binding(4) var<storage, read_write> night: array<f32>;
@group(0) @binding(5) var<storage, read_write> trails: array<f32>;

struct Share {
    frame: f32,
    glow: vec3<f32>,
    night: f32,
    only_stars: f32,
}

fn one_share(square: vec2<u32>) -> Share {
    let at = (square.y * strip.squares_across + square.x) * 6;
    let glow = vec3(shares[at + 1], shares[at + 2], shares[at + 3]);
    return Share(shares[at], glow, shares[at + 4], shares[at + 5]);
}

fn blend(a: Share, b: Share, share: f32) -> Share {
    return Share(
        a.frame + (b.frame - a.frame) * share,
        a.glow + (b.glow - a.glow) * share,
        a.night + (b.night - a.night) * share,
        a.only_stars + (b.only_stars - a.only_stars) * share,
    );
}

fn share_at(place: vec2<u32>) -> Share {
    let last = vec2(strip.squares_across, strip.squares_down) - 1;
    let at = clamp((vec2<f32>(place) + 0.5) / f32(strip.square) - 0.5, vec2(0.0), vec2<f32>(last));
    let first = vec2<u32>(at);
    let second = min(first + 1, last);
    let between = at - vec2<f32>(first);
    let above = blend(one_share(first), one_share(vec2(second.x, first.y)), between.x);
    let below = blend(one_share(vec2(first.x, second.y)), one_share(second), between.x);
    return blend(above, below, between.y);
}

// How much of the light at a place belongs to a star.
fn of_star(place: vec2<u32>) -> f32 {
    if strip.cell == 0 {
        return 1.0;
    }
    let cell = min(place / strip.cell, vec2(strip.cells_across, strip.cells_down) - 1);
    let number = cell.y * strip.cells_across + cell.x;
    return f32((stars[number / 4] >> (number % 4 * 8)) & 0xff) / 255.0;
}

fn brightness(light: vec3<f32>) -> f32 {
    return dot(light, vec3(0.2126, 0.7152, 0.0722));
}

fn is_in_strip(place: vec2<u32>) -> bool {
    return place.x < strip.columns && place.y < strip.rows;
}

@compute @workgroup_size(8, 8)
fn add_to_night(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let at = (id.y * strip.columns + id.x) * 3;
    let share = share_at(vec2(id.x, id.y + strip.top));
    let light = share.frame * vec3(developed[at], developed[at + 1], developed[at + 2]) - share.glow;
    night[at] += light.r;
    night[at + 1] += light.g;
    night[at + 2] += light.b;
}

@compute @workgroup_size(8, 8)
fn keep_brightest(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let at = (id.y * strip.columns + id.x) * 3;
    let place = vec2(id.x, id.y + strip.top);
    let share = share_at(place);
    let counts = 1 - share.only_stars * (1 - of_star(place));
    let light = counts * (share.frame * vec3(developed[at], developed[at + 1], developed[at + 2])
        - share.glow
        - share.night * vec3(night[at], night[at + 1], night[at + 2]));
    let kept = vec3(trails[at], trails[at + 1], trails[at + 2]);
    if strip.is_first == 1 || brightness(light) > brightness(kept) {
        trails[at] = light.r;
        trails[at + 1] = light.g;
        trails[at + 2] = light.b;
    }
}
