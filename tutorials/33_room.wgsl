struct Grid {
    minimum: vec4f,
    step: vec4f,
    shape_offset: vec4u,
}

struct Frame {
    camera: vec4f,
    forward: vec4f,
    right: vec4f,
    up: vec4f,
    light: vec4f,
    display: vec4f,   // Aspect, exposure (EV), indirect gain, cascade transition width.
    settings: vec4u,  // Display mode, estimator, ray count, thin partition enabled.
    options: vec4u,   // Probe visibility test, cascade blend, bake coarse, bake fine.
    coarse: Grid,
    fine: Grid,
}

struct Probe {
    mean: vec4f,  // RGB mean radiance, validity in W.
    mx: vec4f,
    my: vec4f,
    mz: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;

const PI = 3.14159265;
const TAU = 6.2831853;
const EPSILON = 0.003;
const ROOM_MIN = vec3f(-2.6, 0.0, -6.0);
const ROOM_MAX = vec3f(2.6, 3.1, 4.0);
const SHORT_BOX_MIN = vec3f(-0.68, 0.0, -2.65);
const SHORT_BOX_MAX = vec3f(0.42, 1.0, -1.55);
const TALL_BOX_MIN = vec3f(0.78, 0.0, -4.65);
const TALL_BOX_MAX = vec3f(1.83, 1.55, -3.6);
const WALL_MIN = vec3f(-1.9, 0.0, -1.05);
const WALL_MAX = vec3f(-0.25, 1.65, -0.9);

struct Hit {
    distance: f32,
    normal: vec3f,
    albedo: vec3f,
}

fn plane(origin: vec3f, direction: vec3f, position: vec3f, normal: vec3f, color: vec3f, hit: Hit) -> Hit {
    let alignment = dot(direction, normal);
    if abs(alignment) < 0.00001 { return hit; }
    let distance = dot(position - origin, normal) / alignment;
    let point = origin + direction * distance;
    if distance > EPSILON && distance < hit.distance &&
        all(point >= ROOM_MIN - vec3f(EPSILON)) && all(point <= ROOM_MAX + vec3f(EPSILON)) {
        return Hit(distance, normal, color);
    }
    return hit;
}

fn cube(origin: vec3f, direction: vec3f, low: vec3f, high: vec3f, hit: Hit) -> Hit {
    var entry = -1000.0;
    var exit = hit.distance;
    var normal = vec3f(0);
    for (var axis = 0u; axis < 3u; axis++) {
        let component = direction[axis];
        if abs(component) < 0.00001 {
            if origin[axis] < low[axis] || origin[axis] > high[axis] { return hit; }
        } else {
            let a = (low[axis] - origin[axis]) / component;
            let b = (high[axis] - origin[axis]) / component;
            if min(a, b) > entry {
                entry = min(a, b);
                normal = vec3f(0);
                normal[axis] = -sign(component);
            }
            exit = min(exit, max(a, b));
        }
    }
    if entry > EPSILON && entry < hit.distance && entry <= exit {
        return Hit(entry, normal, vec3f(0.72, 0.69, 0.62));
    }
    return hit;
}

fn trace(origin: vec3f, direction: vec3f, maximum: f32) -> Hit {
    var hit = Hit(maximum, vec3f(0), vec3f(0));
    hit = plane(origin, direction, ROOM_MIN, vec3f(1, 0, 0), vec3f(0.82, 0.075, 0.045), hit);
    hit = plane(origin, direction, ROOM_MAX, vec3f(-1, 0, 0), vec3f(0.058, 0.56, 0.13), hit);
    hit = plane(origin, direction, ROOM_MIN, vec3f(0, 1, 0), vec3f(0.78), hit);
    hit = plane(origin, direction, ROOM_MAX, vec3f(0, -1, 0), vec3f(0.70), hit);
    hit = plane(origin, direction, ROOM_MIN, vec3f(0, 0, 1), vec3f(0.68), hit);
    hit = cube(origin, direction, SHORT_BOX_MIN, SHORT_BOX_MAX, hit);
    hit = cube(origin, direction, TALL_BOX_MIN, TALL_BOX_MAX, hit);
    if frame.settings.w != 0u {
        hit = cube(origin, direction, WALL_MIN, WALL_MAX, hit);
    }
    return hit;
}

fn inside(position: vec3f, low: vec3f, high: vec3f) -> bool {
    return all(position > low - vec3f(EPSILON)) && all(position < high + vec3f(EPSILON));
}

fn occupied(position: vec3f) -> bool {
    return inside(position, SHORT_BOX_MIN, SHORT_BOX_MAX) || inside(position, TALL_BOX_MIN, TALL_BOX_MAX)
        || (frame.settings.w != 0u && inside(position, WALL_MIN, WALL_MAX));
}

fn direct_radiance(position: vec3f, hit: Hit) -> vec3f {
    let to_light = frame.light.xyz - position;
    let distance = length(to_light);
    let direction = to_light / max(distance, EPSILON);
    let cosine = max(dot(hit.normal, direction), 0.0);
    if cosine == 0.0 { return vec3f(0); }
    let blocker = trace(position + hit.normal * EPSILON * 2.0, direction, distance - EPSILON * 3.0);
    if any(blocker.normal != vec3f(0)) { return vec3f(0); }
    return hit.albedo * vec3f(1, 0.95, 0.84) * (frame.light.w * cosine / (PI * max(distance * distance, 0.02)));
}

fn find_light(origin: vec3f, direction: vec3f) -> vec3f {
    let hit = trace(origin, direction, 30.0);
    if all(hit.normal == vec3f(0)) { return vec3f(0); }
    return direct_radiance(origin + hit.distance * direction, hit);
}

fn angle(index: u32) -> f32 {
    return TAU * f32(reverseBits(index)) * (1.0 / 4294967296.0);
}
