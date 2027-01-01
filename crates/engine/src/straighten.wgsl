// Turns a frame back on the graphics card if the camera had moved. It does the same as `straighten` in `processor.rs` and
// has to stay the same. A test compares the two pictures. The card works on a strip of rows at a time.

// `StraightenSettings` in `graphics_card.rs` has the same order.
struct Settings {
    // The size of the picture.
    columns: u32,
    height: u32,
    // The first row of the strip, and how many there are.
    top: u32,
    rows: u32,
    // The first row of `developed`. It has all rows that the strip needs.
    first_row: u32,
    // How many points of `shifts` are in each row.
    across: u32,
}

// So many points are from one of `shifts` to the next.
override APART: u32;

@group(0) @binding(0) var<uniform> strip: Settings;
// `Shifts` in `straighten.rs`: how far to the right and down the light of each of its points is.
@group(0) @binding(1) var<storage, read> shifts: array<vec2<f32>>;
// Red, green and blue for each point of the frame as it was taken.
@group(0) @binding(2) var<storage, read> developed: array<f32>;
// The same for each point of the strip.
@group(0) @binding(3) var<storage, read_write> straight: array<f32>;

fn shift_at(place: vec2<u32>) -> vec2<f32> {
    let first = place.y / APART * strip.across + place.x / APART;
    let between = vec2<f32>(place % APART) / f32(APART);
    let left = shifts[first] + (shifts[first + strip.across] - shifts[first]) * between.y;
    let right = shifts[first + 1] + (shifts[first + strip.across + 1] - shifts[first + 1]) * between.y;
    return left + (right - left) * between.x;
}

fn light_of(column: i32, row: i32) -> vec3<f32> {
    let x = u32(clamp(column, 0, i32(strip.columns) - 1));
    let y = u32(clamp(row, 0, i32(strip.height) - 1)) - strip.first_row;
    let at = (y * strip.columns + x) * 3;
    return vec3(developed[at], developed[at + 1], developed[at + 2]);
}

@compute @workgroup_size(8, 8)
fn straighten(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= strip.columns || id.y >= strip.rows {
        return;
    }
    let place = vec2(id.x, id.y + strip.top);
    let last = vec2(strip.columns, strip.height) - vec2(1);
    let shift = clamp(shift_at(place), -vec2<f32>(place), vec2<f32>(last - place));
    let first = vec2<i32>(place) + vec2<i32>(floor(shift));
    let across = weights(shift.x - floor(shift.x));
    let along = weights(shift.y - floor(shift.y));
    var sum = vec3(0.0);
    for (var down = 0; down < 4; down++) {
        for (var right = 0; right < 4; right++) {
            sum += along[down] * across[right] * light_of(first.x + right - 1, first.y + down - 1);
        }
    }
    let at = (id.y * strip.columns + id.x) * 3;
    straight[at] = sum.r;
    straight[at + 1] = sum.g;
    straight[at + 2] = sum.b;
}
