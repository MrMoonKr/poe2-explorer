// One surface point, one invocation per cosine-weighted direction.
// All distances are in model units. PoE's up axis is -Z.
struct Triangle {
    a: vec4f,
    b: vec4f,
    c: vec4f,
    rho: vec4f,
}
struct Query {
    start_epsilon: vec4f,
    normal_floor: vec4f,
    light: vec4f,
    receiver: vec4f,
}
@group(0) @binding(0) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(1) var<uniform> q: Query;
@group(0) @binding(2) var<storage, read_write> groups: array<vec4f>;
var<workgroup> partial: array<vec4f, 64>;

fn intersect(o: vec3f, d: vec3f, tri: Triangle) -> f32 {
    let e = tri.b.xyz - tri.a.xyz;
    let f = tri.c.xyz - tri.a.xyz;
    let p = cross(d, f);
    let det = dot(e, p);
    if abs(det) < 1e-9 { return -1.0; }
    let s = o - tri.a.xyz;
    let t = cross(s, e);
    let u = dot(s, p) / det;
    let v = dot(d, t) / det;
    if u < 0.0 || v < 0.0 || u + v > 1.0 { return -1.0; }
    return dot(f, t) / det;
}

// rgb is outgoing diffuse radiance from the first hit. Alpha counts hits.
fn incoming(o: vec3f, d: vec3f) -> vec4f {
    let epsilon = q.start_epsilon.w;
    var best = 1e20;
    var n = vec3f(0, 0, -1);
    var rho = vec3f(0.6);
    if d.z > 1e-6 { best = (q.normal_floor.w - o.z) / d.z; }
    for (var j = 0u; j < arrayLength(&triangles); j++) {
        let tri = triangles[j];
        let distance = intersect(o, d, tri);
        if distance > epsilon && distance < best {
            best = distance;
            n = normalize(cross(tri.b.xyz - tri.a.xyz, tri.c.xyz - tri.a.xyz));
            if dot(n, d) > 0.0 { n = -n; }
            rho = tri.rho.rgb;
        }
    }
    if best >= 1e20 { return vec4f(0); }
    let p = o + d * best + n * epsilon;
    let l = q.light.xyz;
    var cosine = max(dot(n, l), 0.0);
    if l.z > 0.0 { cosine = 0.0; } // The light is below the opaque floor.
    if cosine > 0.0 {
        for (var j = 0u; j < arrayLength(&triangles); j++) {
            if intersect(p, l, triangles[j]) > epsilon { cosine = 0.0; break; }
        }
    }
    return vec4f(rho * cosine, 1.0);
}

@compute @workgroup_size(64)
fn bounce(@builtin(global_invocation_id) id: vec3u,
          @builtin(local_invocation_index) lane: u32,
          @builtin(workgroup_id) group: vec3u) {
    let n = q.normal_floor.xyz;
    let axis = select(vec3f(0,1,0), vec3f(1,0,0), abs(n.y) > 0.9);
    let t = normalize(cross(axis, n));
    let b = cross(n, t);
    let u = (f32(id.x) + 0.5) / f32(arrayLength(&groups) * 64u);
    let phi = 2.39996323 * f32(id.x);
    let d = sqrt(u) * (t * cos(phi) + b * sin(phi)) + n * sqrt(1.0 - u);
    let sample = incoming(q.start_epsilon.xyz, d);
    partial[lane] = vec4f(sample.rgb * q.receiver.rgb, sample.a);
    workgroupBarrier();
    for (var stride = 32u; stride > 0u; stride >>= 1u) {
        if lane < stride { partial[lane] += partial[lane + stride]; }
        workgroupBarrier();
    }
    if lane == 0u { groups[group.x] = partial[0] / 64.0; }
}
