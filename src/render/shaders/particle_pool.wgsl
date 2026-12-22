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
    // x its generation (the bits of a u32), y 1 when it stretches with its speed, z 1 when it moves with its bones,
    // w its emitter's lock bits (the engine's `PARTICLE_LOCK_FLAG_*`), as a whole number.
    tag: vec4<f32>,
    // The rows its model is turned by; turn_x.w its custom flags (bit n the engine's CustomFlag<n>), a whole number.
    turn_x: vec4<f32>,
    // turn_y.w how the look's flipbook plays, as `effects::look::flipbook_cell` reads it.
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

// The cell of a flipbook of `count` cells, by `play`: 0 once over life, above 0 that many times over life, looping, below 0
// by the clock from a start the seed picks. As `effects::look::flipbook_cell`.
fn flipbook_cell(play: f32, count: f32, f: f32, now: f32, seed: f32) -> f32 {
    let n = max(count, 1.0);
    if (play > 0.0) {
        let k = floor(f * play * n);
        return k - floor(k / n) * n;
    }
    if (play < 0.0) {
        let k = floor((now * -play + seed) * n);
        return k - floor(k / n) * n;
    }
    return clamp(floor(f * n), 0.0, n - 1.0);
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
const INSTANCE: u32 = 20u;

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
// Each particle again as the engine's `ParticleData` (commondeclarations.inc), ENGINE_WORDS words each, for the compiled
// graphs that read a particle other than their own (`ReadParticleGroupAtOffset`, the next one along a group's chain).
@group(0) @binding(11) var<storage, read_write> engine_particles: array<u32>;
const ENGINE_WORDS: u32 = 28u;

// `v` as a half's bits, rounded to nearest (as `graph_draw::half`; `pack2x16float` would need a capability naga's
// plain validation does not give).
fn half_bits(v: f32) -> u32 {
    let bits = bitcast<u32>(v);
    let sign = (bits >> 16u) & 0x8000u;
    let exp = i32((bits >> 23u) & 0xffu);
    let mant = bits & 0x7fffffu;
    if (exp == 0xff) {
        return sign | 0x7c00u | select(0u, 0x200u, mant != 0u);
    }
    let e = exp - 127 + 15;
    if (e >= 0x1f) {
        return sign | 0x7c00u;
    }
    if (e <= 0) {
        if (e < -10) {
            return sign;
        }
        let m = (mant | 0x800000u) >> u32(1 - e);
        return sign | ((m + 0x1000u) >> 13u);
    }
    return sign | ((u32(e) << 10u | mant >> 13u) + ((mant >> 12u) & 1u));
}

// Two halves in a word, `v.x` in the low half.
fn pack_halves(v: vec2<f32>) -> u32 {
    return half_bits(v.x) | (half_bits(v.y) << 16u);
}

// Writes particle `i` as the engine keeps it: halves where it packs them, `UnpackHalf` reading a word's high half.
fn write_engine(i: u32, p: RenderParticle) {
    let at = i * ENGINE_WORDS;
    engine_particles[at + 0u] = pack_halves(p.colour.xy);
    engine_particles[at + 1u] = pack_halves(p.colour.zw);
    engine_particles[at + 2u] = pack_halves(vec2<f32>(p.extra.w, p.extra.z)); // size_mass
    engine_particles[at + 3u] = 0u; // emitter_uid
    engine_particles[at + 4u] = bitcast<u32>(p.position_phase.x);
    engine_particles[at + 5u] = bitcast<u32>(p.position_phase.y);
    engine_particles[at + 6u] = bitcast<u32>(p.position_phase.z);
    engine_particles[at + 7u] = bitcast<u32>(p.position_phase.w);
    engine_particles[at + 8u] = bitcast<u32>(p.model.x);
    engine_particles[at + 9u] = bitcast<u32>(p.model.y);
    engine_particles[at + 10u] = bitcast<u32>(p.model.z);
    engine_particles[at + 11u] = 0u; // bone_frac
    engine_particles[at + 12u] = pack_halves(p.velocity_seed.xy);
    // Its last speed in the high half, its flags in the low: its custom flags from PARTICLE_FLAG_CUSTOM_FLAG_0 (0x1000) on.
    let flags = (u32(p.along.w + 0.5) & 0xfu) << 12u;
    engine_particles[at + 13u] = (pack_halves(vec2<f32>(0.0, p.velocity_seed.z)) & 0xffff0000u) | flags;
    engine_particles[at + 14u] = bitcast<u32>(p.extra.y); // custom_data
    engine_particles[at + 15u] = 0u; // kinematic_velocity
    // Angular velocity none, its seed in w.
    engine_particles[at + 16u] = 0u;
    engine_particles[at + 17u] = pack_halves(vec2<f32>(0.0, p.velocity_seed.w));
    engine_particles[at + 18u] = 0u; // spawn_uvs
    engine_particles[at + 19u] = pack_halves(vec2<f32>(p.card.z, 0.0)); // emitter_phase
    // The model's scale is all in `scale`: one in the uniform scale, no bone.
    engine_particles[at + 20u] = pack_halves(vec2<f32>(1.0, 1.0));
    engine_particles[at + 21u] = pack_halves(vec2<f32>(1.0, 0.0));
    engine_particles[at + 22u] = pack_halves(p.along.xy);
    engine_particles[at + 23u] = pack_halves(vec2<f32>(p.along.z, 0.0));
    engine_particles[at + 24u] = bitcast<u32>(p.rotation.x);
    engine_particles[at + 25u] = bitcast<u32>(p.rotation.y);
    engine_particles[at + 26u] = bitcast<u32>(p.rotation.z);
    engine_particles[at + 27u] = bitcast<u32>(p.rotation.w);
}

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
    // xyz the way it goes along its emitter's shape, w its custom flags (bit n the engine's CustomFlag<n>).
    along: vec4<f32>,
    // xyz its scale as a model's, a multiple of the model's own size, with its emitter's locks laid on.
    model: vec4<f32>,
}

