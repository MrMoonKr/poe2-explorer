// Particle effects: camera-facing cards, or particle models drawn once per particle.
// Each layer is a texture, a mask from the card's coordinates, a channel built so far or a number per particle,
// remapped by a sampled curve and written into albedo, alpha or glow. Writes linear colour.
// MODEL: the model variant, whose vertices are a model's corners placed by each particle.
// MULTISAMPLED: the picture's depth has more than one sample a pixel.
// FLOWN: the cards the graphics card flies itself (`particle_sim`), made here from each particle, six corners a card,
// in the order `particle_sort` left them.
// LOW_RES: drawn into a picture half the size, with no depth of its own: each pixel tests itself against the full
// picture's depth, and the colour gathered there and how much of what is behind still shows are laid over the picture
// afterwards (`effect_composite`).
// A material whose graphs leave lighting on has its albedo lit as the game lights a particle with no specular
// (its TWEAK_Gloss and TWEAK_SpecColour at zero): the key light with its shadow, the fill and the sky. Glow is added after.
#include "frame"
#include "colour"
#include "shadow_lookup"
#include "scene_light"

const LAYERS: i32 = 8;

struct Effect {
    // Per layer: x has a texture, y shape, z channel, w target.
    kind: array<vec4<f32>, 8>,
    // Per layer: x operation, y its scalar, z the texture is sRGB, w which of the four textures.
    how: array<vec4<f32>, 8>,
    // Per layer: xy tiling, zw scroll per second.
    uv: array<vec4<f32>, 8>,
    // Per layer: xy offset, zw flipbook cells.
    offset_cells: array<vec4<f32>, 8>,
    // Per layer: xy jitter, zw rotation range.
    turn: array<vec4<f32>, 8>,
    // Eight samples of each layer's remap curve.
    remap: array<vec4<f32>, 16>,
    ramp: array<vec4<f32>, 16>,
    // x layers, y ramp mode (0 none, 1 from alpha, 2 from brightness, 3 the glow from its red), z soft edge, w alpha from brightness.
    modes: vec4<f32>,
    // x erosion, y alpha scale, z time, w blend (0 alpha, 1 additive, 2 premultiplied).
    amounts: vec4<f32>,
    // x bend (0 none, 1 shimmer, 2 blur), y its amount, zw the sprite's flipbook cells.
    bend: vec4<f32>,
    // Soft particle: xyz its distance and step; x 0 for none.
    soft: vec4<f32>,
    // Alpha step: x 1 when on, y centre, z steepness.
    alpha_step: vec4<f32>,
    // xy the picture's size in pixels, zw the camera's near and far.
    screen: vec4<f32>,
    // x 1 when lit, y albedo before the ramp, z albedo before lighting, w 1 when each particle varies its albedo.
    light: vec4<f32>,
    // Each particle's albedo: x least and y most, picked by its seed through the smoothstep of centre z and steepness w.
    vary: vec4<f32>,
    // Per layer: x how far the muddle moves its coordinates, y and z how much of it keeps the edges (`effects::look::Layer::muddle`),
    // w 1 for a coordinate mask made from the coordinates UV_CTRLs leaves rather than the model's own.
    muddle: array<vec4<f32>, 8>,
    // Every texture coordinate scaled by xy, then moved by zw, before a layer reads it (`effects::look::Look::uv_ctrl`).
    uv_ctrl: vec4<f32>,
    // A ring model (`effects::look::Ring`): [0] x on, y the vertex alpha from the curve in [5] and [6] over life; [1] and [2]
    // the inner edge, [3] and [4] the outer, each its fixed scale, by alpha, power, then its four fitting numbers.
    ring: array<vec4<f32>, 7>,
    // Per layer: x 1 when read around the middle (`UV Axis` Radial), y its `UV Collapse` (`effects::look::Layer::radial`).
    form: array<vec4<f32>, 8>,
    // Per layer, a sphere mask (`effects::look::SPHERE`): its centre and radius in the model's space, then how much each axis
    // counts and its ramp.
    sphere_at: array<vec4<f32>, 8>,
    sphere_size: array<vec4<f32>, 8>,
}

