#include "frame"

@group(0) @binding(6) var cloud_noise: texture_2d<f32>;

// Same midpoint and steepness curve as the World renderer.
fn cloud_transmission(p: vec3<f32>) -> f32 {
    if (frame.clouds.x <= 0.0 || frame.drift.w < 0.5) { return 1.0; }
    let speed = length(frame.drift.xy);
    let across = select(vec2<f32>(1.0,0.0),frame.drift.xy / max(speed,0.001),speed > 0.1);
    let side = vec2<f32>(-across.y,across.x);
    let above = p.xy + frame.key.xy * (1000.0 / max(0.01,abs(frame.key.z)));
    let uv = vec2<f32>(dot(across,above) + speed * frame.drift.z,dot(side,above)) * frame.clouds.w;
    let size = vec2<f32>(textureDimensions(cloud_noise));
    let x = textureLoad(cloud_noise,vec2<i32>(fract(uv) * size),0).a;
    let c = clamp(frame.clouds.y,0.0001,0.9999);
    let power = max(0.001,2.0 / max(0.001,1.0 - frame.clouds.z) - 1.0);
    let y = 1.0 - c - pow(saturate((1.0 - x)/(1.0 - c)),power) * (1.0-c) + pow(saturate(x/c),power) * c;
    return mix(1.0,saturate(y),saturate(frame.clouds.x));
}

fn light_reaching(p: vec3<f32>) -> f32 {
    let light = cloud_transmission(p);
    if (frame.occlusion.y < 0.5) { return light; }
    return light * shadow_visibility(p);
}

fn shadow_visibility(p: vec3<f32>) -> f32 {
    let c = frame.light_clip * vec4<f32>(p, 1.0);
    let s = vec3<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5, c.z);
    if (s.x <= 0.0 || s.y <= 0.0 || s.x >= 1.0 || s.y >= 1.0 || s.z >= 1.0) {
        return 1.0;
    }
    let cell = 1.25 / vec2<f32>(textureDimensions(shadow_map, 0));
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += textureSampleCompareLevel(shadow_map, shadow_sampler, s.xy + vec2<f32>(f32(x), f32(y)) * cell, s.z - 0.0006);
        }
    }
    return sum / 9.0;
}
