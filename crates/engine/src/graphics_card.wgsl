// Develops and stacks frames on the graphics card. Each function does the same as one on the processor and
// has to stay the same: `raw.rs`, `cut_off.rs`, `demosaic.rs`, `photo.rs` and `processor.rs` say why they
// do what they do. A test compares the two pictures.
//
// The card works on a strip of rows at a time. While a RAW frame is developed, a strip has a margin on all
// four sides, because demosaicing looks at the points around each point.

override MARGIN: u32;
// The number of depths at the start of `cut_off`.
override DEPTHS: u32;
// The rows and columns in one block of `cut_off`, counting photosites of one colour.
override BLOCK: u32;
// See `demosaic.rs`.
override NOISE: f32;
override DARK: f32;

// What is different for each frame and each strip. `Settings` in `graphics_card.rs` has the same order.
struct Settings {
    // The frame in its file.
    width: u32,
    height: u32,
    values_per_point: u32,
    // After how many rows and columns the levels start again.
    level_rows: u32,
    level_columns: u32,
    // The part of the frame that this strip is for, without the margin.
    left: u32,
    top: u32,
    columns: u32,
    rows: u32,
    // The colour of each photosite, 0 to 2, for six rows of six.
    pattern: array<vec4<u32>, 9>,
    // For each photosite of two by two: where its shares of zeros start in `cut_off`, how many blocks there
    // are across and down, and the noise, as the bits of a float. Without noise there is nothing to undo.
    zeros: array<vec4<u32>, 4>,
    to_srgb: array<vec4<f32>, 3>,
}

@group(0) @binding(0) var<uniform> strip: Settings;
// The frame's values, two in each number.
@group(0) @binding(1) var<storage, read> values: array<u32>;
// Black level and strength.
@group(0) @binding(2) var<storage, read> levels: array<vec2<f32>>;
@group(0) @binding(3) var<storage, read> cut_off: array<f32>;
// The light of every value on the sRGB curve.
@group(0) @binding(4) var<storage, read> srgb_light: array<f32>;
// Five numbers for each point of the strip, its margin included: first all of the first kind, then all of
// the second, and so on.
@group(0) @binding(5) var<storage, read_write> planes: array<f32>;
// Red, green and blue for each point of the strip, without a margin.
@group(0) @binding(6) var<storage, read_write> developed: array<f32>;
@group(0) @binding(7) var<storage, read_write> stack: array<f32>;

// The planes. The first is what the photosites recorded, as light.
const UPRIGHT: u32 = 1;
const RED: u32 = 2;
const GREEN: u32 = 3;
const BLUE: u32 = 4;

fn value_at(at: u32) -> u32 {
    return (values[at / 2] >> (at % 2 * 16)) & 0xffff;
}

fn to_srgb(light: vec3<f32>) -> vec3<f32> {
    return vec3(
        dot(strip.to_srgb[0].xyz, light),
        dot(strip.to_srgb[1].xyz, light),
        dot(strip.to_srgb[2].xyz, light),
    );
}

fn set_developed(place: vec2<u32>, light: vec3<f32>) {
    let at = (place.y * strip.columns + place.x) * 3;
    developed[at] = light.r;
    developed[at + 1] = light.g;
    developed[at + 2] = light.b;
}

fn is_in_strip(place: vec2<u32>) -> bool {
    return place.x < strip.columns && place.y < strip.rows;
}

// The rest of this file is in the order it runs in. First, frames that need no demosaicing.

@compute @workgroup_size(8, 8)
fn develop_finished(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let at = ((strip.top + id.y) * strip.width + strip.left + id.x) * strip.values_per_point;
    var light = vec3(
        srgb_light[value_at(at)],
        srgb_light[value_at(at + 1)],
        srgb_light[value_at(at + 2)],
    );
    if strip.values_per_point == 4 {
        light *= f32(value_at(at + 3)) / 65535;
    }
    set_developed(id.xy, light);
}

