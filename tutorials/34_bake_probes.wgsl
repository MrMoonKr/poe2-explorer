@group(0) @binding(1) var<storage, read_write> probes: array<Probe>;

// Uniform sphere samples estimate the mean and the three first moments of incoming radiance.
@compute @workgroup_size(64)
fn bake(@builtin(global_invocation_id) thread: vec3u) {
    let index = thread.x;
    let coarse_count = frame.fine.shape_offset.w;
    var grid = frame.coarse;
    if index >= coarse_count {
        if frame.options.w == 0u { return; }
        grid = frame.fine;
    } else if frame.options.z == 0u {
        return;
    }
    let local = index - grid.shape_offset.w;
    let size = grid.shape_offset.xyz;
    if local >= size.x * size.y * size.z { return; }
    let xyz = vec3u(local % size.x, (local / size.x) % size.y, local / (size.x * size.y));
    let position = grid.minimum.xyz + vec3f(xyz) * grid.step.xyz;
    if occupied(position) {
        probes[index] = Probe(vec4f(0), vec4f(0), vec4f(0), vec4f(0));
        return;
    }
    var mean = vec3f(0);
    var mx = vec3f(0);
    var my = vec3f(0);
    var mz = vec3f(0);
    for (var i = 0u; i < frame.settings.z; i++) {
        let z = 1.0 - 2.0 * (f32(i) + 0.5) / f32(frame.settings.z);
        let phi = angle(i);
        let radius = sqrt(max(1.0 - z * z, 0.0));
        let direction = vec3f(radius * cos(phi), z, radius * sin(phi));
        let radiance = find_light(position, direction);
        mean += radiance;
        mx += direction.x * radiance;
        my += direction.y * radiance;
        mz += direction.z * radiance;
    }
    let scale = 1.0 / f32(frame.settings.z);
    probes[index] = Probe(vec4f(mean * scale, 1), vec4f(mx * scale, 0), vec4f(my * scale, 0), vec4f(mz * scale, 0));
}
