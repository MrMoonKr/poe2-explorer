// Ambient occlusion from the picture's depth, after the game's screenspaceambientocclusion.hlsl: from each pixel, along
// a fan of directions across the screen, the steepest rise of what lies around it above its surface is found; each
// direction lets through 1 - sin(that angle) of the light, and their mean, raised to the area's power, darkens the
// picture as ApplyAmbientOcclusion does.
// The game reads a normal buffer and walks 60 directions of 30 steps; here the normal comes from the depth itself and
// fewer directions and steps are walked. What lies further than the walk's own reach counts for less, so a distant
// wall does not shade the floor before it.
// MULTISAMPLED: the picture's depth has more than one sample a pixel.
#include "frame"
#include "screen"

#ifdef MULTISAMPLED
@group(1) @binding(2) var scene_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(2) var scene_depth: texture_depth_2d;
#endif

const DIRECTIONS = 12;
const STEPS = 10;
const TAU = 6.2831853;

fn depth_at(pixel: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    return textureLoad(scene_depth, clamp(pixel, vec2<i32>(0), size - 1), 0);
}

// The world point at `position` (in pixels) with the given depth.
fn world_at(position: vec2<f32>, depth: f32) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(scene_depth));
    let screen = vec2<f32>(position.x / size.x * 2.0 - 1.0, 1.0 - position.y / size.y * 2.0);
    let p = frame.unclip * vec4<f32>(screen, depth, 1.0);
    return p.xyz / p.w;
}

// Of the two neighbours along one axis, the step to the one nearer in depth, so an edge does not bend the normal.
fn along(centre: vec2<f32>, pixel: vec2<i32>, step: vec2<i32>, here: vec3<f32>, depth: f32) -> vec3<f32> {
    let before = depth_at(pixel - step);
    let after = depth_at(pixel + step);
    let offset = vec2<f32>(step);
    if (abs(before - depth) < abs(after - depth)) {
        return here - world_at(centre - offset, before);
    }
    return world_at(centre + offset, after) - here;
}

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.position.xy);
    let depth = depth_at(pixel);
    if (depth >= 1.0) {
        return vec4<f32>(1.0);
    }
    let size = vec2<f32>(textureDimensions(scene_depth));
    let centre = in.position.xy;
    let here = world_at(centre, depth);
    var normal = normalize(cross(along(centre, pixel, vec2<i32>(1, 0), here, depth), along(centre, pixel, vec2<i32>(0, 1), here, depth)));
    if (dot(normal, frame.eye.xyz - here) < 0.0) {
        normal = -normal;
    }
    let step = max(1.0, size.y / 240.0);
    // How far the walk reaches in the world at this depth.
    let reach = max(length(world_at(centre + vec2<f32>(f32(STEPS) * step, 0.0), depth) - here), 1e-4);
    var light = 0.0;
    for (var d = 0; d < DIRECTIONS; d++) {
        let angle = TAU * (f32(d) + 0.5) / f32(DIRECTIONS);
        let dir = vec2<f32>(cos(angle), sin(angle));
        var steepest = 0.0;
        for (var s = 1; s <= STEPS; s++) {
            let at = centre + dir * f32(s) * step;
            if (any(at < vec2<f32>(0.0)) || any(at >= size)) {
                break;
            }
            let other = depth_at(vec2<i32>(at));
            // The game stops at the sky.
            if (other >= 1.0) {
                break;
            }
            let diff = world_at(at, other) - here;
            let rise = max(0.0, dot(diff, normal));
            let across = length(diff - normal * dot(normal, diff));
            let near = 1.0 - smoothstep(reach, reach * 2.0, length(diff));
            steepest = max(steepest, rise / (across + 1e-5) * near);
        }
        // 1 - sin(atan(t)).
        light += 1.0 - steepest / sqrt(1.0 + steepest * steepest);
    }
    let shade = pow(clamp(light / f32(DIRECTIONS), 0.0, 1.0), frame.occlusion.x);
    return vec4<f32>(vec3<f32>(shade), 1.0);
}
