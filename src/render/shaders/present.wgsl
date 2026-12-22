// Copies the finished picture into egui's frame: the bloom, the area's exposure, the tone curve, then encoding for the screen.
// TARGET_SRGB: egui's frame is an sRGB format that encodes on write, so the linear colour goes in as it is.
#include "colour"
#include "screen"

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

struct Present {
    // x: what the picture is multiplied by, the area's exposure.
    exposure: vec4<f32>,
    // The bloom: x and y unused, z what the picture itself is multiplied by first (original_intensity), w 1 to add
    // the gathered bloom, 0 for none.
    bloom: vec4<f32>,
}

@group(0) @binding(2) var<uniform> settings: Present;
@group(0) @binding(3) var bloom_map: texture_2d<f32>;
@group(0) @binding(4) var bloom_sampler: sampler;

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    var c = textureSample(picture, picture_sampler, in.uv).rgb;
    // ApplyBloom: the gathered bloom, a quarter of the picture's size, read linearly under the pixel and added to the
    // picture times original_intensity (postprocessuber.hlsl).
    // With the bloom turned off the picture is still multiplied, so it keeps its brightness and only loses the glow.
    if (settings.bloom.w > 0.0) {
        c = c * settings.bloom.z + textureSampleLevel(bloom_map, bloom_sampler, in.uv, 0.0).rgb;
    } else if (settings.bloom.z > 0.0) {
        c = c * settings.bloom.z;
    }
    c = tonemap(c * settings.exposure.x);
#ifdef TARGET_SRGB
    return vec4<f32>(c, 1.0);
#else
    return vec4<f32>(encode_display(c), 1.0);
#endif
}
