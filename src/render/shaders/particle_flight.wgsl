// How an emitter's particles move, and the steps that fly one: shared by `particle_sim`, which flies each from its birth,
// and `particle_pool`, which flies each on from where it was left.
// Between steps the motion is the exact one for steady forces: pushed by the acceleration and pulled by drag toward the
// wind, as `effects::sim::flight` has it in one go. Turbulence adds a curl-noise wind that swirls without gathering
// particles, and an emitter that bounces keeps them above the ground (z = 0, up being -z).

struct Physics {
    // xyz acceleration, w drag.
    accel: vec4<f32>,
    // xyz wind, w turbulence speed.
    wind: vec4<f32>,
    // x 1 when it bounces off the ground.
    flags: vec4<f32>,
}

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

struct Flown {
    at: vec3<f32>,
    velocity: vec3<f32>,
}

// A launch as the flight starts it: without drag the wind is carried from the start, as `flight` adds it to the launch.
fn launched(launch: vec3<f32>, motion: Physics) -> vec3<f32> {
    if (motion.accel.w <= 1e-4) {
        return launch + motion.wind.xyz;
    }
    return launch;
}

// Flies a particle at `start` going `launch` at time `begin` on by `span` seconds, in steps of about a sixtieth.
fn fly(start: vec3<f32>, launch: vec3<f32>, motion: Physics, begin: f32, span: f32) -> Flown {
    let drag = motion.accel.w;
    var at = start;
    var velocity = launch;
    let steps = clamp(i32(ceil(span / STEP - 1e-3)), 0, MAX_STEPS);
    let dt = span / f32(max(steps, 1));
    for (var s = 0; s < steps; s++) {
        let t = begin + f32(s) * dt;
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
    return Flown(at, velocity);
}
