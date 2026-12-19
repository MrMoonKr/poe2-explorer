// The model's depth as the key light sees it. Cut-out texels leave holes in the shadow as they do in the model.
#include "material"
#ifdef SKINNED
#include "skin"
#endif

@group(0) @binding(0) var<uniform> light_clip: mat4x4<f32>;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(3) uv: vec2<f32>,
#ifdef SKINNED
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
#endif
    // Where this copy of the model stands: the rows of its matrix, acting on the point as a row.
    @location(6) row0: vec4<f32>,
    @location(7) row1: vec4<f32>,
    @location(8) row2: vec4<f32>,
    @location(9) row3: vec4<f32>,
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    var position = v.position;
#ifdef SKINNED
    position = (skin_matrix(v.joints, v.weights) * vec4<f32>(position, 1.0)).xyz;
#endif
    position = position.x * v.row0.xyz + position.y * v.row1.xyz + position.z * v.row2.xyz + v.row3.xyz;
    let uv = v.uv;
    out.clip = light_clip * vec4<f32>(position, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_main(in: VertexOut) {
    let alpha = textureSample(colour_map, material_sampler, in.uv).a;
    if (draw.flags.y == 1u && alpha < 0.5) {
        discard;
    }
}
