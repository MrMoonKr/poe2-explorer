// The model, lit by a key light that casts a shadow, a fill light and the sky, or flat-shaded. Writes linear light,
// above 1 where it is that bright; `present` applies the tone curve.
// The lit surface follows the game's DielectricSpecGloss / PBR base graphs and its GGX lighting (see `lighting`).
#include "shadow_lookup"
#include "material"
#include "colour"
#include "lighting"
#include "scene_light"
#ifdef SKINNED
#include "skin"
#endif

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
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

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
}

// The matrix of one copy turns and scales a direction by its first three rows.
fn turn(v: VertexIn, d: vec3<f32>) -> vec3<f32> {
    return d.x * v.row0.xyz + d.y * v.row1.xyz + d.z * v.row2.xyz;
}

// SKINNED: the vertex comes in its bind pose and is carried into the pose by its bones. Then the copy's matrix stands it in the world.
fn place(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    var position = v.position;
    var normal = v.normal;
    var tangent = v.tangent;
#ifdef SKINNED
    let m = skin_matrix(v.joints, v.weights);
    position = (m * vec4<f32>(position, 1.0)).xyz;
    normal = skin_direction(m, normal);
    if (tangent.w != 0.0) {
        tangent = vec4<f32>(skin_direction(m, tangent.xyz), tangent.w);
    }
#endif
    position = turn(v, position) + v.row3.xyz;
    normal = turn(v, normal);
    // A copy that is mirrored flips which way normal x tangent runs.
    let mirror = select(1.0, -1.0, dot(cross(v.row0.xyz, v.row1.xyz), v.row2.xyz) < 0.0);
    tangent = vec4<f32>(turn(v, tangent.xyz), tangent.w * mirror);
    out.world = position;
    out.normal = normal;
    out.tangent = tangent;
    out.uv = v.uv;
    out.clip = frame.clip * vec4<f32>(position, 1.0);
    return out;
}

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    return place(v);
}

// The wireframe: the triangles' edges as lines, pulled a little toward the camera so they sit on the faces they edge.
// (wgpu offers no depth bias for lines.)
@vertex
fn vs_wire(v: VertexIn) -> VertexOut {
    var out = place(v);
    out.clip.z = out.clip.z - 0.00002 * out.clip.w;
    return out;
}

