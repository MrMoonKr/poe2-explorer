// The bloom's chain as the engine's BuildBloomPass runs it:
//  1. The finished picture is box-averaged into level nought, a quarter of its size (rendertargetscaler.hlsl's
//     Downsample with AVG_FILTER), and cut off there (bloomcutoff.hlsl's BloomCutoff).
//  2. Each further level is averaged from the one before.
//  3. Levels one to five are each blurred along x and then y (blur.hlsl's ApplyBlur with radii (4, 0) and (0, 4),
//     gamma 1, exp_mult 0.2).
//  4. They are gathered at the quarter size (bloomgather.hlsl's BloomGather).
// `present` reads the gathered quarter under the picture, as postprocessuber.hlsl's ApplyBloom does.
#include "screen"

struct Bloom {
    // x: the cutoff, y: the intensity, z: the gather's weight_mult (hdr_bloom_radius), w: how many levels past
    // nought the chain has (at most five).
    cut: vec4<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

fn texel(at: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(source)) - 1;
    return textureLoad(source, clamp(at, vec2<i32>(0), last), 0);
}

// Downsample with AVG_FILTER into a target `shrink` times smaller (rounded down, at least one): the block of
// floor(source / target + 0.5) texels under the target's texel, each read at its centre, times one over the
// block's count plus 1e-5. Its loops run y by the scale's x and x by its y, as written.
fn average(position: vec2<f32>, shrink: f32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(source));
    let target_size = max(vec2<f32>(1.0), floor(size / shrink));
    let scale = floor(size / target_size + 0.5);
    let base = floor(position) * scale;
    let mult = 1.0 / (floor(scale.x + 0.5) * floor(scale.y + 0.5) + 1e-5);
    var sum = vec4<f32>(0.0);
    for (var y = 0.0; y < scale.x - 0.5; y += 1.0) {
        for (var x = 0.0; x < scale.y - 0.5; x += 1.0) {
            sum += texel(vec2<i32>(base + vec2<f32>(x, y))) * mult;
        }
    }
    return sum;
}

// Level nought: the picture averaged to a quarter, then what is over the cutoff by the mean of its channels,
// times the intensity, scales the colour; its alpha kept.
@fragment
fn fs_cutoff(in: ScreenOut) -> @location(0) vec4<f32> {
    let c = average(in.position.xy, 4.0);
    let mean = (c.r + c.g + c.b) / 3.0;
    let mult = max(0.0, mean - bloom.cut.x) * bloom.cut.y;
    return vec4<f32>(c.rgb * mult, c.a);
}

// Each level after: the one before averaged to half.
@fragment
fn fs_down(in: ScreenOut) -> @location(0) vec4<f32> {
    return average(in.position.xy, 2.0);
}

// ApplyBlur at gamma one: the texels from minus to plus four along one axis, clamped, each weighed
// exp(-o² exp_mult) (r + 1 - |o|) / (r + 1), over the weights' sum and its 1e-5.
fn blur(position: vec2<f32>, along: vec2<i32>) -> vec4<f32> {
    let at = vec2<i32>(floor(position));
    let radius = 4;
    var sum = vec4<f32>(0.0);
    var total = 1e-5;
    for (var offset = -radius; offset <= radius; offset++) {
        let o = f32(offset);
        let weight = exp(-o * o * 0.2) * (f32(radius) + 1.0 - abs(o)) / (f32(radius) + 1.0);
        sum += abs(texel(at + along * offset)) * weight;
        total += weight;
    }
    return sum / total;
}

@fragment
fn fs_blur_x(in: ScreenOut) -> @location(0) vec4<f32> {
    return blur(in.position.xy, vec2<i32>(1, 0));
}

@fragment
fn fs_blur_y(in: ScreenOut) -> @location(0) vec4<f32> {
    return blur(in.position.xy, vec2<i32>(0, 1));
}

// BloomGather: levels one to five, read linearly where the quarter's texel is, each weighed pow(weight_mult, level),
// over the weights' sum and its 1e-7.
@fragment
fn fs_gather(in: ScreenOut) -> @location(0) vec4<f32> {
    let levels = i32(bloom.cut.w);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var level = 1; level <= levels; level++) {
        let weight = pow(bloom.cut.z, f32(level));
        sum += textureSampleLevel(source, source_sampler, in.uv, f32(level)) * weight;
        total += weight;
    }
    return sum / (total + 1e-7);
}
