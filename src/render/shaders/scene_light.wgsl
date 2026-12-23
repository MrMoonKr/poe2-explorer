// The light of a scene: the key light (with its shadow) and the fill as `frame` gives them, and the area's environment cubes,
// as the game's AddDiffuseEnvironmentLight and AddSpecularEnvironmentLight read them (shaders/renderer/lighting.ffx).
// With no area around the picture, the preview's sky above and ground below stand in for the cubes.
#include "frame"
#include "lighting"
#include "shadow_lookup"

@group(0) @binding(3) var diffuse_cube: texture_cube<f32>;
@group(0) @binding(4) var specular_cube: texture_cube<f32>;
@group(0) @binding(5) var cube_sampler: sampler;

const SKY = vec3<f32>(0.44, 0.47, 0.52);
const EARTH = vec3<f32>(0.17, 0.16, 0.15);
const PI = 3.14159265;

// The light reaching a surface from the sky in direction `dir`, the stand-in for the area's diffuse cube.
fn sky_light(dir: vec3<f32>) -> vec3<f32> {
    return mix(EARTH, SKY, dot(dir, frame.up.xyz) * 0.5 + 0.5);
}

fn has_environment() -> bool {
    return frame.environment.w > 0.5;
}

// A room's direction as its cubes are laid out: the room's up is -z and a cube's is +y (the game's cubes are brightest
// on +y), turned by the environment's angle about up. Which way round the turn goes is not yet checked against the game.
fn cube_dir(d: vec3<f32>) -> vec3<f32> {
    let c = frame.cube_turn.x;
    let s = frame.cube_turn.y;
    let v = frame.cube_turn.zw;
    let y = -d.z * v.x + d.y * v.y;
    let z = d.z * v.y + d.y * v.x;
    return vec3<f32>(d.x * c - z * s, y, d.x * s + z * c);
}

// How bright the cubes are, with `direct` (the direct light the surface takes) coming back through them by the ratio.
fn environment_brightness(direct: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(frame.environment.x) + direct * frame.environment.y;
}

// The ambient light on a surface facing `normal`.
fn ambient_light(normal: vec3<f32>, direct: vec3<f32>) -> vec3<f32> {
    if (has_environment()) {
        return textureSampleLevel(diffuse_cube, cube_sampler, cube_dir(normal), 0.0).rgb * environment_brightness(direct);
    }
    return sky_light(normal);
}

// The environment reflected along `reflected` by a surface of `roughness`: the specular cube's mip by GetRoughnessMipGGX.
fn reflected_light(reflected: vec3<f32>, normal: vec3<f32>, roughness: f32, direct: vec3<f32>) -> vec3<f32> {
    if (has_environment()) {
        let size = f32(textureDimensions(specular_cube).x);
        let alpha = max(roughness * roughness, 1e-4);
        let mip = clamp(log2(size * alpha / (PI * 0.5)), 0.0, frame.environment.z);
        return textureSampleLevel(specular_cube, cube_sampler, cube_dir(reflected), mip).rgb * environment_brightness(direct);
    }
    return mix(sky_light(reflected), sky_light(normal), roughness);
}

// The glossiest the player's light treats a surface as.
const PLAYER_GLOSS = 0.55;

// The player's light on a surface at `world`: a point light that fades smoothly to nothing at its reach. It casts no shadow.
fn player_lit(world: vec3<f32>, normal: vec3<f32>, view_dir: vec3<f32>, gloss: f32, specular: vec3<f32>) -> Lit {
    var out: Lit;
    out.diffuse = vec3<f32>(0.0);
    out.specular = vec3<f32>(0.0);
    let range = frame.player.w;
    if (range <= 0.0) {
        return out;
    }
    let to_light = frame.player.xyz - world;
    let distance = length(to_light);
    let fade = clamp(1.0 - (distance * distance) / (range * range), 0.0, 1.0);
    if (fade <= 0.0) {
        return out;
    }
    // It stands on the camera's side, so its highlight on a glossy surface faces the camera: from a light that small a mirror's
    // highlight is a few pixels far too bright, which come and go as the model moves and flash through the bloom. Its highlight
    // is drawn as if from a rougher surface.
    return light_surface(to_light / max(distance, 1e-4), frame.player_light.rgb * fade * fade, normal, view_dir, min(gloss, PLAYER_GLOSS), specular);
}

// `lit` with the player's light added.
fn with_player(lit: Lit, world: vec3<f32>, normal: vec3<f32>, view_dir: vec3<f32>, gloss: f32, specular: vec3<f32>) -> Lit {
    let player = player_lit(world, normal, view_dir, gloss, specular);
    var out: Lit;
    out.diffuse = lit.diffuse + player.diffuse;
    out.specular = lit.specular + player.specular;
    // Match the World point light cutoff and falloff.
    for (var i = 0u; i < u32(frame.centre.w); i++) {
        let lamp = frame.lamps[i * 2u];
        let colour = frame.lamps[i * 2u + 1u];
        let delta = lamp.xyz - world;
        let d = length(delta);
        let cutoff = lamp.w * sqrt(2.0 * dot(abs(colour.rgb),vec3<f32>(1.0)));
        if (d >= cutoff) { continue; }
        let fade = 1.0 - pow(d / cutoff,4.0);
        let spread = 1.0 + d * 7.0710678 / lamp.w;
        let intensity = colour.rgb * colour.a * 10.0 * fade * fade / (spread * spread);
        let light = light_surface(delta / max(d,0.001),intensity,normal,view_dir,gloss,specular);
        out.diffuse += light.diffuse;
        out.specular += light.specular;
    }
    return out;
}

// The diffuse light on a surface with no specular of its own (a particle, a decal): Lambert from the key light where its
// shadow lets it through and from the fill, and the sky by the normal. `n` need not be unit length, nor face the camera.
fn diffuse_light(n: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    var normal = frame.eye.xyz - world;
    if (dot(n, n) > 1e-12) {
        normal = n * sign(dot(n, normal) + 1e-20);
    }
    normal = normalize(normal);
    var direct = frame.fill_light.rgb * max(dot(normal, frame.fill.xyz), 0.0) + player_lit(world, normal, normalize(world - frame.eye.xyz), 0.0, vec3<f32>(0.0)).diffuse;
    let key = dot(normal, frame.key.xyz);
    if (key > 0.0) {
        direct += frame.key_light.rgb * key * light_reaching(world);
    }
    return direct + ambient_light(normal, direct);
}
