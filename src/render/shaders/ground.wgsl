// The floor as an endless plane that each pixel's ray meets, so its horizon is a straight line: a grid and the model's shadow.
// Drawn premultiplied over the picture, after the model, and writes the depth the plane has.
#include "shadow_lookup"
#include "colour"
#include "screen"

struct GroundOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_main(in: ScreenOut) -> GroundOut {
    let ray = frame.ray.xyz + frame.across.xyz * in.screen.x + frame.rise.xyz * in.screen.y;
    let axis = u32(frame.rise.w);
    let level = frame.ray.w;
    let eye = frame.eye.xyz;
    let along = (level - eye[axis]) / ray[axis];
    let world = eye + ray * along;
    let square = select(world.xz, world.xy, axis == 2u) / frame.across.w;
    // Lines a few pixels apart become the even tone they average to, so no band marks where they would shimmer.
    let span = max(max(abs(dpdx(square)), abs(dpdy(square))), vec2<f32>(1e-6));
    if (!(along > 0.0)) {
        discard;
    }
    let off = abs(square - floor(square + 0.5));
    let sharp = clamp(1.0 - off / span, vec2<f32>(0.0), vec2<f32>(1.0));
    let line = mix(sharp, vec2<f32>(0.12), smoothstep(vec2<f32>(0.12), vec2<f32>(0.35), span));
    let horizon = smoothstep(0.0, 0.05, abs(level - eye[axis]) / along);
    let grid = max(line.x, line.y) * 0.9 * horizon;
    var shadow = 0.0;
    if (frame.line.w > 0.5) {
        shadow = (1.0 - light_reaching(world)) * 0.5;
    }
    let clip = frame.clip * vec4<f32>(world, 1.0);
    var out: GroundOut;
    out.depth = clamp(clip.z / clip.w, 0.0, 0.99999);
    out.colour = vec4<f32>(to_linear(frame.line.rgb) * grid, grid) * (1.0 - shadow) + vec4<f32>(0.0, 0.0, 0.0, shadow);
    return out;
}