@group(1) @binding(0) var layer_sampler: sampler;
@group(1) @binding(1) var layer0: texture_2d<f32>;
@group(1) @binding(2) var layer1: texture_2d<f32>;
@group(1) @binding(3) var layer2: texture_2d<f32>;
@group(1) @binding(4) var layer3: texture_2d<f32>;

@group(2) @binding(0) var<uniform> effect: Effect;
#ifdef FLOWN
#include "particle"
@group(2) @binding(1) var<storage, read> particles: array<Particle>;
@group(2) @binding(2) var<storage, read> flights: array<Flight>;
@group(2) @binding(3) var<storage, read> order: array<u32>;
#endif

// The picture as drawn before the haze, and its depth.
@group(3) @binding(0) var behind: texture_2d<f32>;
@group(3) @binding(1) var behind_sampler: sampler;
#ifdef MULTISAMPLED
@group(3) @binding(2) var scene_depth: texture_depth_multisampled_2d;
#else
@group(3) @binding(2) var scene_depth: texture_depth_2d;
#endif

// The full picture's pixel under this one.
fn full_pixel(p: vec2<f32>) -> vec2<i32> {
#ifdef LOW_RES
    return vec2<i32>(p * 2.0);
#else
    return vec2<i32>(p);
#endif
}

#ifdef MODEL
const MODEL: bool = true;
#else
const MODEL: bool = false;
#endif

struct EffectOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) colour: vec4<f32>,
    // x the share of alpha its life leaves, y seed, z atlas cell (negative: picked from the seed), w the share of its life gone.
    @location(2) extra: vec4<f32>,
    // A model particle's centre in clip space.
    @location(3) centre: vec4<f32>,
    @location(4) world: vec3<f32>,
    @location(5) normal: vec3<f32>,
    // A model particle's corner in the model's own space, before any vertex operation; nought on a card.
    @location(6) local: vec3<f32>,
}

#ifdef MODEL
// The scale one edge of a ring takes: fixed, or the vertex alpha raised to a power and fitted between two pairs of numbers.
fn ring_edge(alpha: f32, how: vec4<f32>, fit: vec4<f32>) -> f32 {
    if (how.y < 0.5) {
        return how.x;
    }
    let low = clamp(fit.x, 0.0, 1.0);
    let high = clamp(fit.y, 0.0, 1.0);
    let shaped = pow(clamp(alpha, 0.0, 1.0), how.z);
    let t = clamp((shaped - low) / max(high - low, 1e-5), 0.0, 1.0);
    return mix(fit.z, fit.w, t);
}

// FX_Ring_CTRLs: the corners within a metre of the middle scaled by the inner edge and those at the rim by the outer,
// across the ground only. The game's smoothstep at centre 0 and steepness 0.8 leaves the inner share as 1 - r^9.
fn ring(corner: vec3<f32>, colour_alpha: f32, phase: f32) -> vec3<f32> {
    var alpha = colour_alpha;
    if (effect.ring[0].y > 0.5) {
        let p = clamp(phase, 0.0, 1.0) * 7.0;
        let k = i32(min(floor(p), 6.0));
        let at = array<f32, 8>(effect.ring[5].x, effect.ring[5].y, effect.ring[5].z, effect.ring[5].w, effect.ring[6].x, effect.ring[6].y, effect.ring[6].z, effect.ring[6].w);
        alpha = mix(at[k], at[k + 1], p - f32(k));
    }
    let r = clamp(length(corner.xy) * 0.01, 0.0, 1.0);
    let inner = 1.0 - pow(r, 9.0);
    let a = ring_edge(alpha, effect.ring[1], effect.ring[2]);
    let b = 1.0 + ring_edge(alpha, effect.ring[3], effect.ring[4]);
    let moved = mix(corner, corner * vec3<f32>(a, a, 1.0), inner);
    return mix(moved, moved * vec3<f32>(b, b, 1.0), 1.0 - inner);
}

