// The preview's lights stand in for an area's: a warm key that casts the shadow, a cool fill, and the sky above and the ground below.
#include "frame"
#include "shadow_lookup"

const KEY_LIGHT = vec3<f32>(1.7, 1.65, 1.56);
const FILL_LIGHT = vec3<f32>(0.37, 0.4, 0.45);
const SKY = vec3<f32>(0.44, 0.47, 0.52);
const EARTH = vec3<f32>(0.17, 0.16, 0.15);

// The light reaching a surface from the sky in direction `dir`, the stand-in for the area's diffuse cube.
fn sky_light(dir: vec3<f32>) -> vec3<f32> {
    return mix(EARTH, SKY, dot(dir, frame.up.xyz) * 0.5 + 0.5);
}

// The diffuse light on a surface with no specular of its own (a particle, a decal): Lambert from the key light where its
// shadow lets it through and from the fill, and the sky by the normal. `n` need not be unit length, nor face the camera.
fn diffuse_light(n: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    var normal = frame.eye.xyz - world;
    if (dot(n, n) > 1e-12) {
        normal = n * sign(dot(n, normal) + 1e-20);
    }
    normal = normalize(normal);
    var direct = FILL_LIGHT * max(dot(normal, frame.fill.xyz), 0.0);
    let key = dot(normal, frame.key.xyz);
    if (key > 0.0) {
        direct += KEY_LIGHT * key * light_reaching(world);
    }
    return direct + sky_light(normal);
}
