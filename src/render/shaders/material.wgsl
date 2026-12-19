// One material's textures (group 1) and one draw's settings (group 2). A texture the material lacks is bound as plain white.

struct Draw {
    // w: how dark the side away from the flat light gets.
    tint: vec4<f32>,
    glow_colour: vec4<f32>,
    // x: has a colour texture, y: cuts out where alpha is under half,
    // z: surface map packing (0 none, 1 normal/gloss/occlusion, 2 normal/specular), w: glow (0 none, 1 texture, 2 texture with mask).
    flags: vec4<u32>,
    // How the game's base material graph reads the maps: x the dielectric specular colour, y the normal's intensity,
    // z -1 when the normal's green runs the other way, w 1 when the surface map's alpha is roughness rather than gloss.
    surface: vec4<f32>,
    // x: 1 when the colour texture's alpha is metalness. y: for a ground graph, the world units across one repeat of its
    // textures, laid from above by where the ground is; 0 to follow the mesh's coordinates.
    metal: vec4<f32>,
}

@group(1) @binding(0) var material_sampler: sampler;
@group(1) @binding(1) var colour_map: texture_2d<f32>;
@group(1) @binding(2) var surface_map: texture_2d<f32>;
@group(1) @binding(3) var glow_map: texture_2d<f32>;
@group(1) @binding(4) var glow_mask: texture_2d<f32>;

@group(2) @binding(0) var<uniform> draw: Draw;
