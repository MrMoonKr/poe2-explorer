// Copies the finished picture into egui's frame: the tone curve, then encoding for the screen.
// TARGET_SRGB: egui's frame is an sRGB format that encodes on write, so the linear colour goes in as it is.
#include "colour"
#include "screen"

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    let c = tonemap(textureSample(picture, picture_sampler, in.uv).rgb);
#ifdef TARGET_SRGB
    return vec4<f32>(c, 1.0);
#else
    return vec4<f32>(encode_display(c), 1.0);
#endif
}
