// Copies the finished picture into egui's frame: the bloom, the area's exposure, the tone curve, then encoding for the screen.
// TARGET_SRGB: egui's frame is an sRGB format that encodes on write, so the linear colour goes in as it is.
#include "colour"
#include "screen"

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

struct Present {
    depth: vec4<f32>, // near, far, seconds, fog density
    fog: vec4<f32>,
    weather: vec4<f32>,
    focus: vec4<f32>,
    blur: vec4<f32>,
    // x: what the picture is multiplied by, the area's exposure.
    exposure: vec4<f32>,
    // The bloom: x and y unused, z what the picture itself is multiplied by first (original_intensity), w 1 to add
    // the gathered bloom, 0 for none.
    bloom: vec4<f32>,
}

@group(0) @binding(2) var<uniform> settings: Present;
@group(0) @binding(3) var bloom_map: texture_2d<f32>;
@group(0) @binding(4) var bloom_sampler: sampler;

@group(0) @binding(5) var grade_table: texture_3d<f32>;
#ifdef MULTISAMPLED
@group(0) @binding(6) var scene_depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(6) var scene_depth: texture_depth_2d;
#endif

fn view_depth(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let pixel = clamp(vec2<i32>(uv * vec2<f32>(size)),vec2<i32>(0),size - 1);
    let d = textureLoad(scene_depth,pixel,0);
    let nf = settings.depth.xy;
    return nf.x * nf.y / max(0.00001,mix(nf.y,nf.x,d));
}

fn defocus(uv: vec2<f32>, z: f32, centre: vec3<f32>) -> vec3<f32> {
    let delta = z - settings.focus.x;
    let transition = select(settings.focus.z,settings.focus.w,delta > 0.0);
    let radius = min(12.0,select(settings.blur.x,settings.blur.y,delta > 0.0)) *
        saturate((abs(delta) - settings.focus.y * 0.5) / max(transition,1.0));
    if (radius < 0.5) { return centre; }
    let step = radius / vec2<f32>(textureDimensions(picture));
    var sum = centre;
    var count = 1.0;
    for (var i = 0; i < 12; i++) {
        let angle = f32(i) * 2.399963;
        let at = clamp(uv + vec2<f32>(cos(angle),sin(angle)) * sqrt((f32(i)+0.5)/12.0) * step,vec2<f32>(0.0),vec2<f32>(1.0));
        if (view_depth(at) >= z * 0.95) {
            sum += textureSampleLevel(picture,bloom_sampler,at,0.0).rgb;
            count += 1.0;
        }
    }
    return sum / count;
}

fn rain(uv: vec2<f32>) -> f32 {
    let w = settings.weather;
    let p = vec2<f32>(uv.x - uv.y * (w.z * 0.12 + w.w * 0.18), uv.y - settings.depth.z * 1.35) * vec2<f32>(180.0,14.0);
    let seed = fract(sin(dot(floor(p),vec2<f32>(71.3,93.7))) * 43758.5);
    let drop = abs(fract(p) - 0.5);
    return select(0.0, w.x * 0.22 * saturate(1.0 - drop.x * 6.0) * saturate(1.0 - drop.y * 2.5), seed < w.y * 0.12);
}

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    var c = textureSample(picture, picture_sampler, in.uv).rgb;
    if (settings.depth.w > 0.0 || any(settings.blur.xy > vec2<f32>(0.0))) {
        let z = view_depth(in.uv);
        c = defocus(in.uv,z,c);
        if (settings.depth.w > 0.0) {
            let phase = in.uv.x * 14.0 + settings.depth.z * settings.weather.w;
            let noise = sin(phase + sin(in.uv.y * 23.0)) * settings.exposure.w;
            let density = max(0.0,1.0 + noise) * settings.depth.w;
            let opacity = 1.0 - exp(-density * min(z,settings.exposure.z));
            c = mix(c,settings.fog.rgb,saturate(settings.fog.a * opacity));
        }
    }
    if (settings.weather.x > 0.0) { c += vec3<f32>(rain(in.uv)); }
    // ApplyBloom: the gathered bloom, a quarter of the picture's size, read linearly under the pixel and added to the
    // picture times original_intensity (postprocessuber.hlsl).
    // With the bloom turned off the picture is still multiplied, so it keeps its brightness and only loses the glow.
    if (settings.bloom.w > 0.0) {
        c = c * settings.bloom.z + textureSampleLevel(bloom_map, bloom_sampler, in.uv, 0.0).rgb;
    } else if (settings.bloom.z > 0.0) {
        c = c * settings.bloom.z;
    }
    c *= settings.exposure.x;
    if (settings.exposure.y > 0.0) {
        let peak = max(1.0,max(c.x,max(c.y,c.z)));
        let coord = pow(saturate(c / peak),vec3<f32>(1.0/2.2));
        let graded = textureSampleLevel(grade_table,bloom_sampler,coord,0.0).rgb;
        c = mix(c,graded * peak,settings.exposure.y);
    }
    c = tonemap(c);
#ifdef TARGET_SRGB
    return vec4<f32>(c, 1.0);
#else
    return vec4<f32>(encode_display(c), 1.0);
#endif
}