@vertex
fn vs_main(
    @location(0) corner: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(8) normal: vec3<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) extra: vec3<f32>,
    @location(4) centre: vec3<f32>,
    @location(5) axis_x: vec3<f32>,
    @location(6) axis_y: vec3<f32>,
    @location(7) axis_z: vec3<f32>,
    @location(9) phase: f32,
) -> EffectOut {
    var out: EffectOut;
    var at = corner;
    if (effect.ring[0].x > 0.5) {
        at = ring(corner, colour.a, phase);
    }
    let p = centre + at.x * axis_x + at.y * axis_y + at.z * axis_z;
    out.uv = uv;
    out.colour = colour;
    out.extra = vec4<f32>(extra, phase);
    out.centre = frame.clip * vec4<f32>(centre, 1.0);
    out.world = p;
    out.normal = normal.x * axis_x + normal.y * axis_y + normal.z * axis_z;
    out.local = corner;
    out.position = frame.clip * vec4<f32>(p, 1.0);
    return out;
}
#else
#ifdef FLOWN
// A card's corners as `effects::sim::triangles` lays them: two triangles, x then y from -1 to 1.
const CORNERS = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> EffectOut {
    let i = order[index / 6u];
    let p = particles[i];
    let flight = flights[i];
    let corner = CORNERS[index % 6u];
    let centre = flight.centre.xyz;
    let right = normalize(frame.across.xyz);
    let up = normalize(frame.rise.xyz);
    let c = cos(p.card.z);
    let s = sin(p.card.z);
    var x = right * c + up * s;
    var y = up * c - right * s;
    let face = i32(p.card.w + 0.5);
    if (face == 2) {
        x = vec3<f32>(c, s, 0.0);
        y = vec3<f32>(-s, c, 0.0);
    } else if (face == 1) {
        // Stretched along its motion across the screen, turned about it toward the camera.
        let fwd = normalize(centre - frame.eye.xyz);
        let flat = flight.velocity.xyz - fwd * dot(flight.velocity.xyz, fwd);
        if (length(flat) < 1e-3) {
            x = right;
            y = up;
        } else {
            y = normalize(flat);
            x = normalize(cross(fwd, y));
        }
    }
    let world = centre + x * (corner.x * p.card.x) + y * (corner.y * p.card.y);
    var out: EffectOut;
    out.uv = vec2<f32>(0.5 + 0.5 * corner.x, 0.5 - 0.5 * corner.y);
    out.colour = p.colour;
    out.extra = vec4<f32>(p.extra.xyz, p.life.x);
    out.centre = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    out.world = world;
    out.normal = vec3<f32>(0.0);
    out.local = vec3<f32>(0.0);
    out.position = frame.clip * vec4<f32>(world, 1.0);
    return out;
}
#else
@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) colour: vec4<f32>, @location(3) extra: vec4<f32>) -> EffectOut {
    var out: EffectOut;
    out.uv = uv;
    out.colour = colour;
    out.extra = extra;
    out.centre = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    out.world = position;
    out.normal = vec3<f32>(0.0);
    out.local = vec3<f32>(0.0);
    out.position = frame.clip * vec4<f32>(position, 1.0);
    return out;
}
#endif
#endif

fn sample_layer(i: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    if (i == 0) {
        return textureSampleGrad(layer0, layer_sampler, uv, dx, dy);
    }
    if (i == 1) {
        return textureSampleGrad(layer1, layer_sampler, uv, dx, dy);
    }
    if (i == 2) {
        return textureSampleGrad(layer2, layer_sampler, uv, dx, dy);
    }
    return textureSampleGrad(layer3, layer_sampler, uv, dx, dy);
}

fn remap_at(index: i32) -> f32 {
    return effect.remap[index / 4][index % 4];
}

fn remap(i: i32, x: f32) -> f32 {
    let p = clamp(x, 0.0, 1.0) * 7.0;
    let k = i32(min(floor(p), 6.0));
    return mix(remap_at(i * 8 + k), remap_at(i * 8 + k + 1), p - f32(k));
}

// Where layer `i` reads, from the coordinates less their middle `d`, turned by cos `c` and sin `s`, and moved by `fixed`.
// A layer read around the middle or collapsing toward it follows the game's mask graphs: drawn in toward the middle by its
// distance raised to the collapse, made distance and angle (`RadiusToPolarNorm`), tiled and scrolled, then turned. `seam`
// moves the angle's wrap from the left to the right, for derivatives that do not jump where it wraps.
fn place(i: i32, d: vec2<f32>, seam: bool, c: f32, s: f32, time: f32, fixed: vec2<f32>) -> vec2<f32> {
    let form = effect.form[i];
    if (form.x < 0.5 && form.y == 0.0) {
        let r = vec2<f32>(c * d.x - s * d.y, s * d.x + c * d.y) + 0.5;
        return r * effect.uv[i].xy + effect.uv[i].zw * time + fixed;
    }
    var p = d * pow(max(length(d), 1e-6), form.y);
    if (form.x > 0.5) {
        var a = atan2(p.y, p.x) / 3.1415 * 0.5 + 0.5;
        if (seam && a > 0.5) {
            a -= 1.0;
        }
        p = vec2<f32>(length(p), a);
    }
    p = p * effect.uv[i].xy + effect.uv[i].zw * time;
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y) + 0.5 + fixed;
}

