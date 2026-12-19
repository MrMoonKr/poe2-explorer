// Puts the flown particles in drawing order with a bitonic sort: by run, then farthest first, so blended cards cover
// what is behind them. Each dispatch is one step of the network; `begin` sets the order to the particles as they come.
#include "particle"

struct Step {
    // x the partner distance, y the block size, z the particles (the rest of the list is padding to a power of two).
    j: u32,
    k: u32,
    count: u32,
    unused: u32,
}

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var<storage, read> particles: array<Particle>;
@group(0) @binding(2) var<storage, read> flights: array<Flight>;
@group(0) @binding(3) var<storage, read_write> order: array<u32>;

// Whether particle `a` is drawn before particle `b`; padding goes last.
fn before(a: u32, b: u32) -> bool {
    if (a >= step.count) {
        return false;
    }
    if (b >= step.count) {
        return true;
    }
    let run_a = particles[a].extra.w;
    let run_b = particles[b].extra.w;
    if (run_a != run_b) {
        return run_a < run_b;
    }
    return flights[a].centre.w > flights[b].centre.w;
}

@compute @workgroup_size(64)
fn begin(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x < arrayLength(&order)) {
        order[id.x] = id.x;
    }
}

@compute @workgroup_size(64)
fn sort(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let partner = i ^ step.j;
    if (partner <= i || partner >= arrayLength(&order)) {
        return;
    }
    let a = order[i];
    let b = order[partner];
    let rising = (i & step.k) == 0u;
    if ((rising && before(b, a)) || (!rising && before(a, b))) {
        order[i] = b;
        order[partner] = a;
    }
}
