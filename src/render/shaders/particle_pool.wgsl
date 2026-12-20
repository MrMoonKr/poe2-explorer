// The particles the card keeps from frame to frame (`effects::pool`): each slot's particle flown on from where the
// last frame left it, then given its size, colour and fade for its age from its emitter's and look's tables, and laid
// out as `particle_sort` and the flown cards read a particle. An empty slot gets the last run, so it sorts behind
// every particle, and no size.
// A particle that moves with its bones is placed on where they are this frame, from what its dice gave, and flown from
// its birth. `lay` then writes each sorted particle as an instance of its model, as `effects::sim::triangles` does.
#include "particle"
#include "particle_flight"

struct Record {
    // xyz where it starts, w when it was born.
    start: vec4<f32>,
    // xyz how it was sent, w its emitter.
    launch: vec4<f32>,
    // x its life in seconds (0 for an empty slot), y its size, z its roll at birth, w its spin a second.
    life: vec4<f32>,
    tint: vec4<f32>,
    // x its table, y where in the life size's variance it falls, z its seed, w how it faces.
    shape: vec4<f32>,
    // x atlas cells it plays over its life (0 none), y the look's flipbook cells (0 none), z the emitter's card size,
    // w its run.
    cells: vec4<f32>,
    // x its generation (the bits of a u32), y 1 when it stretches with its speed, z 1 when it moves with its bones.
    tag: vec4<f32>,
    // The rows its model is turned by.
    turn_x: vec4<f32>,
    turn_y: vec4<f32>,
    turn_z: vec4<f32>,
    // What its dice gave, for one that moves with its bones: x how far along the bones it starts, y how far out,
    // z its speed, w 1 with a velocity in the first bone's frame.
    dice: vec4<f32>,
    // xyz the way out from the bones.
    side: vec4<f32>,
    // xyz the offset in the first bone's frame.
    offset: vec4<f32>,
    // The turns of the way it is sent and of its velocity in the bone's frame: cosine and the way round (a cosine
    // above 1 for none).
    strays: vec4<f32>,
    // xyz its velocity in the first bone's frame.
    local: vec4<f32>,
}

struct State {
    // xyz where it is, w the time it was flown to.
    at: vec4<f32>,
    // xyz how fast it goes, w the generation of the particle it is (the bits of a u32).
    velocity: vec4<f32>,
}

struct Settings {
    // xyz the camera, w the time now.
    eye: vec4<f32>,
    // x slots, y emitters.
    count: vec4<u32>,
    // The way the camera looks: across, up and ahead.
    right: vec4<f32>,
    up: vec4<f32>,
    ahead: vec4<f32>,
}

const SAMPLES: u32 = 64u;
const ROW: u32 = 3u;
const EMPTY_RUN: f32 = 1.0e9;
// Vectors each emitter takes at the start of `holds`, as `effects::pool::HOLD` floats.
const HOLD: u32 = 4u;
// Floats an instance of a particle model takes, as `effects::sim::INSTANCE`.
const INSTANCE: u32 = 19u;

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> physics: array<Physics>;
@group(0) @binding(2) var<storage, read> records: array<Record>;
@group(0) @binding(3) var<storage, read_write> states: array<State>;
@group(0) @binding(4) var<storage, read> tables: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(6) var<storage, read_write> flights: array<Flight>;
// Each emitter's first bone (three rows, then x where its points start, y how many, z how it is placed on them),
// then the points.
@group(0) @binding(7) var<storage, read> holds: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read> order: array<u32>;
@group(0) @binding(9) var<storage, read_write> instances: array<f32>;
// Each slot's particle as a material's own compiled shader reads it (`effects::graph::template`'s `RenderParticle`).
@group(0) @binding(10) var<storage, read_write> renders: array<RenderParticle>;

struct RenderParticle {
    // xyz where it is, w its share of its life gone.
    position_phase: vec4<f32>,
    // xyz its card's half width, half height and depth, w its life in seconds.
    scale_duration: vec4<f32>,
    rotation: vec4<f32>,
    // xyz how fast it goes, w its seed.
    velocity_seed: vec4<f32>,
    colour: vec4<f32>,
    // x its roll, y how it faces, z its emitter's share of its life, w its run.
    card: vec4<f32>,
    // x its atlas cell, y its custom data, z its inverse mass, w its size.
    extra: vec4<f32>,
}

fn unit_or_up(a: vec3<f32>) -> vec3<f32> {
    let l = length(a);
    if (l < 1e-6) {
        return vec3<f32>(0.0, 0.0, -1.0);
    }
    return a / l;
}

fn point(first: u32, k: u32) -> vec3<f32> {
    return holds[settings.count.y * HOLD + first + k].xyz;
}

struct Along {
    at: vec3<f32>,
    way: vec3<f32>,
}