// GLSL's mod: the remainder that takes the divisor's sign.
fn fmod(a: f32, b: f32) -> f32 {
    return a - b * floor(a / b);
}

fn apply(op: i32, x: f32, v: f32, s: f32) -> f32 {
    switch op {
        case 0: { return x + v; }
        case 1: { return x - v; }
        case 2: { return x * v; }
        case 3: { return v; }
        case 4: { return max(x, v); }
        case 5: { return min(x, v); }
        case 6: { return clamp(x - (1.0 - v), 0.0, 1.0); }
        case 7: { return x * smoothstep(s - 0.05, s + 0.05, v); }
        default: { return x; }
    }
}

fn apply3(op: i32, x: vec3<f32>, v: vec3<f32>, s: f32) -> vec3<f32> {
    return vec3<f32>(apply(op, x.r, v.r, s), apply(op, x.g, v.g, s), apply(op, x.b, v.b, s));
}

fn is_nan(x: f32) -> bool {
    return (bitcast<u32>(x) & 0x7fffffffu) > 0x7f800000u;
}

// The game's SmoothStep node: a power curve through the centre, steeper as steepness nears 1.
fn smooth_step(x: f32, centre: f32, steepness: f32) -> f32 {
    let c = max(centre, 1e-4);
    let power = clamp(2.0 / max(1e-3, 1.0 - steepness) - 1.0, -1e5, 1e5);
    var high = 1.0;
    if (c < 1.0) {
        high = clamp((1.0 - max(c, x)) / (1.0 - c), 0.0, 1.0);
    }
    let y = 1.0 - c - pow(high, power) * (1.0 - c) + pow(clamp(min(c, x) / c, 0.0, 1.0), power) * c;
    if (is_nan(y)) {
        return c;
    }
    return clamp(y, 0.0, 1.0);
}

fn linear_depth(d: f32) -> f32 {
    let near = effect.screen.z;
    let far = effect.screen.w;
    let ndc = d * 2.0 - 1.0;
    return (2.0 * near * far) / max(1e-5, (far + near) - ndc * (far - near));
}