@compute @workgroup_size(8, 8)
fn develop_all_colours(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let row = strip.top + id.y;
    let column = strip.left + id.x;
    let at = (row * strip.width + column) * strip.values_per_point;
    let level = (row % strip.level_rows * strip.level_columns + column % strip.level_columns) * 3;
    set_developed(id.xy, to_srgb(vec3(
        light_of(value_at(at), levels[level]),
        light_of(value_at(at + 1), levels[level + 1]),
        light_of(value_at(at + 2), levels[level + 2]),
    )));
}

fn light_of(value: u32, level: vec2<f32>) -> f32 {
    return min((f32(value) - level.x) * level.y, 1);
}

// Everything from here to `finish` works on a strip with its margin.

fn strip_width() -> u32 {
    return strip.columns + 2 * MARGIN;
}

fn plane(number: u32) -> u32 {
    return number * strip_width() * (strip.rows + 2 * MARGIN);
}

// Whether a place is at least this far away from the edge of the strip.
fn is_inside(place: vec2<u32>, margin: u32) -> bool {
    let end = vec2(strip.columns, strip.rows) + 2 * MARGIN - margin;
    return all(place >= vec2(margin)) && all(place < end);
}

// The row or column of the frame for one of the strip.
fn mirror(place: u32, size: u32) -> u32 {
    let period = 2 * (size - 1);
    let inside = (place + period * MARGIN - MARGIN) % period;
    return min(inside, period - inside);
}

// The colour of the photosite at a place in the strip. The margin doesn't change it as long as it is even
// for a pattern of two by two. For one of six by six, `at` is a place in the frame.
fn colour_at(at: vec2<u32>) -> u32 {
    let number = at.y % 6 * 6 + at.x % 6;
    return strip.pattern[number / 4][number % 4];
}

fn bayer_colour_at(place: vec2<u32>) -> u32 {
    return colour_at(place + vec2(strip.left, strip.top));
}

@compute @workgroup_size(8, 8)
fn take_off_black(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, 0) {
        return;
    }
    let column = mirror(strip.left + id.x, strip.width);
    let row = mirror(strip.top + id.y, strip.height);
    let value = value_at(row * strip.width + column);
    let level = row % strip.level_rows * strip.level_columns + column % strip.level_columns;
    var light = light_of(value, levels[level]);
    if value == 0 {
        let zeros = strip.zeros[row % 2 * 2 + column % 2];
        let noise = bitcast<f32>(zeros.w);
        if noise > 0 {
            light = -noise * depth(share_of_zeros(zeros.xyz, row / 2, column / 2));
        }
    }
    planes[id.y * strip_width() + id.x] = light;
}

fn blend(a: f32, b: f32, share: f32) -> f32 {
    return a + (b - a) * share;
}

fn depth(share: f32) -> f32 {
    let place = share * f32(DEPTHS - 1);
    let first = min(u32(place), DEPTHS - 2);
    return blend(cut_off[first], cut_off[first + 1], place - f32(first));
}

fn share_of_zeros(zeros: vec3<u32>, row: u32, column: u32) -> f32 {
    let blocks = zeros.yz;
    let place = clamp(
        (vec2(f32(column), f32(row)) + 0.5) / f32(BLOCK) - 0.5,
        vec2(0.0),
        vec2<f32>(blocks) - 1,
    );
    let first = vec2<u32>(place);
    let second = min(first + 1, blocks - 1);
    let between = place - vec2<f32>(first);
    let above = zeros.x + first.y * blocks.x;
    let below = zeros.x + second.y * blocks.x;
    return blend(
        blend(cut_off[above + first.x], cut_off[above + second.x], between.x),
        blend(cut_off[below + first.x], cut_off[below + second.x], between.x),
        between.y,
    );
}

fn change(at: u32, step: u32) -> f32 {
    let nearest = planes[at - step] + planes[at + step];
    let next = planes[at - 2 * step] + planes[at + 2 * step];
    let furthest = planes[at - 3 * step] + planes[at + 3 * step];
    let change = furthest - nearest - 3 * next + 6 * planes[at];
    return change * change;
}