// The point `s` of the way along a run of points by length, and the way the run goes there.
fn along(first: u32, count: u32, s: f32) -> Along {
    if (count < 2u) {
        var at = vec3<f32>(0.0);
        if (count == 1u) {
            at = point(first, 0u);
        }
        return Along(at, vec3<f32>(0.0, 0.0, -1.0));
    }
    var total = 0.0;
    for (var i = 0u; i + 1u < count; i++) {
        total += distance(point(first, i + 1u), point(first, i));
    }
    var left = clamp(s, 0.0, 1.0) * total;
    for (var i = 0u; i + 1u < count; i++) {
        let d = point(first, i + 1u) - point(first, i);
        let l = length(d);
        if (left <= l || i + 2u == count) {
            var k = 0.0;
            if (l > 1e-6) {
                k = min(left / l, 1.0);
            }
            return Along(point(first, i) + d * k, unit_or_up(d));
        }
        left -= l;
    }
    return Along(point(first, 0u), vec3<f32>(0.0, 0.0, -1.0));
}

// `dir` turned by the angle whose cosine is `turn.x` the way round `turn.y`, keeping its length.
fn strayed(dir: vec3<f32>, turn: vec2<f32>) -> vec3<f32> {
    let len = length(dir);
    if (turn.x > 1.5 || len <= 1e-6) {
        return dir;
    }
    let d = dir / len;
    var hint = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(d.z) < 0.9) {
        hint = vec3<f32>(0.0, 0.0, 1.0);
    }
    let u = unit_or_up(cross(d, hint));
    let v = cross(d, u);
    let sine = sqrt(max(1.0 - turn.x * turn.x, 0.0));
    return (d * turn.x + u * (sine * cos(turn.y)) + v * (sine * sin(turn.y))) * len;
}

// Where a particle that moves with its bones starts this frame and how it is sent, as `effects::sim::placed` has it.
fn placed(r: Record, emitter: u32) -> Flown {
    let base = emitter * HOLD;
    let rows = mat3x3<f32>(holds[base].xyz, holds[base + 1u].xyz, holds[base + 2u].xyz);
    let points = holds[base + 3u];
    let first = u32(points.x + 0.5);
    let count = u32(points.y + 0.5);
    let how = i32(points.z + 0.5);
    var at = vec3<f32>(0.0);
    var dir = vec3<f32>(0.0, 0.0, -1.0);
    if (how == 2) {
        if (count > 0u) {
            at = point(first, 0u);
        }
        at += r.side.xyz * r.dice.y;
        dir = r.side.xyz;
    } else {
        let on = along(first, count, r.dice.x);
        at = on.at;
        if (how == 1) {
            dir = unit_or_up(cross(on.way, r.side.xyz));
            at += dir * r.dice.y;
        }
    }
    // A row vector carried by the rows: the columns of `rows` are the rows, so this is v·M.
    at += rows * r.offset.xyz;
    var sent = strayed(dir, r.strays.xy) * r.dice.z;
    if (r.dice.w > 0.5) {
        sent += strayed(rows * r.local.xyz, r.strays.zw);
    }
    return Flown(at, sent);
}

// Row `row` of table `table` at the share `f` of a life, between its two nearest samples.
fn sampled(table: u32, f: f32, row: u32) -> vec4<f32> {
    let x = clamp(f, 0.0, 1.0) * f32(SAMPLES - 1u);
    let i = min(u32(floor(x)), SAMPLES - 1u);
    let j = min(i + 1u, SAMPLES - 1u);
    let base = table * SAMPLES * ROW;
    return mix(tables[base + i * ROW + row], tables[base + j * ROW + row], x - f32(i));
}

