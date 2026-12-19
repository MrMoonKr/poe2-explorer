// Copies the finished picture into egui's frame: the bloom, the area's exposure, the tone curve, then encoding for the screen.
// TARGET_SRGB: egui's frame is an sRGB format that encodes on write, so the linear colour goes in as it is.
#include "colour"
#include "screen"

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

struct Present {
    // x: what the picture is multiplied by, the area's exposure.
    exposure: vec4<f32>,
    // The bloom: x unused, y the weight each mip has over the one before (the game's weight_mult), z what the picture
    // itself is multiplied by first (original_intensity), w how many mips to gather, 0 for no bloom.
    bloom: vec4<f32>,
}

@group(0) @binding(2) var<uniform> settings: Present;
@group(0) @binding(3) var bloom_map: texture_2d<f32>;
@group(0) @binding(4) var bloom_sampler: sampler;

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    var c = textureSample(picture, picture_sampler, in.uv).rgb;
    // BloomGather: the mips of the full picture from the first on, each weighted by the last's times weight_mult,
    // added as ApplyBloom adds them (bloomgather.hlsl, postprocessuber.hlsl). The chain starts at half size, so its
    // mip 0 is the picture's mip 1.
    let mips = i32(settings.bloom.w);
    if (mips > 0) {
        var sum = vec3<f32>(0.0);
        var total = 0.0;
        for (var m = 0; m < mips; m++) {
            let weight = pow(settings.bloom.y, f32(m + 1));
            sum += textureSampleLevel(bloom_map, bloom_sampler, in.uv, f32(m)).rgb * weight;
            total += weight;
        }
        c = c * settings.bloom.z + sum / max(total, 1e-7);
    }
    c = tonemap(c * settings.exposure.x);
#ifdef TARGET_SRGB
    return vec4<f32>(c, 1.0);
#else
    return vec4<f32>(encode_display(c), 1.0);
#endif
}