@fragment
fn fs_main(in: EffectOut) -> @location(0) vec4<f32> {
    // Derivatives first, while every pixel of the quad still runs.
    // The coordinates every layer reads from, as UV_CTRLs scales and moves them.
    let uv0 = in.uv * effect.uv_ctrl.xy + effect.uv_ctrl.zw;
    let across = dpdx(uv0);
    let down = dpdy(uv0);
    let world_dx = dpdx(in.world);
    let world_dy = dpdy(in.world);
#ifdef LOW_RES
    if (in.position.z >= textureLoad(scene_depth, full_pixel(in.position.xy), 0)) {
        discard;
    }
#endif
    let screen = effect.screen.xy;
    let layers = i32(effect.modes.x + 0.5);
    let bend = i32(effect.bend.x + 0.5);
    let time = effect.amounts.z;

    let seed = in.extra.y;
    let seed2 = fract(seed * 13.731 + 0.27);
    let seed3 = fract(seed * 7.129 + 0.61);
    let dot_mask = clamp(1.0 - length(in.uv - 0.5) * 2.0, 0.0, 1.0);
    var albedo = vec3<f32>(1.0);
    var glow = vec3<f32>(0.0);
    var subsurface = vec3<f32>(0.0);
    var alpha = 1.0;
    if (layers == 0 && !(bend != 0 && MODEL)) {
        alpha = dot_mask * dot_mask;
    }
    var normal = in.normal;
    if (dot(normal, normal) <= 1e-12) {
        normal = cross(world_dx, world_dy);
    }
    var facing = 1.0;
    if (dot(normal, normal) > 1e-12) {
        facing = abs(dot(normalize(normal), normalize(frame.eye.xyz - in.world)));
    }
    // Where the layers read their textures, moved by a distorting layer (`effects::look::DISTORT`) for those after it.
    var shift = vec2<f32>(0.0);
    // The muddle a `UTILITY_MuddleTexture` layer made, for the masks after it that read it; a half moves nothing.
    var muddle = 0.5;
    for (var i = 0; i < LAYERS; i++) {
        if (i >= layers) {
            break;
        }
        let kind = effect.kind[i];
        let how = effect.how[i];
        let turn = effect.turn[i];
        let distorts = i32(kind.w + 0.5) == 6;
        if (distorts && i32(kind.y + 0.5) != 9) {
            // MuddleTexFlipbook: read across as many strips as cells, tiled and scrolled, the red and green less a half.
            if (kind.x > 0.5) {
                let strips = max(effect.offset_cells[i].z, 1.0);
                let at = vec2<f32>(fract(uv0.x * strips), uv0.y) * effect.uv[i].xy + effect.uv[i].zw * time;
                let m = sample_layer(i32(how.w + 0.5), at, across * effect.uv[i].xy * strips, down * effect.uv[i].xy * strips);
                shift += (m.rg - 0.5) * how.y;
            }
            continue;
        }
        let placing = effect.offset_cells[i];
        let angle = mix(turn.z, turn.w, seed2);
        let c = cos(angle);
        let s = sin(angle);
        let d = uv0 + shift - 0.5;
        let fixed = placing.xy + turn.xy * (vec2<f32>(seed, seed2) * 2.0 - 1.0);
        var uv = place(i, d, false, c, s, time, fixed);
        var dx = dpdx(uv);
        var dy = dpdy(uv);
        if (effect.form[i].x > 0.5) {
            // Around the middle the angle wraps from one to nought: the derivatives of the reading wrapped elsewhere there.
            let other = place(i, d, true, c, s, time, fixed);
            let ox = dpdx(other);
            let oy = dpdy(other);
            if (dot(ox, ox) + dot(oy, oy) < dot(dx, dx) + dot(dy, dy)) {
                dx = ox;
                dy = oy;
            }
        }
        if (distorts) {
            // UTILITY_MuddleTexture: its noise's red through its remap, read whole rather than as the sprite's cells.
            if (kind.x > 0.5) {
                let t = sample_layer(i32(how.w + 0.5), uv, dx, dy);
                muddle = clamp(remap(i, t.r), 0.0, 1.0);
            }
            continue;
        }
        // A mask that reads the muddle moves by it, the game's `Muddle Edges Preservation` blending toward the muddle and
        // then toward the muddle less one.
        let reads = effect.muddle[i];
        var moved = 0.0;
        if (reads.x != 0.0) {
            moved = mix(mix((muddle - 0.5) * 2.0, muddle, reads.y), muddle - 1.0, reads.z) * reads.x;
            uv += vec2<f32>(moved);
            dx += vec2<f32>(dpdx(moved));
            dy += vec2<f32>(dpdy(moved));
        }
        let local = select(in.uv, uv0, reads.w > 0.5) + vec2<f32>(moved);
        var value: vec4<f32>;
        let shape = i32(kind.y + 0.5);
        if (kind.x > 0.5) {
            var cells = effect.bend.zw;
            if (placing.z * placing.w > 1.0) {
                cells = placing.zw;
            }
            let count = cells.x * cells.y;
            if (count > 1.0) {
                var cell = floor(seed * count);
                if (in.extra.z >= 0.0) {
                    cell = fmod(in.extra.z, count);
                }
                uv = (fract(uv) + vec2<f32>(fmod(cell, cells.x), floor(cell / cells.x))) / cells;
                dx = dx / cells;
                dy = dy / cells;
            }
            var t = sample_layer(i32(how.w + 0.5), uv, dx, dy);
            if (how.z > 0.5) {
                t = vec4<f32>(to_linear(max(t.rgb, vec3<f32>(0.0))), t.a);
            }
            let channel = i32(kind.z + 0.5);
            var picked = t.rgb * t.a;
            switch channel {
                case 0: { picked = t.rgb; }
                case 1: { picked = vec3<f32>(t.r); }
                case 2: { picked = vec3<f32>(t.g); }
                case 3: { picked = vec3<f32>(t.b); }
                case 4: { picked = vec3<f32>(t.a); }
                default: {}
            }
            value = vec4<f32>(remap(i, picked.r), remap(i, picked.g), remap(i, picked.b), t.a);
            if (channel != 0) {
                value.a = value.r;
            }
        } else if (shape == 8) {
            value = vec4<f32>(mix(remap_at(i * 8), remap_at(i * 8 + 1), seed3));
        } else if (shape == 12) {
            // PXL_Mask_Sphere: its curve at the distance from its centre in radii, each axis weighed, raised to its ramp, the
            // muddle added. Only a model has its own space; on a card it does nothing.
            if (!MODEL) {
                continue;
            }
            let d = (in.local - effect.sphere_at[i].xyz) * effect.sphere_size[i].xyz;
            let t = pow(length(d) / max(effect.sphere_at[i].w, 1e-4), effect.sphere_size[i].w) + moved;
            let p = clamp(t, 0.0, 1.0) * 7.0;
            let k = i32(min(floor(p), 6.0));
            var m = mix(remap_at(i * 8 + k), remap_at(i * 8 + k + 1), p - f32(k));
            if (effect.form[i].z < 0.5) {
                m = clamp(m, 0.0, 1.0);
            }
            value = vec4<f32>(m);
        } else if (shape == 13) {
            value = vec4<f32>(remap(i, subsurface.r), remap(i, subsurface.g), remap(i, subsurface.b), remap(i, subsurface.r));
        } else if (shape == 11) {
            value = vec4<f32>(remap_at(i * 8), remap_at(i * 8 + 1), remap_at(i * 8 + 2), 1.0);
        } else if (shape == 10) {
            // LifetimeData_ToChannel: its curve at the share of the particle's life gone.
            value = vec4<f32>(remap(i, in.extra.w));
        } else if (shape >= 5) {
            // The particle's colour carries the albedo curve over its life, which the game applies before channels are copied.
            var source = glow;
            if (shape == 5) {
                source = albedo * in.colour.rgb;
            } else if (shape == 6) {
                source = vec3<f32>(alpha);
            }
            value = vec4<f32>(remap(i, source.r), remap(i, source.g), remap(i, source.b), remap(i, source.r));
        } else {
            var x = -1.0;
            switch shape {
                case 1: { x = local.x; }
                case 2: { x = local.y; }
                case 3: { x = clamp(length(local - 0.5) * 2.0, 0.0, 1.0); }
                case 4: { x = facing; }
                default: {}
            }
            value = vec4<f32>(dot_mask);
            if (x >= 0.0) {
                value = vec4<f32>(remap(i, x));
            }
        }
        let goal = i32(kind.w + 0.5);
        let op = i32(how.x + 0.5);
        if (goal == 3) {
            albedo = value.rgb;
            alpha *= value.a;
        } else if (goal == 1) {
            alpha = apply(op, alpha, value.r, how.y);
        } else if (goal == 0) {
            albedo = apply3(op, albedo, value.rgb, how.y);
        } else if (goal == 2) {
            glow = apply3(op, glow, value.rgb, how.y);
        } else if (goal == 4) {
            subsurface = apply3(op, subsurface, value.rgb, how.y);
        }
    }
    if (effect.modes.w > 0.5) {
        alpha *= clamp(dot(albedo + glow, vec3<f32>(0.3, 0.59, 0.11)), 0.0, 1.0);
    }
    alpha = clamp(alpha, 0.0, 1.0);
    let life = in.extra.x;
    alpha = mix(alpha * min(life, 1.0), clamp(alpha - (1.0 - life), 0.0, 1.0), effect.amounts.x);
    if (effect.modes.z > 0.5) {
        alpha *= smoothstep(0.0, 0.4, 1.0 - abs(in.uv.y * 2.0 - 1.0));
    }
    albedo *= effect.light.y;
    if (effect.light.w > 0.5) {
        albedo *= mix(effect.vary.x, effect.vary.y, smooth_step(seed, effect.vary.z, effect.vary.w));
    }
    // The ramp recolours albedo and glow together, from the alpha or the brightness built so far.
    var base = albedo;
    var emitted = glow;
    let ramp_mode = i32(effect.modes.y + 0.5);
    if (ramp_mode == 3) {
        let p = clamp(glow.r, 0.0, 1.0) * 15.0;
        let j = i32(min(floor(p), 14.0));
        emitted = mix(effect.ramp[j].rgb, effect.ramp[j + 1].rgb, p - f32(j));
    } else if (ramp_mode != 0) {
        var k = dot(albedo + glow, vec3<f32>(0.3, 0.59, 0.11));
        if (ramp_mode == 1) {
            k = alpha;
        }
        let p = clamp(k, 0.0, 1.0) * 15.0;
        let j = i32(min(floor(p), 14.0));
        base = mix(effect.ramp[j].rgb, effect.ramp[j + 1].rgb, p - f32(j));
        emitted = vec3<f32>(0.0);
    }
    base *= effect.light.z;
    // The game lights the subsurface with the albedo.
    if (effect.light.x > 0.5) {
        base += max(subsurface, vec3<f32>(0.0));
    }
    if (effect.light.x > 0.5 && frame.key.w > 0.5 && bend == 0) {
        base *= diffuse_light(normal, in.world);
    }
    var colour = base + emitted;
    if (effect.alpha_step.x > 0.5) {
        alpha = smooth_step(alpha, effect.alpha_step.y, effect.alpha_step.z);
    }
    colour *= in.colour.rgb;
    alpha *= clamp(in.colour.a * effect.amounts.y, 0.0, 1.0);
    if (effect.soft.x > 0.0) {
        let scene_d = linear_depth(textureLoad(scene_depth, full_pixel(in.position.xy), 0));
        let frag_d = linear_depth(in.position.z);
        // The game's DepthDistance measures the gap along the view ray, not along the view axis.
        let gap = length(in.world - frame.eye.xyz) * (scene_d / max(frag_d, 1e-5) - 1.0);
        alpha *= smooth_step(gap / effect.soft.x, effect.soft.y, effect.soft.z);
    }
    // From the particle's centre on screen to this pixel, in pixels: a model knows its centre, a card finds it where its coordinates are a half.
    var outward = vec2<f32>(0.0);
    if (MODEL) {
        let centre = in.centre.xy / in.centre.w;
        outward = in.position.xy - vec2<f32>(centre.x * 0.5 + 0.5, 0.5 - centre.y * 0.5) * screen;
    } else {
        let spread = across.x * down.y - down.x * across.y;
        if (abs(spread) >= 1e-12) {
            let d = in.uv - 0.5;
            outward = vec2<f32>(down.y * d.x - down.x * d.y, across.x * d.y - across.y * d.x) / spread;
        }
    }
    if (alpha < 0.002) {
        discard;
    }
    if (bend != 0) {
        let amount = effect.bend.y;
        var push = alpha * outward * amount * 0.002;
        if (bend == 1) {
            // Red pushes right and green up, and the picture's rows run down.
            let lean = (albedo.rg * 2.0 - 1.0) * amount * screen.y * 0.03;
            push = alpha * vec2<f32>(lean.x, -lean.y);
        }
        // A different start per pixel turns the steps between taps into fine grain.
        let start = fract(52.9829189 * fract(dot(in.position.xy, vec2<f32>(0.06711056, 0.00583715))));
        var seen = vec3<f32>(0.0);
        for (var k = 0; k < 12; k++) {
            var along = (f32(k) + start) / 12.0;
            if (bend == 1) {
                along = 0.85 + 0.025 * (f32(k) + start) / 2.0;
            }
            seen += textureSampleLevel(behind, behind_sampler, (in.position.xy + push * along) / screen, 0.0).rgb;
        }
        return vec4<f32>(seen / 12.0, clamp(alpha, 0.0, 1.0));
    }
    let blend = i32(effect.amounts.w + 0.5);
    var lit = colour;
    if (blend != 0) {
        lit = colour * alpha;
    }
    // Linear light past 1 where it is that bright; `present` applies the tone curve once for everything.
    lit = max(lit, vec3<f32>(0.0));
    if (blend == 0) {
        return vec4<f32>(lit, alpha);
    }
    if (blend == 1) {
        return vec4<f32>(lit, 0.0);
    }
    return vec4<f32>(lit, alpha * 0.4);
}
