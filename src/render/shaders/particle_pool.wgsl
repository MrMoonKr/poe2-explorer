// The particles the card keeps from frame to frame (`effects::pool`): each slot's particle flown on from where the
// last frame left it, then given its size, colour and fade for its age from its emitter's and look's tables, and laid
// out as `particle_sort` and the flown cards read a particle. An empty slot gets the last run, so it sorts behind
// every particle, and no size.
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
    // x atlas cells it plays over its life (0 none), y the look's flipbook cells (0 none), w its run.
    cells: vec4<f32>,
    // x its generation (the bits of a u32), y 1 when it stretches with its speed.
    tag: vec4<f32>,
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
    // x slots.
    count: vec4<u32>,
}

const SAMPLES: u32 = 64u;
const ROW: u32 = 3u;
const EMPTY_RUN: f32 = 1.0e9;

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> physics: array<Physics>;
@group(0) @binding(2) var<storage, read> records: array<Record>;
@group(0) @binding(3) var<storage, read_write> states: array<State>;
@group(0) @binding(4) var<storage, read> tables: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(6) var<storage, read_write> flights: array<Flight>;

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
        return;
    }
    let motion = physics[u32(r.launch.w + 0.5)];
    let generation = bitcast<u32>(r.tag.x);
    var s = states[i];
    // A slot the card has not seen this particle in starts it from its birth.
    if (bitcast<u32>(s.velocity.w) != generation) {
        s = State(r.start, vec4<f32>(launched(r.launch.xyz, motion), r.tag.x));
    }
    let span = now - s.at.w;
    if (span > 0.0) {
        let flown = fly(s.at.xyz, s.velocity.xyz, motion, s.at.w, span);
        s = State(vec4<f32>(flown.at, now), vec4<f32>(flown.velocity, r.tag.x));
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
    particles[i] = Particle(r.start, r.launch, vec4<f32>(half, r.life.z + r.life.w * age, r.shape.w), colour, vec4<f32>(fade, r.shape.z, cell, r.cells.w));
    flights[i] = Flight(vec4<f32>(s.at.xyz, distance(s.at.xyz, settings.eye.xyz)), vec4<f32>(s.velocity.xyz, 0.0));
}
