// The model, lit by a key light that casts a shadow, a fill light and the sky, or flat-shaded. Writes linear colour.
#include "shadow_lookup"
#include "material"
#include "colour"

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
}

fn place(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.world = v.position;
    out.normal = v.normal;
    out.tangent = v.tangent;
    out.uv = v.uv;
    out.clip = frame.clip * vec4<f32>(v.position, 1.0);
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
    let uvx = dpdx(in.uv);
    let uvy = dpdy(in.uv);
    let sampled = textureSample(colour_map, material_sampler, in.uv);
    let m = textureSample(surface_map, material_sampler, in.uv);
    let glow_texel = textureSample(glow_map, material_sampler, in.uv).rgb;
    let mask = textureSample(glow_mask, material_sampler, in.uv).r;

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

    var normal = n;
    var occlusion = 1.0;
    var gloss = 0.3;
    var shine = 0.06;
    let kind = draw.flags.z;
    if (kind != 0u) {
        var xy: vec2<f32>;
        if (kind == 1u) {
            xy = m.rg * 2.0 - 1.0;
            occlusion = m.b;
            gloss = m.a;
            shine = 0.04 + 0.5 * m.a;
        } else {
            xy = vec2<f32>(m.a, m.g) * 2.0 - 1.0;
            gloss = 0.35;
            shine = m.r * 0.9;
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
            let rise = sqrt(max(1.0 - dot(xy, xy), 0.0));
            normal = normalize(along * xy.x + down * xy.y + n * rise);
        }
    }
    let view = normalize(to_eye);
    let key = frame.key.xyz;
    let direct = max(dot(normal, key), 0.0);
    var reach = 0.0;
    if (direct > 0.0) {
        reach = light_reaching(in.world + face * frame.eye.w * 0.008);
    }
    let sky = dot(normal, frame.up.xyz) * 0.5 + 0.5;
    let ambient = mix(vec3<f32>(0.17, 0.16, 0.15), vec3<f32>(0.44, 0.47, 0.52), sky) * occlusion;
    let spread_light = vec3<f32>(1.0, 0.97, 0.92) * (1.7 * direct * reach)
        + vec3<f32>(0.37, 0.4, 0.45) * max(dot(normal, frame.fill.xyz), 0.0)
        + ambient;
    let halfway = normalize(key + view);
    let glint = pow(max(dot(normal, halfway), 0.0), 8.0 + gloss * gloss * 240.0) * shine * (1.0 + gloss * 3.0) * reach;
    let rim = pow(1.0 - max(dot(normal, view), 0.0), 3.0) * 0.1 * occlusion * sky;
    var c = shoulder(texel.rgb * draw.tint.rgb * spread_light + vec3<f32>(glint + rim));
    if (glowing) {
        c = keep_hue(c + glow);
    }
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
