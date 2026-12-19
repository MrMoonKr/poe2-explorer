// The preview's lights stand in for an area's: a warm key that casts the shadow, a cool fill, and the sky above and the ground below.
#include "frame"

const KEY_LIGHT = vec3<f32>(1.7, 1.65, 1.56);
const FILL_LIGHT = vec3<f32>(0.37, 0.4, 0.45);
const SKY = vec3<f32>(0.44, 0.47, 0.52);
const EARTH = vec3<f32>(0.17, 0.16, 0.15);

// The light reaching a surface from the sky in direction `dir`, the stand-in for the area's diffuse cube.
fn sky_light(dir: vec3<f32>) -> vec3<f32> {
    return mix(EARTH, SKY, dot(dir, frame.up.xyz) * 0.5 + 0.5);
}