@fragment
fn fs_wire() -> @location(0) vec4<f32> {
    return frame.wire;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    // Derivatives and samples first, while every pixel of the quad still runs.
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    // A ground graph lays its textures from above by where the ground lies, north up the texture.
    var uv = select(in.uv, vec2<f32>(in.world.x, -in.world.y) / max(draw.metal.y, 1.0), draw.metal.y > 0.0);
    let flow = frame.wind.xy * frame.drift.z;
    if (draw.metal.w > 0.5) {
        uv += frame.wind.xy * 0.012 * sin(dot(in.world.xy,vec2<f32>(0.06,0.04)) + frame.drift.z * 2.0) * saturate(1.0 - uv.y);
    }
    let uvx = dpdx(uv);
    let uvy = dpdy(uv);
    let sampled = textureSample(colour_map, material_sampler, uv);
    let m = textureSample(surface_map, material_sampler, uv);
    let glow_texel = textureSample(glow_map, material_sampler, uv).rgb;
    let mask = textureSample(glow_mask, material_sampler, uv).r;

    let texel = select(vec4<f32>(1.0), sampled, draw.flags.x == 1u);
    if (draw.flags.y == 1u && texel.a < 0.5) {
        discard;
    }
    // Winding does not say which side is out, so the face is taken to look at the camera.
    var face = normalize(cross(dx, dy));
    let to_eye = frame.eye.xyz - in.world;
    if (dot(face, to_eye) < 0.0) {
        face = -face;
    }
    var n = in.normal;
    let len = length(n);
    if (len < 0.01) {
        n = face;
    } else {
        n = n / len;
        let agree = dot(n, face);
        if (agree < -0.2) {
            n = -n;
        } else if (agree <= 0.2) {
            n = face;
        }
    }
    var glow = glow_texel * draw.glow_colour.rgb;
    if (draw.flags.w == 2u) {
        glow = glow * mask;
    }
    let glowing = draw.flags.w != 0u;

    if (frame.key.w < 0.5) {
        let darkest = draw.tint.w;
        let shade = darkest + (1.0 - darkest) * (dot(n, frame.flat_light.xyz) * 0.5 + 0.5);
        let shown = encode_display(texel.rgb) * draw.tint.rgb * shade;
        var flat_colour = to_linear(shown);
        if (glowing) {
            flat_colour = keep_hue(flat_colour + glow);
        }
        return vec4<f32>(flat_colour, 1.0);
    }

    // The surface as the base graph reads it: albedo, specular colour, gloss, occlusion and the normal in texture space.
    var albedo = texel.rgb * draw.tint.rgb;
    var specular = vec3<f32>(draw.surface.x);
    if (draw.metal.x > 0.5) {
        let metal = select(0.0, texel.a, draw.flags.x == 1u);
        specular = mix(specular, albedo, metal);
        albedo = albedo * (1.0 - metal);
    }
    var normal = n;
    var occlusion = 1.0;
    var gloss = 0.3;
    let kind = draw.flags.z;
    if (kind != 0u) {
        var xy: vec2<f32>;
        if (kind == 1u) {
            // NormalGlossAO: normal in red and green, occlusion in blue, gloss (or roughness) in alpha.
            let green = select(m.g, 1.0 - m.g, draw.surface.z < 0.0);
            xy = (vec2<f32>(m.r, green) * 2.0 - 1.0) * draw.surface.y;
            occlusion = m.b;
            gloss = select(m.a, 1.0 - m.a, draw.surface.w > 0.5);
        } else {
            // The older normal/specular packing: normal in alpha and green, specular in red, no gloss of its own.
            xy = vec2<f32>(m.a, m.g) * 2.0 - 1.0;
            gloss = 0.35;
            specular = vec3<f32>(m.r * 0.3);
        }
        var t = in.tangent.xyz;
        var handed = in.tangent.w;
        if (abs(handed) < 0.5) {
            // No tangent of its own: the one the texture's layout over the surface gives.
            let spread = uvx.x * uvy.y - uvy.x * uvx.y;
            var down = vec3<f32>(0.0);
            t = vec3<f32>(0.0);
            if (abs(spread) > 1e-12) {
                t = (dx * uvy.y - dy * uvx.y) / spread;
                down = (dy * uvx.x - dx * uvy.x) / spread;
            }
            handed = select(1.0, -1.0, dot(cross(face, t), down) < 0.0);
        }
        var along = t - n * dot(t, n);
        if (dot(along, along) > 1e-12 * max(dot(t, t), 1e-12)) {
            along = normalize(along);
            let down = cross(n, along) * sign(handed);
            // NormalTexToTbn: the height of the normal from what is left of its length.
            let rise = sqrt(max(1.0 - dot(xy, xy), 0.0));
            normal = normalize(along * xy.x + down * xy.y + n * rise);
        }
    }

    if (draw.metal.z > 0.5 && frame.wind.w > 0.5) {
        let wave = in.world.xy * 0.12 - flow * 2.0;
        normal = normalize(normal + vec3<f32>(sin(wave.x + cos(wave.y)),cos(wave.y * 1.3),0.0) * 0.09);
        albedo = mix(albedo, frame.water.rgb, saturate(0.45 + frame.water.a));
        specular = vec3<f32>(saturate(frame.wind.z));
        gloss = 0.88;
    }
    let view_dir = -normalize(to_eye);
    let key = frame.key.xyz;
    var reach = 0.0;
    if (dot(normal, key) > 0.0) {
        reach = light_reaching(in.world + face * frame.eye.w * 0.008);
    }
    let key_lit = light_surface(key, frame.key_light.rgb * reach, normal, view_dir, gloss, specular);
    // The fill, and the player's light with it.
    let fill_lit = with_player(light_surface(frame.fill.xyz, frame.fill_light.rgb, normal, view_dir, gloss, specular), in.world, normal, view_dir, gloss, specular);
    // The environment: diffuse light by the normal and specular light by the reflection, both held back by occlusion,
    // as AddDiffuseEnvironmentLight and AddSpecularEnvironmentLight do with the area's cubes.
    let direct = key_lit.diffuse + fill_lit.diffuse;
    let reflected = reflect(view_dir, normal);
    let mirrored = reflected_light(reflected, normal, gloss_to_roughness(gloss), direct);
    let environment_specular = mirrored * environment_brdf(abs(dot(normal, -view_dir)), gloss, specular) * occlusion;
    let environment_diffuse = ambient_light(normal, direct) * occlusion;

    // The graphics lab uses the otherwise unused fourth component. Normal views leave it zero.
    if (frame.flat_light.w > 0.0) {
        var debug_rgb = vec3f(0.0);
        switch u32(frame.flat_light.w) {
            case 1u: { debug_rgb = vec3f(fract(uv), 0.0); }
            case 2u: { debug_rgb = face * 0.5 + 0.5; }
            case 3u: { debug_rgb = n * 0.5 + 0.5; }
            case 4u: { debug_rgb = normal * 0.5 + 0.5; }
            case 5u: { debug_rgb = albedo; }
            case 6u: { debug_rgb = vec3f(gloss); }
            case 7u: { debug_rgb = vec3f(occlusion); }
            case 8u: { debug_rgb = vec3f(max(dot(normal, key), 0.0)); }
            case 9u: { debug_rgb = vec3f(light_reaching(in.world + face * frame.eye.w * 0.008)); }
            case 10u: { debug_rgb = direct * albedo; }
            case 11u: { debug_rgb = key_lit.specular + fill_lit.specular; }
            case 12u: { debug_rgb = environment_diffuse * albedo + environment_specular; }
            case 13u: { debug_rgb = vec3f(in.clip.z); }
            case 14u: { debug_rgb = vec3f(clamp(length(to_eye) / (4.0 * frame.eye.w), 0.0, 1.0)); }
            case 15u: { debug_rgb = in.tangent.xyz * 0.5 + 0.5; }
            case 16u: {
                let size = vec2f(textureDimensions(colour_map, 0));
                let footprint = max(length(uvx * size), length(uvy * size));
                debug_rgb = vec3f(clamp(log2(max(1.0, footprint)) / 8.0, 0.0, 1.0));
            }
            case 17u: { debug_rgb = texel.rgb; }
            default: { debug_rgb = glow; }
        }
        return vec4f(debug_rgb, 1.0);
    }

    var c = (key_lit.diffuse + fill_lit.diffuse + environment_diffuse) * albedo + key_lit.specular + fill_lit.specular + environment_specular;
    if (glowing) {
        c = c + glow;
    }
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
