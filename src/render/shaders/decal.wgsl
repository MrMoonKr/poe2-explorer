// Decals: a piece of a texture laid on whatever already lies inside a box, found from the picture's depth.
// Each decal is a box drawn by its far faces, so it covers its pixels once wherever the camera is; a pixel takes the
// decal where the point its depth puts it at falls inside the box, pressed along the box's third axis.
// Its colour covers what is below by its alpha and takes the light as the ground does, or, MULTIPLY, multiplies it.
// MULTISAMPLED: the picture's depth has more than one sample a pixel.
#include "frame"
#include "colour"
#include "scene_light"

@group(1) @binding(0) var decal_sampler: sampler;
@group(1) @binding(1) var decal_map: texture_2d<f32>;

#ifdef MULTISAMPLED
@group(2) @binding(2) var scene_depth: texture_depth_multisampled_2d;
#else
@group(2) @binding(2) var scene_depth: texture_depth_2d;
#endif

struct DecalIn {
    // The box's axes (x's w: 1 when it takes the light) and centre.
    @location(0) x: vec4<f32>,
    @location(1) y: vec4<f32>,
    @location(2) z: vec4<f32>,
    @location(3) centre: vec4<f32>,
    // The rows that take a world point into the box.
    @location(4) into_x: vec4<f32>,
    @location(5) into_y: vec4<f32>,
    @location(6) into_z: vec4<f32>,
    // Left, top, right and bottom of its piece of the texture.
    @location(7) uv: vec4<f32>,
}

struct DecalOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) into_x: vec4<f32>,
    @location(1) @interpolate(flat) into_y: vec4<f32>,
    @location(2) @interpolate(flat) into_z: vec4<f32>,
    @location(3) @interpolate(flat) uv: vec4<f32>,
    @location(4) @interpolate(flat) lit: f32,
    // 1 where the box's axes are mirrored, which turns its faces inside out.
    @location(5) @interpolate(flat) mirrored: f32,
}

// The unit cube's twelve triangles, wound counter-clockwise seen from outside.
const CUBE = array<vec3<f32>, 36>(
    vec3<f32>(-1.0, -1.0, 1.0), vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(-1.0, -1.0, 1.0), vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(-1.0, 1.0, 1.0),
    vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(-1.0, 1.0, -1.0), vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(-1.0, 1.0, -1.0), vec3<f32>(1.0, 1.0, -1.0),
    vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(1.0, 1.0, -1.0), vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(1.0, 1.0, -1.0), vec3<f32>(1.0, 1.0, 1.0),
    vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(-1.0, -1.0, 1.0), vec3<f32>(-1.0, 1.0, 1.0), vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(-1.0, 1.0, 1.0), vec3<f32>(-1.0, 1.0, -1.0),
    vec3<f32>(-1.0, 1.0, 1.0), vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(1.0, 1.0, -1.0), vec3<f32>(-1.0, 1.0, 1.0), vec3<f32>(1.0, 1.0, -1.0), vec3<f32>(-1.0, 1.0, -1.0),
    vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(-1.0, -1.0, 1.0),
);

@vertex
fn vs_main(@builtin(vertex_index) index: u32, d: DecalIn) -> DecalOut {
    let c = CUBE[index];
    let world = d.centre.xyz + d.x.xyz * c.x + d.y.xyz * c.y + d.z.xyz * c.z;
    var out: DecalOut;
    out.position = frame.clip * vec4<f32>(world, 1.0);
    out.into_x = d.into_x;
    out.into_y = d.into_y;
    out.into_z = d.into_z;
    out.uv = d.uv;
    out.lit = d.x.w;
    out.mirrored = select(0.0, 1.0, dot(cross(d.x.xyz, d.y.xyz), d.z.xyz) < 0.0);
    return out;
}

@fragment
fn fs_main(in: DecalOut, @builtin(front_facing) facing: bool) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene_depth));
    let pixel = vec2<i32>(in.position.xy);
    let depth = textureLoad(scene_depth, pixel, 0);
    let screen = vec2<f32>(in.position.x / size.x * 2.0 - 1.0, 1.0 - in.position.y / size.y * 2.0);
    let seen = frame.unclip * vec4<f32>(screen, depth, 1.0);
    let world = seen.xyz / seen.w;
    let p = vec3<f32>(dot(in.into_x.xyz, world) + in.into_x.w, dot(in.into_y.xyz, world) + in.into_y.w, dot(in.into_z.xyz, world) + in.into_z.w);
    // The piece of the texture, its v running down from the top as the atlas lays it out.
    let along = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    let uv = mix(in.uv.xy, in.uv.zw, along);
    // Derivatives and the sample first, while every pixel of the quad still runs.
    let texel = textureSampleGrad(decal_map, decal_sampler, uv, dpdx(uv), dpdy(uv));
    let normal = cross(dpdx(world), dpdy(world));
    // The far faces only: a face seen from outside the box is a near one, unless the box is mirrored.
    let near = facing != (in.mirrored > 0.5);
    if (near || depth >= 1.0 || any(abs(p) > vec3<f32>(1.0))) {
        discard;
    }
    // Fading out toward the top and bottom of the box, so it does not cut off on a slope.
    let alpha = texel.a * (1.0 - smoothstep(0.6, 1.0, abs(p.z)));
#ifdef MULTIPLY
    return vec4<f32>(mix(vec3<f32>(1.0), texel.rgb, alpha), 1.0);
#else
    var colour = texel.rgb;
    if (in.lit > 0.5 && frame.key.w > 0.5) {
        colour *= diffuse_light(normal, world);
    }
    return vec4<f32>(colour, alpha);
#endif
}
