@group(0) @binding(0) var<storage, read_write> samples: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x < arrayLength(&samples) {
        samples[id.x] = evaluate(samples[id.x]);
    }
}
