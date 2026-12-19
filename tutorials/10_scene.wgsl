struct Frame {
    view_projection: mat4x4f,
    color: vec4f,
    material: vec4f,
    eye: vec4f,
    surface: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;

struct Raster {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) tint: vec4f,
}

fn rotate(q: vec4f, v: vec3f) -> vec3f {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

@vertex fn vs(
    @location(0) position: vec3f, @location(1) normal: vec3f,
    @location(2) offset_scale: vec4f, @location(3) tint: vec4f,
    @location(4) rotation: vec4f,
) -> Raster {
    let world = rotate(rotation, position * offset_scale.w) + offset_scale.xyz;
    return Raster(frame.view_projection * vec4f(world, 1.0), world, rotate(rotation, normal), tint);
}

@fragment fn fs(input: Raster) -> @location(0) vec4f {
    let base = frame.color.rgb * input.tint.rgb;
    if input.tint.a < 0.0 {
        return vec4f(floor_grid(input.world), 1.0);
    }
    let mode = frame.material.x;
    if mode < 0.5 {
        return vec4f(base, 1.0);
    }
    let n = normalize(input.normal);
    if mode < 1.5 {
        return vec4f(n * 0.5 + 0.5, 1.0);
    }
    let v = normalize(frame.eye.xyz - input.world);
    let directional = normalize(vec3f(1.5, 3.0, 1.0));
    let point = vec3f(-2.0, 1.5, -1.0) - input.world;
    let point_attenuation = frame.material.w / max(dot(point, point), 0.5);
    if mode < 2.5 {
        let lit = base * 0.16 + 0.8 * blinn_phong(n, v, directional, base)
            + point_attenuation * blinn_phong(n, v, normalize(point), base);
        return vec4f(lit, 1.0);
    }
    let surface = read_surface(input.world, n);
    if frame.surface.z > 0.5 {
        return vec4f(surface.normal * 0.5 + 0.5, 1.0);
    }
    let lit = base * hemisphere(surface.normal) * surface.occlusion
        + 2.4 * ggx(surface, v, directional, base)
        + point_attenuation * ggx(surface, v, normalize(point), base);
    return vec4f(lit, 1.0);
}