// The engine's lock bits that size a particle by the length of its bone.
const LOCK_SCALE_X_BONE: u32 = 0x200u;
const LOCK_SCALE_Y_BONE: u32 = 0x800u;
const LOCK_SCALE_Z_BONE: u32 = 0x2000u;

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
    // How long the bone it falls on is, and how far along that bone it falls.
    bone: f32,
    frac: f32,
}

// The point `s` of the way along a run of points by length, and the way the run goes there.
fn along(first: u32, count: u32, s: f32) -> Along {
    if (count < 2u) {
        var at = vec3<f32>(0.0);
        if (count == 1u) {
            at = point(first, 0u);
        }
        return Along(at, vec3<f32>(0.0, 0.0, -1.0), 0.0, 0.0);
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
            return Along(point(first, i) + d * k, unit_or_up(d), l, k);
        }
        left -= l;
    }
    return Along(point(first, 0u), vec3<f32>(0.0, 0.0, -1.0), 0.0, 0.0);
}

// The turn whose matrix has these columns, as a quaternion.
fn quat_of(m: mat3x3<f32>) -> vec4<f32> {
    let t = m[0].x + m[1].y + m[2].z;
    if (t > 0.0) {
        let s = sqrt(t + 1.0) * 2.0;
        return vec4<f32>((m[1].z - m[2].y) / s, (m[2].x - m[0].z) / s, (m[0].y - m[1].x) / s, 0.25 * s);
    }
    if (m[0].x > m[1].y && m[0].x > m[2].z) {
        let s = sqrt(1.0 + m[0].x - m[1].y - m[2].z) * 2.0;
        return vec4<f32>(0.25 * s, (m[1].x + m[0].y) / s, (m[2].x + m[0].z) / s, (m[1].z - m[2].y) / s);
    }
    if (m[1].y > m[2].z) {
        let s = sqrt(1.0 + m[1].y - m[0].x - m[2].z) * 2.0;
        return vec4<f32>((m[1].x + m[0].y) / s, 0.25 * s, (m[2].y + m[1].z) / s, (m[2].x - m[0].z) / s);
    }
    let s = sqrt(1.0 + m[2].z - m[0].x - m[1].y) * 2.0;
    return vec4<f32>((m[2].x + m[0].z) / s, (m[2].y + m[1].z) / s, 0.25 * s, (m[0].y - m[1].x) / s);
}

