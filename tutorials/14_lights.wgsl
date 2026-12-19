// A diffuse term, a halfway-vector highlight, and a cheap surrounding light.
fn blinn_phong(n: vec3f, v: vec3f, l: vec3f, base: vec3f) -> vec3f {
    let h = normalize(v + l);
    let diffuse = max(dot(n, l), 0.0);
    let highlight = pow(max(dot(n, h), 0.0), 24.0);
    return (base + vec3f(0.35 * highlight)) * diffuse;
}

fn hemisphere(n: vec3f) -> vec3f {
    return mix(vec3f(0.10, 0.065, 0.045), vec3f(0.18, 0.25, 0.34), n.y * 0.5 + 0.5);
}
