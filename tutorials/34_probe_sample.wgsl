@group(0) @binding(1) var<storage, read> probes: array<Probe>;

fn probe_lighting(position: vec3f, normal: vec3f, grid: Grid) -> vec3f {
    let sample = position + normal * 0.045;
    let size = grid.shape_offset.xyz;
    let coord = clamp((sample - grid.minimum.xyz) / grid.step.xyz, vec3f(0), vec3f(size - 1u));
    let low = min(vec3u(floor(coord)), size - 2u);
    let fraction = coord - vec3f(low);
    var energy = vec3f(0);
    var total = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let corner = vec3u(i & 1u, (i >> 1u) & 1u, (i >> 2u) & 1u);
        let xyz = low + corner;
        let index = grid.shape_offset.w + xyz.x + size.x * (xyz.y + size.y * xyz.z);
        let probe = probes[index];
        let weight = mix(1.0 - fraction, fraction, vec3f(corner));
        var spatial = weight.x * weight.y * weight.z * probe.mean.w;
        if spatial == 0.0 { continue; }
        if frame.options.x != 0u {
            let probe_position = grid.minimum.xyz + vec3f(xyz) * grid.step.xyz;
            let segment = probe_position - sample;
            let distance = length(segment);
            if distance > EPSILON * 2.0 {
                let blocker = trace(sample, segment / distance, distance - EPSILON);
                if any(blocker.normal != vec3f(0)) { spatial = 0.0; }
            }
        }
        if spatial == 0.0 { continue; }
        let directional = normal.x * probe.mx.rgb + normal.y * probe.my.rgb + normal.z * probe.mz.rgb;
        // The clamped-cosine convolution / PI sends the first angular moment to 2 * moment.
        energy += spatial * max(probe.mean.rgb + 2.0 * directional, vec3f(0));
        total += spatial;
    }
    if total < 0.0001 { return vec3f(0); }
    return energy / total;
}
