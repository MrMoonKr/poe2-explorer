// PoE2-inspired packing: normal XY in RG, ambient occlusion in B, gloss in A.
// Projected UVs and a generated texture make this usable with any tutorial mesh.
@group(0) @binding(1) var normal_gloss_ao: texture_2d<f32>;
@group(0) @binding(2) var material_sampler: sampler;

struct Surface {
    normal: vec3f,
    roughness: f32,
    occlusion: f32,
}

fn read_surface(world: vec3f, normal: vec3f) -> Surface {
    let side = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(side, normal));
    let bitangent = cross(normal, tangent);
    let uv = vec2f(dot(world, tangent), dot(world, bitangent)) * 2.0;
    let packed = textureSampleLevel(normal_gloss_ao, material_sampler, uv, 0.0);
    let strength = frame.surface.x;
    let g_sign = select(1.0, -1.0, frame.surface.y > 0.5);
    let xy = (packed.rg * 2.0 - 1.0) * vec2f(1.0, g_sign) * strength;
    let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
    let mapped = normalize(tangent * xy.x + bitangent * xy.y + normal * z);
    let roughness = clamp(mix(frame.material.z, 1.0 - packed.a, strength), 0.08, 1.0);
    return Surface(mapped, roughness, mix(1.0, packed.b, strength));
}

fn ggx(surface: Surface, v: vec3f, l: vec3f, base: vec3f) -> vec3f {
    let n = surface.normal;
    let h = normalize(v + l);
    let ndotl = max(dot(n, l), 0.0);
    let ndoth = max(dot(n, h), 0.0);
    let ndotv = max(dot(n, v), 0.001);
    let a2 = pow(surface.roughness, 4.0);
    let denominator = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let distribution = a2 / (3.14159265 * denominator * denominator);
    let k = pow(surface.roughness + 1.0, 2.0) / 8.0;
    let geometry = (ndotv / (ndotv * (1.0 - k) + k)) * (ndotl / (ndotl * (1.0 - k) + k));
    let metallic = frame.material.y;
    let f0 = mix(vec3f(0.04), base, metallic);
    let vdh = clamp(dot(h, v), 0.0, 1.0);
    let schlick = pow(1.0 - vdh, 5.0);
    let exp2_fit = exp2((-5.55473 * vdh - 6.98316) * vdh);
    let fresnel = f0 + (1.0 - f0) * select(schlick, exp2_fit, frame.surface.w > 0.5);
    let specular = distribution * geometry * fresnel / max(4.0 * ndotv * ndotl, 0.001);
    let diffuse = (1.0 - fresnel) * (1.0 - metallic) * base / 3.14159265;
    return (diffuse + specular) * ndotl;
}