fn quat_mul(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz), a.w * b.w - dot(a.xyz, b.xyz));
}

// Where a particle that moves with its bones falls on them this frame: the point and the bone, as `placed` finds it.
fn on_bones(r: Record, emitter: u32) -> Along {
    let points = holds[emitter * HOLD + 3u];
    let first = u32(points.x + 0.5);
    let count = u32(points.y + 0.5);
    if (i32(points.z + 0.5) == 2) {
        return along(first, min(count, 1u), 0.0);
    }
    return along(first, count, r.dice.x);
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
        particles[i] = Particle(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, -1.0, EMPTY_RUN), vec4<f32>(0.0));
        flights[i] = Flight(vec4<f32>(0.0), vec4<f32>(0.0));
        renders[i] = RenderParticle(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, EMPTY_RUN), vec4<f32>(0.0), vec4<f32>(0.0, 0.0, -1.0, 0.0), vec4<f32>(0.0));
        write_engine(i, renders[i]);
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
        cell = flipbook_cell(r.turn_y.w, r.cells.y, f, now, r.shape.z);
    } else if (r.cells.x > 0.0) {
        cell = floor(f * r.cells.x);
    }
    particles[i] = Particle(start, launch, vec4<f32>(half, r.life.z + r.life.w * age, r.shape.w), colour, vec4<f32>(fade, r.shape.z, cell, r.cells.w), vec4<f32>(f, 0.0, 0.0, 0.0));
    flights[i] = Flight(vec4<f32>(s.at.xyz, distance(s.at.xyz, settings.eye.xyz)), vec4<f32>(s.velocity.xyz, 0.0));
    let roll = r.life.z + r.life.w * age;
    // As a model: its size along each axis, the card's halves undone by the card size and the same for depth, then
    // the emitter's bone locks, which size it by the length of its bone from where it falls on it, as the engine's
    // `ParticleLockScale` (its emitter's own scale being one here).
    var model = vec3<f32>(0.0);
    var way = unit_or_up(s.velocity.xyz);
    if (r.cells.z > 0.0 && half.x > 0.0) {
        model = vec3<f32>(half.x, half.y, size * sampled(table, f, 2u).y) / r.cells.z;
    }
    if (r.tag.z > 0.5) {
        let on = on_bones(r, emitter);
        way = on.way;
        let locks = u32(r.tag.w + 0.5);
        let bone = 0.01 * on.bone * (1.0 - on.frac);
        if ((locks & LOCK_SCALE_X_BONE) != 0u) {
            model.x *= bone;
        }
        if ((locks & LOCK_SCALE_Y_BONE) != 0u) {
            model.y *= bone;
        }
        if ((locks & LOCK_SCALE_Z_BONE) != 0u) {
            model.z *= bone;
        }
    }
    // Its turn: the model's own tumble, then its roll about its own z.
    let turn = quat_of(mat3x3<f32>(r.turn_x.xyz, r.turn_y.xyz, r.turn_z.xyz));
    let rotation = quat_mul(turn, vec4<f32>(0.0, 0.0, sin(roll * 0.5), cos(roll * 0.5)));
    renders[i] = RenderParticle(
        vec4<f32>(s.at.xyz, f),
        vec4<f32>(half, half.x, r.life.x),
        rotation,
        vec4<f32>(s.velocity.xyz, r.shape.z),
        vec4<f32>(colour.rgb, colour.a * fade),
        vec4<f32>(roll, r.shape.w, 0.0, r.cells.w),
        vec4<f32>(cell, 0.0, 1.0, size),
        vec4<f32>(way, r.turn_x.w),
        vec4<f32>(model, 0.0),
    );
    write_engine(i, renders[i]);
}

// The `k`th particle in drawing order as an instance of its model: colour, fade, seed and cell, where it is, the
// three axes its model's corners are carried along, its turn and size laid on the way the particle faces, and the share
// of its life gone.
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
        // Its size along each axis, as `advance` left it.
        size = renders[i].model.xyz;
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
    instances[base + 19u] = renders[i].position_phase.w;
}
