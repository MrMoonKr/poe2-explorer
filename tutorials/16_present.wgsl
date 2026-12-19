@group(0) @binding(0) var hdr_scene: texture_2d<f32>;
@group(0) @binding(1) var<uniform> display: vec4f;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let xy = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(xy[index], 0, 1);
}

fn srgb(linear: vec3f) -> vec3f {
    return select(1.055 * pow(linear, vec3f(1.0 / 2.4)) - 0.055, 12.92 * linear, linear <= vec3f(0.0031308));
}

@fragment fn fs(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    let linear = max(textureLoad(hdr_scene, vec2i(pixel.xy), 0).rgb * exp2(display.x), vec3f(0));
    // Compare a simple Reinhard curve with clamping, then encode for egui.
    let mapped = select(clamp(linear, vec3f(0), vec3f(1)), linear / (1.0 + linear), display.y > 0.5);
    return vec4f(srgb(mapped), 1.0);
}
