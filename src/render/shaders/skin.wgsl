// Skinning on the card: each vertex carries up to four bones and their weights, and the pose's bone matrices
// (bind pose to the bone's place in the pose, as `Skeleton::skinning` makes them) are blended by those weights.
// This is what `MeshData::posed` does on the processor, done per vertex here. Group 3.

@group(3) @binding(0) var<storage, read> bones: array<mat4x4<f32>>;

// The weighted blend of a vertex's bone matrices. Weights are shares of their total; a vertex with none,
// or a bone past the end of the pose, follows the first bone.
fn skin_matrix(joints: vec4<u32>, weights: vec4<f32>) -> mat4x4<f32> {
    let total = weights.x + weights.y + weights.z + weights.w;
    if (total <= 0.0) {
        return bones[0];
    }
    let count = arrayLength(&bones);
    var m = mat4x4<f32>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var k = 0; k < 4; k++) {
        let weight = weights[k];
        if (weight > 0.0) {
            let bone = select(0u, joints[k], joints[k] < count);
            m = m + bones[bone] * (weight / total);
        }
    }
    return m;
}

// A direction carried by the blend and made unit length again; a zero direction (none in the file) stays zero.
fn skin_direction(m: mat4x4<f32>, d: vec3<f32>) -> vec3<f32> {
    if (dot(d, d) == 0.0) {
        return d;
    }
    return normalize((m * vec4<f32>(d, 0.0)).xyz);
}
