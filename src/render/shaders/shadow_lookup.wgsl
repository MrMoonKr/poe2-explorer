#include "frame"

// How much of the key light reaches world point `p`, from 0 in full shadow to 1, softened over nine taps.
fn light_reaching(p: vec3<f32>) -> f32 {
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
