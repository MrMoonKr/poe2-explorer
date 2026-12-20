// For a Lambert surface the cosine-weighted PDF cancels cosine / PI.
fn one_bounce(position: vec3f, hit: Hit) -> vec3f {
    let n = hit.normal;
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(n.y) > 0.9);
    let tangent = normalize(cross(axis, n));
    let bitangent = cross(n, tangent);
    let start = position + n * EPSILON * 2.0;
    var radiance = vec3f(0);
    for (var i = 0u; i < frame.settings.z; i++) {
        let u = (f32(i) + 0.5) / f32(frame.settings.z);
        let phi = angle(i);
        let xy = sqrt(u) * vec2f(cos(phi), sin(phi));
        let direction = tangent * xy.x + bitangent * xy.y + n * sqrt(1.0 - u);
        radiance += find_light(start, direction);
    }
    return hit.albedo * radiance / f32(frame.settings.z);
}
