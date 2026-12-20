// Flies every particle from its birth to now in sixtieths of a second, the same steps however the clock was moved,
// so a paused or scrubbed animation shows the same picture (`particle_flight` has the steps).
#include "particle"
#include "particle_flight"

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

@compute @workgroup_size(64)
fn simulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= settings.count.x) {
        return;
    }
    let p = particles[i];
    let motion = physics[u32(p.launch.w + 0.5)];
    let age = max(p.start.w, 0.0);
    let flown = fly(p.start.xyz, launched(p.launch.xyz, motion), motion, settings.eye.w - age, age);
    flights[i] = Flight(vec4<f32>(flown.at, distance(flown.at, settings.eye.xyz)), vec4<f32>(flown.velocity, 0.0));
}
