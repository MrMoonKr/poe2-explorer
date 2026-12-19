struct Instance {
    offset_scale: vec4f,
    tint: vec4f,
    rotation: vec4f,
}

@group(0) @binding(0) var<storage, read_write> instances: array<Instance>;
@group(0) @binding(1) var<uniform> time: vec4f;

@compute @workgroup_size(64) fn update(@builtin(global_invocation_id) thread: vec3u) {
    let index = thread.x;
    if index >= arrayLength(&instances) {
        return;
    }
    let x = f32(index % 10u) - 4.5;
    let z = f32(index / 10u) - 4.5;
    let phase = time.x * 2.0 + x * 0.4 + z * 0.4;
    let height = -0.8 + 0.22 * sin(phase);
    instances[index] = Instance(
        vec4f(x * 0.55, height, z * 0.55, 0.23),
        vec4f(0.35, 0.65 + 0.2 * cos(phase), 0.85, 1.0),
        vec4f(0, sin(phase * 0.25), 0, cos(phase * 0.25)),
    );
}
