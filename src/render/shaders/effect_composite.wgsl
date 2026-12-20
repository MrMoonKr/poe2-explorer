// Lays the effects drawn at half size (`effect` with LOW_RES) over the picture: the colour they gathered, over what
// is behind them dimmed by how much of it still shows through, which the half-size picture keeps in its alpha.
// Each half-size pixel was tested against the depth at one full pixel of its two by two, (2x + 1, 2y + 1). Where the
// four half-size pixels around a full pixel stood at about its depth they are blended between; across an edge in depth,
// the one whose depth is nearest the full pixel's is taken alone, so a card behind an edge does not bleed over it and
// one in front does not leave a fringe of the scene.
// MULTISAMPLED: the picture's depth has more than one sample a pixel.
#include "screen"

struct Composite {
    // xy the full picture's size in pixels, zw the camera's near and far.
    screen: vec4<f32>,
}

@group(0) @binding(0) var gathered: texture_2d<f32>;
#ifdef MULTISAMPLED
@group(0) @binding(1) var scene_depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(1) var scene_depth: texture_depth_2d;
#endif
@group(0) @binding(2) var<uniform> composite: Composite;

// How much the depths of the pixels blended between may differ, as a share of the full pixel's distance.
const EDGE: f32 = 0.05;

fn distance_at(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(composite.screen.xy);
    let d = textureLoad(scene_depth, clamp(p, vec2<i32>(0), size - 1), 0);
    let near = composite.screen.z;
    let far = composite.screen.w;
    let ndc = d * 2.0 - 1.0;
    return (2.0 * near * far) / max(1e-5, (far + near) - ndc * (far - near));
}

// Blended as colour + behind × alpha, the picture's own alpha kept.
@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    let low = vec2<i32>(textureDimensions(gathered));
    let here = distance_at(vec2<i32>(in.position.xy));
    // Where this pixel falls among the half-size pixels' centres.
    let at = in.position.xy * 0.5 - 0.5;
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    var blended = vec4<f32>(0.0);
    var nearest = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    var closest = 1e30;
    var widest = 0.0;
    for (var k = 0; k < 4; k++) {
        let step = vec2<i32>(k & 1, k >> 1);
        let texel = clamp(base + step, vec2<i32>(0), low - 1);
        let colour = textureLoad(gathered, texel, 0);
        let gap = abs(distance_at(texel * 2 + 1) - here) / max(here, 1e-4);
        let w = mix(1.0 - f.x, f.x, f32(step.x)) * mix(1.0 - f.y, f.y, f32(step.y));
        blended += colour * w;
        widest = max(widest, gap);
        if (gap < closest) {
            closest = gap;
            nearest = colour;
        }
    }
    if (widest <= EDGE) {
        return blended;
    }
    return nearest;
}