@compute @workgroup_size(64)
fn advance(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= settings.count.x) {
        return;
    }
    let r = records[i];
    let now = settings.eye.w;
    if (r.life.x <= 0.0) {
        particles[i] = Particle(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, -1.0, EMPTY_RUN));
        flights[i] = Flight(vec4<f32>(0.0), vec4<f32>(0.0));
        renders[i] = RenderParticle(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, EMPTY_RUN), vec4<f32>(0.0));
        return;
    }
    let emitter = u32(r.launch.w + 0.5);
    let motion = physics[emitter];
    let generation = bitcast<u32>(r.tag.x);
    var start = r.start;
    var launch = r.launch;
    var s = states[i];
    if (r.tag.z > 0.5) {
        // On its bones as they are now, its lift kept in `start` and its velocity in the world in `launch`.
        let on = placed(r, emitter);
        start = vec4<f32>(on.at + r.start.xyz, r.start.w);
        launch = vec4<f32>(on.velocity + r.launch.xyz, r.launch.w);
        let flown = fly(start.xyz, launched(launch.xyz, motion), motion, start.w, max(now - start.w, 0.0));
        s = State(vec4<f32>(flown.at, now), vec4<f32>(flown.velocity, r.tag.x));
    } else {
        // A slot the card has not seen this particle in starts it from its birth.
        if (bitcast<u32>(s.velocity.w) != generation) {
            s = State(r.start, vec4<f32>(launched(r.launch.xyz, motion), r.tag.x));
        }
        let span = now - s.at.w;
        if (span > 0.0) {
            let flown = fly(s.at.xyz, s.velocity.xyz, motion, s.at.w, span);
            s = State(vec4<f32>(flown.at, now), vec4<f32>(flown.velocity, r.tag.x));
        }
    }
    states[i] = s;
    let age = max(now - r.start.w, 0.0);
    let f = clamp(age / r.life.x, 0.0, 1.0);
    let table = u32(r.shape.x + 0.5);
    let sizes = sampled(table, f, 0u);
    let colour = r.tint * sampled(table, f, 1u);
    let fade = sampled(table, f, 2u).x;
    let size = r.life.y * max(sizes.x + r.shape.y, 0.0);
    var stretch = sizes.w;
    if (r.tag.y > 0.5) {
        stretch = 1.0 + min(length(s.velocity.xyz) / 400.0, 2.0);
    }
    var half = vec2<f32>(size * sizes.y, size * sizes.z * stretch);
    if (half.x <= 1e-3 || colour.a * fade <= 1e-3) {
        half = vec2<f32>(0.0);
    }
    var cell = -1.0;
    if (r.cells.y > 0.0) {
        cell = min(floor(f * r.cells.y), r.cells.y - 1.0);
    } else if (r.cells.x > 0.0) {
        cell = floor(f * r.cells.x);
    }
    particles[i] = Particle(start, launch, vec4<f32>(half, r.life.z + r.life.w * age, r.shape.w), colour, vec4<f32>(fade, r.shape.z, cell, r.cells.w));
    flights[i] = Flight(vec4<f32>(s.at.xyz, distance(s.at.xyz, settings.eye.xyz)), vec4<f32>(s.velocity.xyz, 0.0));
    let roll = r.life.z + r.life.w * age;
    renders[i] = RenderParticle(
        vec4<f32>(s.at.xyz, f),
        vec4<f32>(half, half.x, r.life.x),
        vec4<f32>(0.0, 0.0, 0.0, 1.0),
        vec4<f32>(s.velocity.xyz, r.shape.z),
        vec4<f32>(colour.rgb, colour.a * fade),
        vec4<f32>(roll, r.shape.w, 0.0, r.cells.w),
        vec4<f32>(cell, 0.0, 1.0, size),
    );
}

// The `k`th particle in drawing order as an instance of its model: colour, fade, seed and cell, where it is, and the
// three axes its model's corners are carried along, its turn and size laid on the way the particle faces.
@compute @workgroup_size(64)
fn lay(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if (k >= settings.count.x) {
        return;
    }
    let i = order[k];
    let p = particles[i];
    let r = records[i];
    let centre = flights[i].centre.xyz;
    var x = vec3<f32>(0.0);
    var y = vec3<f32>(0.0);
    var size = vec3<f32>(0.0);
    if (p.card.x > 0.0 && r.cells.z > 0.0 && r.life.x > 0.0) {
        let c = cos(p.card.z);
        let sn = sin(p.card.z);
        let right = settings.right.xyz;
        let up = settings.up.xyz;
        x = right * c + up * sn;
        y = up * c - right * sn;
        let face = i32(p.card.w + 0.5);
        if (face == 2) {
            x = vec3<f32>(c, sn, 0.0);
            y = vec3<f32>(-sn, c, 0.0);
        } else if (face == 1) {
            let ahead = settings.ahead.xyz;
            let motion = flights[i].velocity.xyz;
            let flat = motion - ahead * dot(motion, ahead);
            if (length(flat) < 1e-3) {
                x = right;
                y = up;
            } else {
                y = normalize(flat);
                x = normalize(cross(ahead, y));
            }
        }
        // Its size along each axis: the card's halves undone by the card size, and the same for depth.
        let f = clamp(max(settings.eye.w - r.start.w, 0.0) / r.life.x, 0.0, 1.0);
        let table = u32(r.shape.x + 0.5);
        let depth = r.life.y * max(sampled(table, f, 0u).x + r.shape.y, 0.0) * sampled(table, f, 2u).y;
        size = vec3<f32>(p.card.x, p.card.y, depth) / r.cells.z;
    }
    let z = cross(x, y);
    let base = k * INSTANCE;
    instances[base] = p.colour.x;
    instances[base + 1u] = p.colour.y;
    instances[base + 2u] = p.colour.z;
    instances[base + 3u] = p.colour.w;
    instances[base + 4u] = p.extra.x;
    instances[base + 5u] = p.extra.y;
    instances[base + 6u] = p.extra.z;
    instances[base + 7u] = centre.x;
    instances[base + 8u] = centre.y;
    instances[base + 9u] = centre.z;
    let turns = array<vec3<f32>, 3>(r.turn_x.xyz, r.turn_y.xyz, r.turn_z.xyz);
    for (var a = 0u; a < 3u; a++) {
        let t = turns[a] * size;
        let axis = x * t.x + y * t.y + z * t.z;
        instances[base + 10u + a * 3u] = axis.x;
        instances[base + 11u + a * 3u] = axis.y;
        instances[base + 12u + a * 3u] = axis.z;
    }
}
