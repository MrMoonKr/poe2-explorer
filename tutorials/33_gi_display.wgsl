struct Pixel {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
}

@vertex fn vs(@builtin(vertex_index) index: u32) -> Pixel {
    let xy = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return Pixel(vec4f(xy[index], 0, 1), xy[index]);
}

fn srgb(linear: vec3f) -> vec3f {
    return select(1.055 * pow(linear, vec3f(1.0 / 2.4)) - 0.055, 12.92 * linear, linear <= vec3f(0.0031308));
}

@fragment fn fs(pixel: Pixel) -> @location(0) vec4f {
    let direction = normalize(frame.forward.xyz + frame.right.xyz * pixel.local.x * frame.display.x * 0.48
        + frame.up.xyz * pixel.local.y * 0.48);
    let hit = trace(frame.camera.xyz, direction, 30.0);
    if all(hit.normal == vec3f(0)) { return vec4f(0.040, 0.044, 0.052, 1); }
    let position = frame.camera.xyz + hit.distance * direction;
    let mode = frame.settings.x;
    if mode == 3u {
        let weight = fine_weight(position);
        return vec4f(mix(vec3f(0.38, 0.25, 0.70), vec3f(0.13, 0.72, 0.59), weight), 1);
    }
    var light = vec3f(0);
    if mode != 2u { light += direct_radiance(position, hit); }
    if mode != 1u {
        var bounce: vec3f;
        switch frame.settings.y {
            case 0u: { bounce = one_bounce(position, hit); }
            case 1u: { bounce = hit.albedo * probe_lighting(position, hit.normal, frame.coarse); }
            default: { bounce = hit.albedo * cascaded_light(position, hit.normal); }
        }
        light += frame.display.z * bounce;
    }
    let exposed = light * exp2(frame.display.y);
    return vec4f(srgb(exposed / (1.0 + exposed)), 1);
}
