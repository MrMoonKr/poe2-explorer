// What every pass of one picture reads: the camera, the lights, the floor, the shadow map and the area's cubes. Group 0.

struct Frame {
    // World to clip space, depth 0 to 1.
    clip: mat4x4<f32>,
    // World to the key light's clip space, depth 0 to 1.
    light_clip: mat4x4<f32>,
    // w: how far the shadow reaches from the centre.
    eye: vec4<f32>,
    // w: 1 when the picture is lit, 0 for flat shading.
    key: vec4<f32>,
    fill: vec4<f32>,
    up: vec4<f32>,
    flat_light: vec4<f32>,
    // The floor: the ray through the middle of the picture (w: the floor's level),
    ray: vec4<f32>,
    // how it turns out to the right edge (w: grid step),
    across: vec4<f32>,
    // and to the top edge (w: the up axis, 1 or 2).
    rise: vec4<f32>,
    // The grid's colour; w: 1 when the floor takes the model's shadow.
    line: vec4<f32>,
    backdrop_top: vec4<f32>,
    backdrop_bottom: vec4<f32>,
    // The wireframe's linear colour and its opacity.
    wire: vec4<f32>,
    // Screen (x, y from -1 to 1, depth from 0 to 1) back to the world: the inverse of `clip`.
    unclip: mat4x4<f32>,
    // The key light's and the fill light's intensity: the area's directional light and none, or the preview's own two.
    key_light: vec4<f32>,
    fill_light: vec4<f32>,
    // The area's environment: its cubes' brightness, how much of the direct light comes back through them, the specular
    // cube's last mip, and 1 when there are cubes to read (the preview's sky and ground stand in otherwise).
    environment: vec4<f32>,
    // The cosine and sine of the cubes' turn about the up axis.
    water: vec4<f32>,
    wind: vec4<f32>,
    clouds: vec4<f32>,
    drift: vec4<f32>,
    cube_turn: vec4<f32>,
    // x: the power the ambient occlusion is raised to.
    occlusion: vec4<f32>,
    // The reference balls: x, y the mirror ball's centre on screen (-1 to 1, up positive), z its radius as a share of half
    // the picture's height (0 for no balls), w the picture's width over its height. The matte ball stands to its right.
    probe: vec4<f32>,
    // x: 1 when the background is the area's specular cube; y: the cube's mip it is read at.
    sky: vec4<f32>,
    // The light the area has the player carry: where it stands (w: how far it reaches, 0 for none) and its intensity.
    player: vec4<f32>,
    player_light: vec4<f32>,
    // The model's centre, where the reference balls take the player's light as the model does.
    centre: vec4<f32>, // w is the number of local lights
    lamps: array<vec4<f32>, 64>, // position/radius and colour/gain pairs
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
