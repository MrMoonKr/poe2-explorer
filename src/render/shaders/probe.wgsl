// Two reference balls in a corner of the picture, lit as the model is, to show what the light is like: a mirror ball, which
// shows the area's specular cube (or the preview's sky and ground) and a highlight of the key light, and a matte ball of
// mid grey, which takes the key, fill and player lights and the diffuse cube. Neither takes the shadow; each faces the camera.
#include "frame"
#include "screen"
#include "lighting"
#include "scene_light"

const GREY = vec3<f32>(0.18, 0.18, 0.18);

// The world point on the pixel's ray at `screen`, for the camera's own axes.
fn on_ray(screen: vec2<f32>) -> vec3<f32> {
    let p = frame.unclip * vec4<f32>(screen, 0.5, 1.0);
    return p.xyz / p.w;
}

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    let radius = frame.probe.z;
    if (radius <= 0.0) {
        discard;
    }
    let aspect = frame.probe.w;
    let mirror = frame.probe.xy;
    let matte = mirror + vec2<f32>(2.4 * radius / aspect, 0.0);
    let to_mirror = vec2<f32>((in.screen.x - mirror.x) * aspect, in.screen.y - mirror.y) / radius;
    let to_matte = vec2<f32>((in.screen.x - matte.x) * aspect, in.screen.y - matte.y) / radius;
    let is_mirror = dot(to_mirror, to_mirror) < dot(to_matte, to_matte);
    let d = select(to_matte, to_mirror, is_mirror);
    let reach = length(d);
    if (reach >= 1.0) {
        discard;
    }
    // The camera's axes, taken from the screen so the ball turns as the picture does.
    let middle = on_ray(vec2<f32>(0.0));
    let forward = normalize(middle - frame.eye.xyz);
    let right = normalize(on_ray(vec2<f32>(1.0, 0.0)) - middle);
    let up = normalize(on_ray(vec2<f32>(0.0, 1.0)) - middle);
    let normal = normalize(right * d.x + up * d.y - forward * sqrt(max(1.0 - reach * reach, 0.0)));
    let view_dir = forward;
    var colour: vec3<f32>;
    if (is_mirror) {
        let reflected = reflect(view_dir, normal);
        // The highlight from a slightly rough surface: a perfect mirror's is a point thousands of times too bright,
        // which the bloom spreads over a corner of the picture.
        let key = light_surface(frame.key.xyz, frame.key_light.rgb, normal, view_dir, 0.7, vec3<f32>(0.04));
        colour = reflected_light(reflected, normal, 0.0, vec3<f32>(0.0)) * 0.9 + key.specular;
    } else {
        let key = light_surface(frame.key.xyz, frame.key_light.rgb, normal, view_dir, 0.0, vec3<f32>(0.0));
        let fill = light_surface(frame.fill.xyz, frame.fill_light.rgb, normal, view_dir, 0.0, vec3<f32>(0.0));
        // The player's light as it reaches the model's centre, from where it stands.
        let player = player_lit(frame.centre.xyz, normal, view_dir, 0.0, vec3<f32>(0.0));
        let direct = key.diffuse + fill.diffuse + player.diffuse;
        colour = (direct + ambient_light(normal, direct)) * GREY;
    }
    // No brighter than white, keeping the hue, so the balls hardly bloom.
    colour = colour / max(1.0, max(colour.r, max(colour.g, colour.b)));
    // A thin dark rim, and the edge smoothed over a pixel.
    colour = colour * mix(1.0, 0.35, smoothstep(0.9, 1.0, reach));
    let cover = clamp((1.0 - reach) / max(fwidth(reach), 1e-4), 0.0, 1.0);
    return vec4<f32>(colour * cover, cover);
}