fn changes_along(at: u32, step: u32) -> f32 {
    return change(at - step, step) + change(at, step) + change(at + step, step);
}

@compute @workgroup_size(8, 8)
fn find_directions(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, 4) {
        return;
    }
    let at = id.y * strip_width() + id.x;
    let calm = 50 * NOISE * NOISE;
    let upright = changes_along(at, strip_width());
    let sideways = changes_along(at, 1);
    planes[plane(UPRIGHT) + at] = (upright + calm) / (upright + sideways + 2 * calm);
}

fn strength(here: f32, there: f32) -> f32 {
    return clamp((max(here, 0) + DARK) / (max(there, 0) + DARK), 0.25, 4.0);
}

fn green_along(at: u32, step: u32) -> f32 {
    let here = planes[at];
    let b4 = planes[at - 4 * step];
    let b3 = planes[at - 3 * step];
    let b2 = planes[at - 2 * step];
    let b1 = planes[at - step];
    let a1 = planes[at + step];
    let a2 = planes[at + 2 * step];
    let a3 = planes[at + 3 * step];
    let a4 = planes[at + 4 * step];
    let across = abs(b1 - a1) + NOISE;
    let before = across + abs(here - b2) + abs(b1 - b3) + abs(b2 - b4);
    let after = across + abs(here - a2) + abs(a1 - a3) + abs(a2 - a4);
    let from_before = b1 + (here - b2) / 2 * strength(b1, (here + b2) / 2);
    let from_after = a1 + (here - a2) / 2 * strength(a1, (here + a2) / 2);
    return (after * from_before + before * from_after) / (before + after);
}

@compute @workgroup_size(8, 8)
fn add_green(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, 5) {
        return;
    }
    let down = strip_width();
    let at = id.y * down + id.x;
    if bayer_colour_at(id.xy) == 1 {
        planes[plane(GREEN) + at] = planes[at];
        return;
    }
    let directions = plane(UPRIGHT) + at;
    let here = planes[directions];
    let around = (planes[directions - down - 1]
        + planes[directions - down + 1]
        + planes[directions + down - 1]
        + planes[directions + down + 1]) / 4;
    let upright = select(here, around, abs(here - 0.5) < abs(around - 0.5));
    planes[plane(GREEN) + at] = upright * green_along(at, 1) + (1 - upright) * green_along(at, down);
}

fn from_neighbours(at: u32, neighbours: vec4<u32>, from_plane: u32) -> f32 {
    let green = plane(GREEN);
    let colours = planes[from_plane + neighbours.x]
        + planes[from_plane + neighbours.y]
        + planes[from_plane + neighbours.z]
        + planes[from_plane + neighbours.w];
    let greens = planes[green + neighbours.x]
        + planes[green + neighbours.y]
        + planes[green + neighbours.z]
        + planes[green + neighbours.w];
    let here = planes[green + at];
    let around = greens / 4;
    return here + (colours / 4 - around) * strength(here, around);
}

@compute @workgroup_size(8, 8)
fn add_red_and_blue_from_corners(@builtin(global_invocation_id) id: vec3<u32>) {
    let recorded = bayer_colour_at(id.xy);
    if !is_inside(id.xy, 6) || recorded == 1 {
        return;
    }
    let down = strip_width();
    let at = id.y * down + id.x;
    let corners = vec4(at - down - 1, at - down + 1, at + down - 1, at + down + 1);
    let other = from_neighbours(at, corners, 0);
    if recorded == 0 {
        planes[plane(RED) + at] = planes[at];
        planes[plane(BLUE) + at] = other;
    } else {
        planes[plane(BLUE) + at] = planes[at];
        planes[plane(RED) + at] = other;
    }
}

@compute @workgroup_size(8, 8)
fn add_red_and_blue_from_sides(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, 7) || bayer_colour_at(id.xy) != 1 {
        return;
    }
    let down = strip_width();
    let at = id.y * down + id.x;
    let sides = vec4(at - down, at - 1, at + 1, at + down);
    planes[plane(RED) + at] = from_neighbours(at, sides, plane(RED));
    planes[plane(BLUE) + at] = from_neighbours(at, sides, plane(BLUE));
}

