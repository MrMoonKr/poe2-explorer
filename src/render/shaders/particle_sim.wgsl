// Flies every particle from its birth to now in sixtieths of a second, the same steps however the clock was moved,
// so a paused or scrubbed animation shows the same picture. Between steps the motion is the exact one for steady forces:
// pushed by the acceleration and pulled by drag toward the wind, as `effects::sim::flight` has it in one go.
// Turbulence adds a curl-noise wind that swirls without gathering particles, and an emitter that bounces keeps them
// above the ground (z = 0, up being -z).
#include "particle"

struct Physics {
    // xyz acceleration, w drag.
    accel: vec4<f32>,
    // xyz wind, w turbulence speed.
    wind: vec4<f32>,
    // x 1 when it bounces off the ground.
    flags: vec4<f32>,
}

struct Settings {
    // xyz the camera, w the time now.
    eye: vec4<f32>,
    // x particles.
    count: vec4<u32>,
}

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> physics: array<Physics>;
@group(0) @binding(2) var<storage, read> particles: array<Particle>;
@group(0) @binding(3) var<storage, read_write> flights: array<Flight>;

const STEP: f32 = 1.0 / 60.0;
const MAX_STEPS: i32 = 1200;
// How far apart, in centimetres, the swirls of the two scales of turbulence are.
const BROAD: f32 = 1.0 / 160.0;
const FINE: f32 = 1.0 / 61.0;

// The curl of a smooth field of sines: a flow that turns without sources or sinks, about unit speed.
fn swirl(p: vec3<f32>, t: f32) -> vec3<f32> {
    let a = BROAD;
    let b = FINE;
    let dzy = b * cos(p.y * b + t * 1.3);
    let dyz = a * cos(p.z * a + t * 1.1);
    let dxz = b * cos(p.z * b - t * 0.7);
    let dzx = a * cos(p.x * a - t * 0.9);
    let dyx = b * cos(p.x * b + t * 0.5);
    let dxy = a * cos(p.y * a + t);
    return vec3<f32>(dzy - dyz, dxz - dzx, dyx - dxy) / (a + b);
}

@compute @workgroup_size(64)
fn simulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= settings.count.x) {
        return;
    }
    let p = particles[i];
    let motion = physics[u32(p.launch.w + 0.5)];
    let age = max(p.start.w, 0.0);
    let born = settings.eye.w - age;
    let drag = motion.accel.w;
    var at = p.start.xyz;
    var velocity = p.launch.xyz;
    // Without drag the wind is carried from the start, as `flight` adds it to the launch.
    if (drag <= 1e-4) {
        velocity += motion.wind.xyz;
    }
    let steps = clamp(i32(ceil(age / STEP)), 0, MAX_STEPS);
    let dt = age / f32(max(steps, 1));
    for (var s = 0; s < steps; s++) {
        let t = born + f32(s) * dt;
        var wind = motion.wind.xyz;
        var drift = vec3<f32>(0.0);
        if (motion.wind.w > 0.0) {
            let gust = swirl(at, t) * motion.wind.w;
            // Turbulence moves a particle through the air that drags it; without drag it only carries it a little.
            if (drag > 1e-4) {
                wind += gust;
            } else {
                drift = gust * 0.1;
            }
        }
        if (drag > 1e-4) {
            let terminal = motion.accel.xyz / drag + wind;
            let decay = exp(-drag * dt);
            at += terminal * dt + (velocity - terminal) * ((1.0 - decay) / drag);
            velocity = terminal + (velocity - terminal) * decay;
        } else {
            at += (velocity + drift) * dt + motion.accel.xyz * (0.5 * dt * dt);
            velocity += motion.accel.xyz * dt;
        }
        if (motion.flags.x > 0.5 && at.z > 0.0) {
            at.z = 0.0;
            if (velocity.z > 0.0) {
                velocity = vec3<f32>(velocity.xy * 0.7, -velocity.z * 0.35);
            }
        }
    }
    flights[i] = Flight(vec4<f32>(at, distance(at, settings.eye.xyz)), vec4<f32>(velocity, 0.0));
}
