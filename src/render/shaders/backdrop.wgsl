// The picture's background: a gradient from the bottom colour to the top one, or, when asked and the area has its cubes,
// the area's specular cube seen along each pixel's ray, as bright as the environment makes it.
#include "frame"
#include "colour"
#include "screen"
#include "scene_light"

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    if (frame.sky.x > 0.5 && has_environment()) {
        // Any point along the pixel's ray, less the eye, is the way it looks.
        let along = frame.unclip * vec4<f32>(in.screen, 0.5, 1.0);
        let dir = normalize(along.xyz / along.w - frame.eye.xyz);
        let seen = textureSampleLevel(specular_cube, cube_sampler, cube_dir(dir), frame.sky.y).rgb;
        return vec4<f32>(seen * frame.environment.x, 1.0);
    }
    let t = smoothstep(0.0, 1.0, in.screen.y * 0.5 + 0.5);
    return vec4<f32>(to_linear(mix(frame.backdrop_bottom.rgb, frame.backdrop_top.rgb, t)), 1.0);
}