// Fujifilm's pattern. The margin is only there to have the points around the strip: nothing is taken from
// beyond the edge of the frame.

struct Near {
    colour: f32,
    green: f32,
}

// The average around a place of the recorded light of one colour, and of green in the same places.
fn near(id: vec2<u32>, colour: u32) -> Near {
    const REACH: i32 = 2;
    var sum = Near(0, 0);
    var weights = 0.0;
    for (var down = -REACH; down <= REACH; down++) {
        for (var right = -REACH; right <= REACH; right++) {
            let place = vec2<i32>(id) + vec2(right, down);
            let in_frame = place + vec2<i32>(vec2(strip.left, strip.top)) - i32(MARGIN);
            let is_there = all(in_frame >= vec2(0))
                && all(in_frame < vec2<i32>(vec2(strip.width, strip.height)));
            if (down == 0 && right == 0) || !is_there || colour_at(vec2<u32>(in_frame)) != colour {
                continue;
            }
            let away = down * down + right * right;
            let weight = 1 / f32(away * away);
            let at = u32(place.y) * strip_width() + u32(place.x);
            sum.colour += weight * planes[at];
            sum.green += weight * planes[plane(GREEN) + at];
            weights += weight;
        }
    }
    return Near(sum.colour / weights, sum.green / weights);
}

fn x_trans_colour_at(id: vec2<u32>) -> u32 {
    return colour_at(id + vec2(strip.left, strip.top) - MARGIN);
}

fn is_in_frame(id: vec2<u32>) -> bool {
    let place = id + vec2(strip.left, strip.top);
    return all(place >= vec2(MARGIN)) && all(place < vec2(strip.width, strip.height) + MARGIN);
}

@compute @workgroup_size(8, 8)
fn add_x_trans_green(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, 4) || !is_in_frame(id.xy) {
        return;
    }
    let at = id.y * strip_width() + id.x;
    let recorded = x_trans_colour_at(id.xy);
    var green = planes[at];
    if recorded != 1 {
        let peak = planes[at] - near(id.xy, recorded).colour;
        green = near(id.xy, 1).colour + peak / 2;
    }
    planes[plane(GREEN) + at] = green;
}

@compute @workgroup_size(8, 8)
fn add_x_trans_red_and_blue(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_inside(id.xy, MARGIN) {
        return;
    }
    let at = id.y * strip_width() + id.x;
    let recorded = x_trans_colour_at(id.xy);
    let green = planes[plane(GREEN) + at];
    for (var colour = 0u; colour < 3; colour += 2) {
        var light = planes[at];
        if colour != recorded {
            let around = near(id.xy, colour);
            light = green + (around.colour - around.green) * strength(green, around.green);
        }
        planes[plane(RED + colour) + at] = light;
    }
}

@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let at = (id.y + MARGIN) * strip_width() + id.x + MARGIN;
    let light = vec3(
        planes[plane(RED) + at],
        planes[plane(GREEN) + at],
        planes[plane(BLUE) + at],
    );
    set_developed(id.xy, to_srgb(light));
}

// Then the stack.

fn brightness(light: vec3<f32>) -> f32 {
    return dot(light, vec3(0.2126, 0.7152, 0.0722));
}

@compute @workgroup_size(8, 8)
fn keep_brightest(@builtin(global_invocation_id) id: vec3<u32>) {
    if !is_in_strip(id.xy) {
        return;
    }
    let at = (id.y * strip.columns + id.x) * 3;
    let light = vec3(developed[at], developed[at + 1], developed[at + 2]);
    let kept = vec3(stack[at], stack[at + 1], stack[at + 2]);
    if brightness(light) > brightness(kept) {
        stack[at] = light.r;
        stack[at + 1] = light.g;
        stack[at + 2] = light.b;
    }
}
