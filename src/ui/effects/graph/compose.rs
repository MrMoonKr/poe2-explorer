//! A material's graphs put together into one HLSL shader, as the game's shader builder does.
//!
//! Every node becomes a function holding its fragment's code, with its uniforms read from the material's constant slots
//! and its semantic ports (`surface_data`, `RANDOM_SEED`, …) bound to the shader's own values. Each node's results are
//! kept in globals, so a later stage reads what an earlier one left. A node runs at the stage it names, an extension
//! point's node at the point's default stage, and any other node as soon as what it reads is ready, in the pixel shader
//! when anything there reads it. A value the vertex shader works out and the pixel shader reads is handed over as an
//! interpolated value.
//!
//! The graphs of a material run one after another within each stage: an `Input<X>` node of a later graph reads what an
//! `<X>` node of an earlier one wrote. An extension point with `write:` code hands its value on to the shader's data
//! (`surfaceData.uv = value;`); one without is kept in a global the template fills (`generate: {{}}`) or that its own
//! `generate:` code starts.
//!
//! The text is the game's own code, put together from the installed game's files each time; none of it is kept here.

use super::ffx::{Block, Dir, Library, Port, Shader};
use super::graph::{End, Graph, Instance, Key, Material, Node};
use crate::parsers::effects::curve::{ColourCurve, Curve};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

/// Samples of each colour and grey curve, as the engine's `LUT_WIDTH`.
pub const LUT: usize = 128;

/// The stages of each shader in the order they run, as immo-poe measured the client's stage table (ParticleLinker's
/// VertexStages and PixelStages). A stage may be split further by `_Init`, `_Calc`, `_Final` and `_Pass`.
// `Animation` is where the engine poses a skinned vertex, in its own space before it is moved.
const VERTEX_STAGES: [&str; 6] = ["VertexInit", "Animation", "LocalTransform", "WorldTransform", "ProjectionTransform", "VertexOutput"];
const PIXEL_STAGES: [&str; 11] = ["PixelInit", "UVSetup", "Texturing", "PreLighting", "AlphaClip", "Lighting", "CustomLighting", "LightingEnd", "PostLighting", "FogStage", "PixelOutput"];

/// Where a stage runs and its place in the order: shader, stage, part.
pub fn rank(stage: &str) -> Option<(Shader, u32)> {
    // Within a stage the table runs _Init, the stage itself, _Calc, _Final and _Pass.
    let (base, part) = if let Some(b) = stage.strip_suffix("_Init") {
        (b, 0)
    } else if let Some(b) = stage.strip_suffix("_Calc") {
        (b, 2)
    } else if let Some(b) = stage.strip_suffix("_Final") {
        (b, 3)
    } else if let Some(b) = stage.strip_suffix("_Pass") {
        (b, 4)
    } else {
        (stage, 1)
    };
    if let Some(i) = VERTEX_STAGES.iter().position(|s| *s == base) {
        return Some((Shader::Vertex, i as u32 * 10 + part));
    }
    if let Some(i) = PIXEL_STAGES.iter().position(|s| *s == base) {
        return Some((Shader::Pixel, i as u32 * 10 + part));
    }
    None
}

/// The run of stages the template calls between its own steps: everything before `limit`'s stage.
pub fn phase(shader: Shader, rank: u32) -> &'static str {
    match shader {
        Shader::Vertex => match rank / 10 {
            0 => "graph_vertex_init",
            1 | 2 => "graph_local",
            3 => "graph_world",
            4 => "graph_projection",
            _ => "graph_vertex_output",
        },
        // Up to the alpha clip the surface; then the light, its own custom part and its end; from PostLighting on
        // the lit colour, after the template has put it together.
        _ => match rank / 10 {
            0..=4 => "graph_pixel",
            5..=7 => "graph_lighting",
            _ => "graph_fog",
        },
    }
}

const PHASES: [(&str, Shader); 8] = [
    ("graph_vertex_init", Shader::Vertex),
    ("graph_local", Shader::Vertex),
    ("graph_world", Shader::Vertex),
    ("graph_projection", Shader::Vertex),
    ("graph_vertex_output", Shader::Vertex),
    ("graph_pixel", Shader::Pixel),
    ("graph_lighting", Shader::Pixel),
    ("graph_fog", Shader::Pixel),
];

/// A texture the material binds, in the order of `material_texture_N`.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub path: Option<String>,
    pub srgb: bool,
    pub cube: bool,
}

/// The shader, and what the material binds to it.
#[derive(Debug, Clone)]
pub struct Composed {
    /// The whole HLSL text; `STAGE_VERTEX` or `STAGE_PIXEL` picks the shader it is compiled as.
    pub hlsl: String,
    /// The material's constants, sixteen bytes each, as `material_slots` reads them.
    pub slots: Vec<[u32; 4]>,
    pub textures: Vec<Texture>,
    /// The colour and grey curves, `LUT` samples each, as `spline_lut` reads them.
    pub luts: Vec<[f32; LUT]>,
    /// Values handed from the vertex shader to the pixel shader past the template's own.
    pub varyings: usize,
    pub blend: Option<String>,
    pub unlit: bool,
    pub depth_write: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    Fragment,
    /// `Input<X>`: reads extension point X.
    Read,
    /// `<X>`: writes it.
    Write,
}

struct Placed<'a> {
    inst: usize,
    node: &'a Node,
    block: &'a Block,
    role: Role,
    /// The stage it names, or its extension point's.
    named: Option<(Shader, u32)>,
    shader: Shader,
    rank: u32,
    /// Its place in its graph's order, so what it reads runs first.
    topo: usize,
}

/// The source of one input: the node, its port, the swizzles on the way, and the swizzle the link writes into.
struct Feed {
    from: usize,
    port: String,
    swizzles: Vec<String>,
    into: Option<String>,
}

/// What links into a node, port by port.
type Feeds = HashMap<String, Vec<Feed>>;

fn ident(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn point_global(name: &str) -> String {
    format!("ep_{}", ident(name))
}

/// The HLSL type a library type is written as.
fn hlsl_type(ty: &str) -> &str {
    match ty {
        "splineColour" => "int4",
        "splineGrayscale" => "int",
        other => other,
    }
}

/// Scalar base and component count of a plain type, `None` for anything else.
fn shape(ty: &str) -> Option<(&'static str, usize)> {
    let ty = hlsl_type(ty);
    for base in ["float", "int", "uint", "bool", "half"] {
        if let Some(rest) = ty.strip_prefix(base) {
            let base: &'static str = match base {
                "float" => "float",
                "int" => "int",
                "uint" => "uint",
                "bool" => "bool",
                _ => "half",
            };
            return match rest {
                "" => Some((base, 1)),
                "2" => Some((base, 2)),
                "3" => Some((base, 3)),
                "4" => Some((base, 4)),
                _ => None,
            };
        }
    }
    None
}

fn typed(base: &str, n: usize) -> String {
    if n == 1 {
        base.to_string()
    } else {
        format!("{base}{n}")
    }
}

/// `expr` of type `from` made into type `to`: a scalar spreads, a longer vector is cut and a shorter one filled with 0.
fn convert(expr: &str, from: &str, to: &str) -> String {
    if hlsl_type(from) == hlsl_type(to) {
        return expr.to_string();
    }
    let (Some((fb, fnum)), Some((tb, tn))) = (shape(from), shape(to)) else { return format!("({})({expr})", hlsl_type(to)) };
    let target = typed(tb, tn);
    if fnum == 1 {
        return format!("(({target})({tb})({expr}))");
    }
    if fnum >= tn {
        let cut = &"xyzw"[..tn];
        return format!("(({target})(({expr}).{cut}))");
    }
    let _ = fb;
    let fill = (fnum..tn).map(|_| format!("({tb})0")).collect::<Vec<_>>().join(", ");
    format!("{target}(({})({expr}), {fill})", typed(tb, fnum))
}

/// The type after a swizzle.
fn swizzled(ty: &str, swizzle: &str) -> String {
    match shape(ty) {
        Some((base, _)) => typed(base, swizzle.len()),
        None => ty.to_string(),
    }
}

fn is_resource(ty: &str) -> bool {
    matches!(ty, "texture" | "textureCube" | "texture3d" | "texture3D" | "sampler") || ty.starts_with("texture<")
}

/// Ports a node's function takes: those a link may fill, not resources or values the shader fills itself.
fn linked_ports(block: &Block) -> impl Iterator<Item = &Port> {
    block.ports.iter().filter(|p| p.semantic.is_none() && !is_resource(&p.ty))
}

/// The global the shader keeps a semantic in.
fn semantic_global(sem: &str) -> String {
    format!("g_{}", ident(&sem.to_ascii_lowercase()))
}

/// The semantics the template fills, and their types. Any other gets a global of the port's type left at zero.
const TEMPLATE_SEMANTICS: [(&str, &str); 9] = [
    ("surface_data", "SurfaceData"),
    ("semantics_data", "SemanticsData"),
    ("emission_data", "EmissionData"),
    ("random_seed", "float"),
    ("particle_id", "uint"),
    ("particle_local_id", "uint"),
    ("sv_position", "float4"),
    ("sv_vertexid", "uint"),
    ("sv_instanceid", "uint"),
];

/// Extension points the template fills itself, so they are kept even when no graph reads them.
pub const TEMPLATE_POINTS: [&str; 27] = [
    "VertexPosition",
    "VertexNormal",
    "VertexTangent",
    "VertexBinormal",
    "VertexUV",
    "VertexUV2",
    "VertexColor",
    "VertexProjectedPosition",
    "ParticlesRender::VertexParticlePosition",
    "ParticlesRender::VertexParticleRotation",
    "ParticlesRender::VertexParticleScale",
    "ParticlesRender::VertexParticleVelocity",
    "ParticlesRender::VertexParticlePhase",
    "ParticlesRender::VertexParticleDuration",
    "ParticlesRender::VertexParticleSize",
    "ParticlesRender::VertexEmitterPhase",
    "ParticlesRender::VertexCustomData",
    "ParticlesRender::VertexParticleInverseMass",
    "ParticlesRender::VertexParticleAngularVelocity",
    "ParticlesRender::VertexParticleAlongDirection",
    "ParticlesRender::VertexEmitterUVs",
    "ParticlesRender::ParticlePhase",
    "ParticlesRender::ParticleDuration",
    "ParticlesRender::EmitterPhase",
    "ParticlesRender::CustomData",
    "WorldPos",
    "UV",
];

/// What went wrong putting a material together.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    UnknownNode(String),
    UnknownStage(String),
    Cycle(String),
    Value(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::UnknownNode(t) => write!(f, "no fragment for node {t}"),
            Problem::UnknownStage(s) => write!(f, "unknown stage {s}"),
            Problem::Cycle(g) => write!(f, "a cycle in {g}"),
            Problem::Value(v) => write!(f, "{v}"),
        }
    }
}

/// The game's own files the composed shader takes its text from.
pub struct Sources<'a> {
    pub library: &'a Library,
    /// `commondeclarations.inc` then `samplerdeclarations.inc`.
    pub common: &'a str,
    pub samplers: &'a str,
    /// Reads a file an `#include` names, by its path as written.
    pub include: &'a mut dyn FnMut(&str) -> Option<String>,
}

/// What a node reads as its block, and whether it reads or writes an extension point.
fn block_of<'a>(lib: &'a Library, ty: &str) -> Option<(&'a Block, Role)> {
    if let Some(f) = lib.fragments.get(ty) {
        return Some((f, Role::Fragment));
    }
    if let Some(p) = lib.points.get(ty) {
        return Some((p, Role::Write));
    }
    let point = ty.strip_prefix("Input")?;
    lib.points.get(point).map(|p| (p, Role::Read))
}

/// A link's source as a node of the same graph and one of its ports.
fn resolve(graph: &Graph, index_of: &HashMap<Key, usize>, link: &super::graph::Link) -> Option<Feed> {
    let (src, swizzles): (&End, Vec<&str>) = graph.source(link)?;
    let from = *index_of.get(&src.key())?;
    Some(Feed { from, port: src.variable.clone(), swizzles: swizzles.into_iter().map(str::to_string).collect(), into: link.dst.swizzle.clone() })
}

/// The type a node gives out of `port`.
fn out_type<'a>(p: &'a Placed<'_>, port: &str) -> Option<&'a str> {
    match p.role {
        Role::Read => p.block.ty.as_deref(),
        Role::Write => None,
        Role::Fragment => p.block.port(port).filter(|q| q.dir != Dir::In).map(|q| q.ty.as_str()),
    }
}

/// A number for one node of one graph, the same each time, as the builder's `UNIQUE_NODE_ID`.
fn node_id(parent: &str, node: &Node) -> u32 {
    let mut h: u32 = 2166136261;
    for b in parent.to_ascii_lowercase().bytes().chain(node.ty.bytes()).chain(node.index.to_le_bytes()) {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h
}

/// What node `i` reads into `port`, converted to the port's type: `start` when nothing links in. A link that writes only
/// some components builds the value in a local of the run first.
fn input(placed: &[Placed<'_>], feeds: &[Feeds], i: usize, port: &str, ty: &str, start: String, run: &mut String) -> String {
    let Some(list) = feeds[i].get(port) else { return start };
    let mut whole: Option<String> = None;
    let mut parts: Vec<(String, String)> = Vec::new();
    for f in list {
        let src = &placed[f.from];
        let mut now = out_type(src, &f.port).unwrap_or(ty).to_string();
        let mut expr = output_global(f.from, &f.port);
        for s in &f.swizzles {
            expr = format!("({expr}).{s}");
            now = swizzled(&now, s);
        }
        match &f.into {
            Some(sw) => parts.push((sw.clone(), convert(&expr, &now, &swizzled(ty, sw)))),
            None => whole = Some(convert(&expr, &now, ty)),
        }
    }
    if parts.is_empty() {
        return whole.unwrap_or(start);
    }
    let local = format!("t{i}_{}", ident(port));
    let _ = writeln!(run, "\t{} {local} = {};", hlsl_type(ty), whole.unwrap_or(start));
    for (sw, e) in parts {
        let _ = writeln!(run, "\t{local}.{sw} = {e};");
    }
    local
}

fn output_global(id: usize, port: &str) -> String {
    format!("n{id}_{}", ident(port))
}

/// A node that leaves something behind: it writes an extension point, has side effects, or gives nothing but a
/// connection.
fn is_sink(p: &Placed<'_>) -> bool {
    match p.role {
        Role::Write => true,
        Role::Read => false,
        Role::Fragment => {
            let outs: Vec<&Port> = linked_ports(p.block).filter(|q| q.dir != Dir::In).collect();
            p.block.side_effects || outs.iter().all(|q| q.name == "connection") || p.block.ports.iter().any(|q| q.semantic.is_some() && q.dir != Dir::In && matches!(q.semantic.as_deref(), Some("surface_data") | Some("emission_data")))
        }
    }
}

/// The numbers a parameter gives: its `value` as numbers, else the fragment's default.
fn numbers(v: Option<&Value>, default: Option<&str>) -> Vec<f64> {
    let from_value = v.and_then(|v| v.get("value")).map(|x| match x {
        Value::Array(a) => a.iter().map(|n| n.as_f64().or_else(|| n.as_bool().map(|b| b as i32 as f64)).unwrap_or(0.0)).collect(),
        Value::Bool(b) => vec![*b as i32 as f64],
        other => vec![other.as_f64().unwrap_or(0.0)],
    });
    from_value.unwrap_or_else(|| default.unwrap_or("").split_whitespace().map(|w| w.parse().unwrap_or(0.0)).collect())
}

fn is_empty(v: Option<&Value>) -> bool {
    v.is_none_or(|v| v.as_object().is_some_and(|o| o.is_empty()) || v.is_null())
}

/// A curve fitted as the engine's `spline5`: up to four cubic pieces in absolute time, the times they end at, and the
/// variance.
pub fn spline5(curve: &Curve) -> [[f32; 4]; 5] {
    let mut ends: Vec<f32> = curve.keys.iter().map(|k| k.time).filter(|t| *t > 1e-4 && *t < 1.0 - 1e-4).collect();
    ends.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    ends.truncate(3);
    let mut bounds = vec![0.0f32];
    bounds.extend(&ends);
    bounds.push(1.0);
    let mut pieces: Vec<[f32; 4]> = bounds
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0] as f64, w[1] as f64);
            // The cubic through four points of the piece, solved in its own time and carried back to absolute time.
            let ts = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
            let ys: Vec<f64> = ts.iter().map(|s| curve.at((a + s * (b - a)) as f32) as f64).collect();
            let c = cubic_through(&ts, &ys);
            let span = (b - a).max(1e-9);
            // y(s) = c0 s³ + c1 s² + c2 s + c3 with s = (t - a) / span.
            let (p, q) = (1.0 / span, -a / span);
            let k3 = c[0] * p * p * p;
            let k2 = 3.0 * c[0] * p * p * q + c[1] * p * p;
            let k1 = 3.0 * c[0] * p * q * q + 2.0 * c[1] * p * q + c[2] * p;
            let k0 = c[0] * q * q * q + c[1] * q * q + c[2] * q + c[3];
            [k3 as f32, k2 as f32, k1 as f32, k0 as f32]
        })
        .collect();
    while pieces.len() < 4 {
        pieces.push(*pieces.last().unwrap());
    }
    let mut times = [1.0f32; 3];
    for (i, t) in ends.iter().enumerate() {
        times[i] = *t;
    }
    [pieces[0], pieces[1], pieces[2], pieces[3], [times[0], times[1], times[2], curve.variance]]
}

/// The coefficients (cubic first) of the cubic through four points.
fn cubic_through(ts: &[f64; 4], ys: &[f64]) -> [f64; 4] {
    let mut m: Vec<[f64; 5]> = (0..4).map(|i| [ts[i].powi(3), ts[i].powi(2), ts[i], 1.0, ys[i]]).collect();
    for col in 0..4 {
        let pivot = (col..4).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs())).unwrap();
        m.swap(col, pivot);
        let d = m[col][col];
        if d.abs() < 1e-12 {
            continue;
        }
        for k in 0..5 {
            m[col][k] /= d;
        }
        for row in 0..4 {
            if row != col {
                let f = m[row][col];
                for k in 0..5 {
                    m[row][k] -= f * m[col][k];
                }
            }
        }
    }
    [m[0][4], m[1][4], m[2][4], m[3][4]]
}

fn lut(curve: &Curve) -> [f32; LUT] {
    std::array::from_fn(|i| curve.at(i as f32 / (LUT - 1) as f32))
}

/// Everything collected while writing the shader: the material's constants and resources.
#[derive(Default)]
struct Binds {
    slots: Vec<[u32; 4]>,
    textures: Vec<Texture>,
    /// Textures declared where an engine declaration names them, not with the material's own.
    declared: Vec<usize>,
    luts: Vec<[f32; LUT]>,
}

impl Binds {
    fn slot(&mut self, words: [u32; 4]) -> usize {
        self.slots.push(words);
        self.slots.len() - 1
    }

    fn floats(&mut self, v: &[f64]) -> usize {
        self.slot(std::array::from_fn(|i| (v.get(i).copied().unwrap_or(0.0) as f32).to_bits()))
    }

    fn ints(&mut self, v: &[f64]) -> usize {
        self.slot(std::array::from_fn(|i| v.get(i).copied().unwrap_or(0.0) as i64 as i32 as u32))
    }

    fn track(&mut self, curve: Option<Curve>) -> i32 {
        let curve = curve.unwrap_or_else(|| Curve::constant(1.0));
        self.luts.push(lut(&curve));
        self.luts.len() as i32 - 1
    }
}

/// The expression one uniform of a node reads, its value put in the material's slots or resources.
fn uniform_expr(binds: &mut Binds, ty: &str, own: Option<&Value>, graph_own: Option<&Value>, default: Option<&str>) -> Result<String, Problem> {
    // A value written as `{}` was left at the fragment's default, except a curve or texture, which then keeps the graph's.
    let keeps_graph = matches!(ty, "spline5" | "splineColour" | "splineGrayscale" | "texture" | "textureCube");
    let v = if is_empty(own) && keeps_graph { graph_own } else { own };
    let slot = |i: usize| format!("material_slots[{i}]");
    Ok(match ty {
        "float" | "float2" | "float3" | "float4" | "half" => {
            let n = shape(ty).map_or(1, |s| s.1);
            let s = binds.floats(&numbers(v, default));
            if n == 4 {
                slot(s)
            } else {
                format!("{}.{}", slot(s), &"xyzw"[..n])
            }
        }
        "int" | "int2" | "int3" | "int4" | "uint" | "uint2" | "uint3" | "uint4" => {
            let (base, n) = shape(ty).unwrap();
            let s = binds.ints(&numbers(v, default));
            let f = if base == "int" { "asint" } else { "asuint" };
            if n == 4 {
                format!("{f}({})", slot(s))
            } else {
                format!("{f}({}.{})", slot(s), &"xyzw"[..n])
            }
        }
        "bool" => {
            let s = binds.ints(&numbers(v, default));
            format!("(asuint({}.x) != 0u)", slot(s))
        }
        "float4x4" => {
            let n = numbers(v, default);
            let rows: Vec<usize> = (0..4).map(|r| binds.floats(n.get(r * 4..r * 4 + 4).unwrap_or(&[]))).collect();
            format!("float4x4({}, {}, {}, {})", slot(rows[0]), slot(rows[1]), slot(rows[2]), slot(rows[3]))
        }
        "spline5" => {
            let curve = v.and_then(Curve::from_json).unwrap_or_else(|| Curve::constant(numbers(v, default).first().copied().unwrap_or(0.0) as f32));
            let packed = spline5(&curve);
            let s: Vec<usize> = packed.iter().map(|p| binds.slot(p.map(f32::to_bits))).collect();
            format!("LoadSpline5({}, {}, {}, {}, {})", slot(s[0]), slot(s[1]), slot(s[2]), slot(s[3]), slot(s[4]))
        }
        "splineColour" => {
            let colour = v.and_then(ColourCurve::from_json);
            let tracks: Vec<i32> = (0..4).map(|c| binds.track(colour.as_ref().map(|cc| cc.0[c].clone()))).collect();
            let s = binds.slot(std::array::from_fn(|i| tracks[i] as u32));
            format!("asint({})", slot(s))
        }
        "splineGrayscale" => {
            let t = binds.track(v.and_then(Curve::from_json));
            let s = binds.slot([t as u32, 0, 0, 0]);
            format!("asint({}.x)", slot(s))
        }
        "texture" | "textureCube" => {
            let path = v.and_then(|v| v.get("path")).and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string);
            let srgb = v.and_then(|v| v.get("srgb")).and_then(Value::as_bool).unwrap_or(false);
            binds.textures.push(Texture { path, srgb, cube: ty == "textureCube" });
            format!("material_texture_{}", binds.textures.len() - 1)
        }
        "sampler" => "SamplerLinearWrap".to_string(),
        other => return Err(Problem::Value(format!("uniform type {other}"))),
    })
}

/// Declarations each used block needs, those it includes first, each once.
fn declaration_order<'a>(lib: &'a Library, roots: impl IntoIterator<Item = &'a str>) -> Vec<&'a Block> {
    fn visit<'a>(lib: &'a Library, name: &str, seen: &mut HashSet<String>, out: &mut Vec<&'a Block>) {
        if !seen.insert(name.to_string()) {
            return;
        }
        let Some(b) = lib.declarations.get(name) else { return };
        for inc in &b.includes {
            visit(lib, inc, seen, out);
        }
        out.push(b);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in roots {
        visit(lib, r, &mut seen, &mut out);
    }
    out
}

/// A global an engine uniform of a declaration is written as: resources are bound, values are globals the template
/// sets or leaves at zero.
fn engine_uniform(u: &super::ffx::Uniform, next: &mut u32, binds: &mut Binds) -> String {
    if let Some((_, given)) = TEMPLATE_GIVEN.iter().find(|(n, _)| *n == u.name.as_str()) {
        return given.to_string();
    }
    if let Some((_, path)) = ENGINE_FILES.iter().find(|(n, _)| *n == u.name.as_str()) {
        // A file of the game's the engine binds by this name: loaded with the material's textures.
        let k = binds.textures.len();
        binds.textures.push(Texture { path: Some(path.to_string()), srgb: false, cube: false });
        binds.declared.push(k);
        return bound(&format!("Texture2D material_texture_{k};\n#define {} material_texture_{k}\n", u.name), next);
    }
    let text = engine_declaration(u);
    if text.starts_with("static ") {
        text
    } else {
        bound(&text, next)
    }
}

/// Textures the engine binds from the game's own files: the GGX environment table GetPrefilterGGX reads, red the
/// bias and green the scale of the specular colour (immo-poe's GlossLight, held against this file).
const ENGINE_FILES: [(&str, &str); 1] = [("environment_ggx_sampler", "Art/2DArt/Lookup/environment_ggx.dds")];

/// The group the material's own resources are bound in.
pub const MATERIAL_GROUP: u32 = 2;
/// The first location of the values the graphs hand from the vertex to the pixel shader, after the template's own.
const FIRST_HANDED: usize = 8;
/// How many such slots there are: every device has 16 locations.
const HANDED_SLOTS: usize = 16 - FIRST_HANDED;

/// A resource declaration given the next binding of the material's group.
fn bound(declaration: &str, next: &mut u32) -> String {
    *next += 1;
    format!("[[vk::binding({}, {MATERIAL_GROUP})]] {declaration}", *next - 1)
}

/// The engine's sampler declarations (`SAMPLER_DECL(SamplerLinearWrap) BIND_SLOT_SAMPLER(0);`), each bound.
fn samplers(text: &str, next: &mut u32) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim();
        let (ty, rest) = if let Some(r) = t.strip_prefix("SAMPLER_DECL(") {
            ("SamplerState", r)
        } else if let Some(r) = t.strip_prefix("SAMPLER_CMPDECL(") {
            ("SamplerComparisonState", r)
        } else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let name = rest.split(')').next().unwrap_or("").trim();
        out.push_str(&bound(&format!("{ty} {name};\n"), next));
    }
    out
}

/// Engine resources the template gives as values of its own, each declared as it declares them: the scene's lights
/// are the preview's, set each draw from its frame (`PeEngineValues`), and the environment's cubes are the area's
/// the preview binds in the frame's group (`scene_light.wgsl`'s bindings 3 and 4).
const TEMPLATE_GIVEN: [(&str, &str); 3] = [
    ("dynamic_light_infos", "static LightInfo dynamic_light_infos[PE_LIGHTS];\n"),
    ("diffuse_cube", "[[vk::binding(3, 0)]] TextureCube diffuse_cube;\n"),
    ("specular_cube", "[[vk::binding(4, 0)]] TextureCube specular_cube;\n"),
];

fn engine_declaration(u: &super::ffx::Uniform) -> String {
    let ty = u.ty.as_str();
    let name = &u.name;
    if let Some(inner) = ty.strip_prefix("structBuffer<").and_then(|t| t.strip_suffix('>')) {
        return format!("StructuredBuffer<{inner}> {name};\n");
    }
    if let Some(inner) = ty.strip_prefix("rw_structBuffer<").and_then(|t| t.strip_suffix('>')) {
        return format!("RWStructuredBuffer<{inner}> {name};\n");
    }
    if let Some(inner) = ty.strip_prefix("texelBuffer<").and_then(|t| t.strip_suffix('>')) {
        // Read the same way, without the texel buffer naga does not take.
        return format!("StructuredBuffer<{inner}> {name};\n");
    }
    if let Some(inner) = ty.strip_prefix("texture<").and_then(|t| t.strip_suffix('>')) {
        return format!("Texture2D<{inner}> {name};\n");
    }
    match ty {
        "texture" => format!("Texture2D {name};\n"),
        "textureCube" => format!("TextureCube {name};\n"),
        "texture3d" | "texture3D" => format!("Texture3D {name};\n"),
        "rw_byteBuffer" => format!("RWByteAddressBuffer {name};\n"),
        "byteBuffer" => format!("ByteAddressBuffer {name};\n"),
        "sampler" => format!("SamplerState {name};\n"),
        _ => format!("static {} {name};\n", hlsl_type(ty)),
    }
}

/// The read code an extension point's write code undoes: `a.b = value;` read back as `value = a.b;`.
fn read_back(write: &str) -> String {
    write
        .lines()
        .map(|l| {
            let t = l.trim();
            match t.strip_suffix("= value;").or_else(|| t.strip_suffix("=value;")) {
                Some(lhs) if !lhs.trim().is_empty() && !t.starts_with('#') => format!("value = {};", lhs.trim()),
                _ => l.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `#define`s that bind a block's semantic ports to the shader's globals, and their `#undef`s.
fn semantic_defines(block: &Block) -> (String, String) {
    let mut on = String::new();
    let mut off = String::new();
    for p in block.ports.iter().filter(|p| p.semantic.is_some()) {
        let g = semantic_global(p.semantic.as_deref().unwrap());
        let _ = writeln!(on, "#define {} {g}", p.name);
        let _ = writeln!(off, "#undef {}", p.name);
    }
    (on, off)
}

/// Expands `#include "…"` lines through `include`, each file once.
fn expand_includes(text: &str, include: &mut dyn FnMut(&str) -> Option<String>, seen: &mut HashSet<String>) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(path) = t.strip_prefix("#include").map(|r| r.trim().trim_matches('"').trim_matches(|c| c == '<' || c == '>')) {
            let key = path.to_ascii_lowercase();
            if seen.insert(key.clone()) {
                if let Some(body) = include(path) {
                    out.push_str(&expand_includes(&body, include, seen));
                    out.push('\n');
                }
            }
            continue;
        }
        if t.starts_with("#pragma pack_matrix") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The defines every material shader is built with. (`PARTICLE`, which lights a particle from all round, is the
/// engine's for the old particles it converts alone: `CpuParticles::LegacyLighting`, used by `render_downscale`.)
pub fn defines() -> HashSet<String> {
    ["GPU_PARTICLE_DRAW_CALL"].iter().map(|s| s.to_string()).collect()
}

/// The colour pass's own macros for `material`: `OUTPUT_COLOR` always and `HAS_LIGHTING` unless a graph of it says
/// `lighting_disabled` (as immo-poe read the client's colour pass), and the macro of the lighting model a graph asks
/// for, which `material_types` picks the material's data by: `GGX` for `SpecGlossPbrMaterial` (the engine's GGX lobe),
/// `ANISOTROPY` for `Anisotropy`, and none, the Phong model, otherwise.
pub fn pass_macros(material: &Material) -> Vec<&'static str> {
    let mut out = vec!["OUTPUT_COLOR"];
    if !material.unlit() {
        out.push("HAS_LIGHTING");
    }
    match material.lighting_model() {
        Some("SpecGlossPbrMaterial") => out.push("GGX"),
        Some("Anisotropy") => out.push("ANISOTROPY"),
        _ => {}
    }
    out
}

/// Puts `material` together into one shader around `template`, which supplies the entry points and calls the stage
/// runs (`graph_vertex_init()`, `graph_local()`, …, `graph_pixel()`, `graph_lighting()`, `graph_fog()`) between its own
/// steps. The template finds `VARYINGS`, `WRITE_VARYINGS(o)` and `READ_VARYINGS(i)` defined for the values the graphs
/// hand from one shader to the other.
pub fn compose(material: &Material, sources: Sources<'_>, template: &str) -> Result<Composed, Problem> {
    let lib = sources.library;
    // Every node of every graph, with its block and named stage.
    let mut placed: Vec<Placed<'_>> = Vec::new();
    let mut feeds: Vec<Feeds> = Vec::new();
    for (inst, instance) in material.instances.iter().enumerate() {
        let graph = &instance.graph;
        let first = placed.len();
        let mut index_of: HashMap<Key, usize> = HashMap::new();
        for node in graph.nodes.iter().filter(|n| !n.is_group()) {
            let Some((block, role)) = block_of(lib, &node.ty) else { return Err(Problem::UnknownNode(node.ty.clone())) };
            let stage = node.stage.clone().or_else(|| if role == Role::Fragment { None } else { block.default_stage.clone() });
            let named = match stage {
                Some(s) => Some(rank(&s).ok_or(Problem::UnknownStage(s))?),
                None => None,
            };
            index_of.insert(node.key(), placed.len());
            placed.push(Placed { inst, node, block, role, named, shader: Shader::Pixel, rank: 0, topo: 0 });
        }
        for i in first..placed.len() {
            let key = placed[i].node.key();
            let mut by_port: Feeds = HashMap::new();
            for link in graph.links.iter().filter(|l| l.dst.ty == key.0 && l.dst.index == key.1) {
                if let Some(feed) = resolve(graph, &index_of, link) {
                    by_port.entry(link.dst.variable.clone()).or_default().push(feed);
                }
            }
            feeds.push(by_port);
        }
        // Each graph's own order: what a node reads comes before it.
        let ids: Vec<usize> = (first..placed.len()).collect();
        let mut done: HashSet<usize> = HashSet::new();
        let mut order = 0;
        while done.len() < ids.len() {
            let ready: Vec<usize> = ids.iter().copied().filter(|i| !done.contains(i) && feeds[*i].values().flatten().all(|f| done.contains(&f.from) || f.from == *i)).collect();
            if ready.is_empty() {
                return Err(Problem::Cycle(instance.parent.clone()));
            }
            for i in ready {
                placed[i].topo = order;
                order += 1;
                done.insert(i);
            }
        }
    }
    // Only what reaches something that stays is kept.
    let mut kept = vec![false; placed.len()];
    let mut todo: Vec<usize> = (0..placed.len()).filter(|&i| is_sink(&placed[i])).collect();
    while let Some(i) = todo.pop() {
        if std::mem::replace(&mut kept[i], true) {
            continue;
        }
        todo.extend(feeds[i].values().flatten().map(|f| f.from));
    }
    // Readers of each node's results.
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); placed.len()];
    for i in (0..placed.len()).filter(|&i| kept[i]) {
        for f in feeds[i].values().flatten() {
            readers[f.from].push(i);
        }
    }
    // Shaders, consumers first: a node goes where something reads it, the pixel shader winning.
    let mut by_topo: Vec<usize> = (0..placed.len()).filter(|&i| kept[i]).collect();
    by_topo.sort_by_key(|&i| (placed[i].inst, placed[i].topo));
    for &i in by_topo.iter().rev() {
        let p = &placed[i];
        let shader = if let Some((s, _)) = p.named {
            s
        } else if !p.block.runs_in(Shader::Vertex) {
            Shader::Pixel
        } else if !p.block.runs_in(Shader::Pixel) {
            Shader::Vertex
        } else if !readers[i].is_empty() && readers[i].iter().all(|&r| placed[r].shader == Shader::Vertex) {
            Shader::Vertex
        } else {
            Shader::Pixel
        };
        placed[i].shader = shader;
    }
    // Ranks, readers last: a node runs in its own stage, or as soon as what it reads in its own shader is ready when it
    // has none, but never before what it reads (a writer whose value comes from a later stage waits for it).
    for &i in &by_topo {
        let after = feeds[i].values().flatten().filter(|f| placed[f.from].shader == placed[i].shader).map(|f| placed[f.from].rank).max().unwrap_or(0);
        placed[i].rank = placed[i].named.map_or(after, |(_, r)| r.max(after));
    }
    // A node of no stage runs where its first reader in its own shader needs it, after what it reads (immo-poe's
    // ParticleLinker): base.fxgraph's BeginLighting reads nothing and runs at the Lighting its chain is written at,
    // after the material's own stages before it.
    for &i in by_topo.iter().rev() {
        if placed[i].named.is_some() {
            continue;
        }
        let first = readers[i].iter().filter(|&&r| placed[r].shader == placed[i].shader).map(|&r| placed[r].rank).min();
        if let Some(first) = first {
            placed[i].rank = placed[i].rank.max(first);
        }
    }
    let mut order: Vec<usize> = by_topo.clone();
    order.sort_by_key(|&i| (placed[i].shader, placed[i].rank, placed[i].inst, placed[i].topo));

    // Values the vertex shader hands the pixel shader.
    let mut handed: Vec<(usize, String, String)> = Vec::new();
    let mut handed_set: HashSet<(usize, String)> = HashSet::new();
    for &i in &order {
        if placed[i].shader != Shader::Pixel {
            continue;
        }
        for f in feeds[i].values().flatten() {
            if placed[f.from].shader == Shader::Vertex && handed_set.insert((f.from, f.port.clone())) {
                let ty = out_type(&placed[f.from], &f.port).unwrap_or("float4").to_string();
                handed.push((f.from, f.port.clone(), ty));
            }
        }
    }

    let mut binds = Binds::default();
    let mut macros: BTreeSet<String> = BTreeSet::new();
    let mut points: BTreeSet<String> = TEMPLATE_POINTS.iter().filter(|p| lib.points.contains_key(**p)).map(|p| p.to_string()).collect();
    let mut functions = String::new();
    let mut runs: HashMap<&'static str, String> = HashMap::new();
    let mut globals = String::new();
    let mut includes: Vec<&str> = vec!["global", "lighting_models", "color_spline_data", "spline5_utils"];
    let mut extra_semantics: HashMap<String, String> = HashMap::new();
    // Engine uniforms fragments name themselves, past those of the declarations.
    let mut engine: std::collections::BTreeMap<String, super::ffx::Uniform> = Default::default();

    for &i in &order {
        let p = &placed[i];
        let instance: &Instance = &material.instances[p.inst];
        macros.extend(p.block.macros.iter().cloned());
        includes.extend(p.block.includes.iter().map(String::as_str));
        for port in p.block.ports.iter().filter(|q| q.semantic.is_some()) {
            let sem = port.semantic.as_deref().unwrap().to_ascii_lowercase();
            if !TEMPLATE_SEMANTICS.iter().any(|(s, _)| *s == sem) {
                extra_semantics.entry(sem).or_insert_with(|| hlsl_type(&port.ty).to_string());
            }
        }
        let guard = if p.shader == Shader::Vertex { "STAGE_VERTEX" } else { "STAGE_PIXEL" };
        let run = runs.entry(phase(p.shader, p.rank)).or_default();
        let (sem_on, sem_off) = semantic_defines(p.block);
        match p.role {
            Role::Read => {
                let ty = hlsl_type(p.block.ty.as_deref().unwrap_or("float4")).to_string();
                points.insert(p.block.name.clone());
                let _ = writeln!(globals, "static {ty} {};", output_global(i, "output"));
                let _ = writeln!(run, "\t{} = {};", output_global(i, "output"), point_global(&p.block.name));
            }
            Role::Write => {
                let ty = hlsl_type(p.block.ty.as_deref().unwrap_or("float4")).to_string();
                points.insert(p.block.name.clone());
                let value = input(&placed, &feeds, i, "input", &ty, point_global(&p.block.name), run);
                let _ = writeln!(run, "\t{} = {value};", point_global(&p.block.name));
                if let Some(w) = &p.block.write {
                    let _ = writeln!(functions, "#ifdef {guard}\nvoid write_{i}({ty} value)\n{{\n{sem_on}{w}\n{sem_off}}}\n#endif");
                    let _ = writeln!(run, "\twrite_{i}({});", point_global(&p.block.name));
                }
            }
            Role::Fragment => {
                // Resource ports: the texture or sampler the link brings, as the global it is bound to.
                let mut on = sem_on.clone();
                let mut off = sem_off.clone();
                for port in p.block.ports.iter().filter(|q| q.semantic.is_none() && is_resource(&q.ty) && q.dir != Dir::Out) {
                    let source = feeds[i].get(&port.name).and_then(|l| l.first()).map(|f| f.from);
                    let found = match source {
                        Some(s) => texture_of(&placed[s], material.instances[placed[s].inst].parameters(placed[s].node), &mut binds)?,
                        None => None,
                    };
                    let global = found.unwrap_or_else(|| if port.ty == "sampler" { "SamplerLinearWrap".into() } else { "material_texture_none".into() });
                    let _ = writeln!(on, "#define {} {global}\n#define {}_index 0", port.name, port.name);
                    let _ = writeln!(off, "#undef {}\n#undef {}_index", port.name, port.name);
                }
                // A node that only passes a resource on has nothing to run.
                let routes_only = p.block.ports.iter().any(|q| q.dir != Dir::In) && p.block.ports.iter().filter(|q| q.dir != Dir::In).all(|q| is_resource(&q.ty));
                if routes_only {
                    continue;
                }
                // Uniforms: the node's own values in slots, read back through defines.
                let params = instance.parameters(p.node);
                let mut k = 0;
                for u in p.block.uniforms.iter().filter(|u| u.scope.is_none()) {
                    let expr = uniform_expr(&mut binds, &u.ty, params.get(k), p.node.parameters.get(k), u.default.as_deref())?;
                    k += 1;
                    let _ = writeln!(on, "#define {} ({expr})", u.name);
                    let _ = writeln!(off, "#undef {}", u.name);
                }
                // Values the game drives: what the node starts at, or zero.
                for d in &p.block.dynamics {
                    let own = if d.scope.is_some() { p.node.dynamic_default.as_ref() } else { None };
                    let expr = uniform_expr(&mut binds, &d.ty, own, None, None)?;
                    let _ = writeln!(on, "#define {} ({expr})", d.name);
                    let _ = writeln!(off, "#undef {}", d.name);
                }
                for u in p.block.uniforms.iter().filter(|u| u.scope.is_some()) {
                    engine.entry(u.name.clone()).or_insert_with(|| u.clone());
                }
                let linked: Vec<&Port> = linked_ports(p.block).collect();
                let signature: Vec<String> = linked
                    .iter()
                    .map(|q| {
                        let dir = match q.dir {
                            Dir::In => "in",
                            Dir::Out => "out",
                            Dir::InOut => "inout",
                        };
                        format!("{dir} {} {}", hlsl_type(&q.ty), q.name)
                    })
                    .collect();
                let id = node_id(&instance.parent, p.node);
                let _ = writeln!(functions, "#ifdef {guard}\n// {} {} of {}\nvoid node_{i}({})\n{{\n#define UNIQUE_NODE_ID {id}u\n{on}{}\n#undef UNIQUE_NODE_ID\n{off}}}\n#endif", p.node.ty, p.node.index, instance.parent, signature.join(", "), p.block.body);
                let mut args = Vec::new();
                for q in &linked {
                    let g = output_global(i, &q.name);
                    let zero = format!("({})0", hlsl_type(&q.ty));
                    match q.dir {
                        Dir::In => args.push(input(&placed, &feeds, i, &q.name, &q.ty, zero, run)),
                        Dir::Out => {
                            let _ = writeln!(globals, "static {} {g};", hlsl_type(&q.ty));
                            args.push(g);
                        }
                        Dir::InOut => {
                            let _ = writeln!(globals, "static {} {g};", hlsl_type(&q.ty));
                            let e = input(&placed, &feeds, i, &q.name, &q.ty, g.clone(), run);
                            if e != g {
                                let _ = writeln!(run, "\t{g} = {e};");
                            }
                            args.push(g);
                        }
                    }
                }
                let _ = writeln!(run, "\tnode_{i}({});", args.join(", "));
            }
        }
    }

    // The extension points: kept in globals, started by their `generate:` code or from the data their `write:` code
    // writes into; the template fills those with empty `generate:` code.
    let mut point_code = String::new();
    let mut init_vertex = String::new();
    let mut init_pixel = String::new();
    for name in &points {
        let block = &lib.points[name];
        let ty = hlsl_type(block.ty.as_deref().unwrap_or("float4"));
        let g = point_global(name);
        let _ = writeln!(point_code, "static {ty} {g};");
        let (on, off) = semantic_defines(block);
        let start = match (&block.generate, &block.read, &block.write) {
            (Some(gen), _, _) if !gen.trim().is_empty() => Some(gen.clone()),
            (_, Some(read), _) => Some(read.clone()),
            (_, None, Some(write)) => Some(read_back(write)),
            _ => None,
        };
        if let Some(code) = start {
            let _ = writeln!(functions, "void start_{}()\n{{\n{ty} value = ({ty})0;\n{on}{code}\n{off}{g} = value;\n}}", ident(name));
            if block.runs_in(Shader::Vertex) {
                let _ = writeln!(init_vertex, "\tstart_{}();", ident(name));
            }
            if block.runs_in(Shader::Pixel) {
                let _ = writeln!(init_pixel, "\tstart_{}();", ident(name));
            }
        }
    }

    // Values handed over, packed into as few four-wide slots as fit them: what interpolates apart from what must not
    // (integers), each slot after the template's own.
    let mut varyings = String::new();
    let mut write_v = String::new();
    let mut read_v = String::new();
    // Each slot: whether it is flat, and how many of its components are taken. The widest values are packed first, so
    // as few slots are taken as the order the nodes run in allows any.
    let mut slots: Vec<(bool, usize)> = Vec::new();
    handed.sort_by_key(|(_, _, ty)| std::cmp::Reverse(shape(ty).map_or(4, |(_, n)| n)));
    for (from, port, ty) in handed.iter() {
        let g = output_global(*from, port);
        let (base, n) = shape(ty).unwrap_or(("float", 4));
        let flat = !matches!(base, "float" | "half");
        let k = match slots.iter().position(|&(f, used)| f == flat && used + n <= 4) {
            Some(k) => k,
            None => {
                slots.push((flat, 0));
                slots.len() - 1
            }
        };
        let at = slots[k].1;
        slots[k].1 += n;
        let part = &"xyzw"[at..at + n];
        if flat {
            let _ = write!(write_v, " o.graph_{k}.{part} = asfloat({});", convert(&g, ty, &typed("uint", n)));
            let _ = write!(read_v, " {g} = {};", convert(&format!("asuint(i.graph_{k}.{part})"), &typed("uint", n), ty));
        } else {
            let _ = write!(write_v, " o.graph_{k}.{part} = {};", convert(&g, ty, &typed("float", n)));
            let _ = write!(read_v, " {g} = {};", convert(&format!("i.graph_{k}.{part}"), &typed("float", n), ty));
        }
    }
    if slots.len() > HANDED_SLOTS {
        return Err(Problem::Value(format!("{} slots of values handed to the pixel shader, past the {HANDED_SLOTS} there are", slots.len())));
    }
    for (k, (flat, _)) in slots.iter().enumerate() {
        let at = FIRST_HANDED + k;
        let qualifier = if *flat { "nointerpolation " } else { "" };
        let _ = write!(varyings, " [[vk::location({at})]] {qualifier}float4 graph_{k} : TEXCOORD{at}; ");
    }
    // Slots written in part are filled, so no component is left undefined.
    let fills: String = (0..slots.len()).map(|k| format!(" o.graph_{k} = (float4)0;")).collect();
    write_v = fills + &write_v;

    // The shader: the library's own declarations, then the material's.
    let mut seen = HashSet::new();
    let mut hlsl = String::new();
    let _ = writeln!(hlsl, "{PRELUDE}");
    let mut shader_defines: Vec<String> = defines().into_iter().chain(pass_macros(material).into_iter().map(str::to_string)).collect();
    shader_defines.sort();
    for d in shader_defines {
        let _ = writeln!(hlsl, "#define {d}");
    }
    // A fragment's macro is a name, or `NAME:VALUE` (`DefineGroupSize4`'s `PARTICLE_GROUP_SIZE:4`).
    for m in &macros {
        let _ = writeln!(hlsl, "#define {}", m.replacen(':', " ", 1));
    }
    hlsl.push_str(&expand_includes(sources.common, sources.include, &mut seen));
    let mut next = 0u32;
    hlsl.push_str(&samplers(&expand_includes(sources.samplers, sources.include, &mut seen), &mut next));
    for d in declaration_order(lib, includes.iter().copied()) {
        for u in d.uniforms.iter().filter(|u| u.stages.as_deref().is_none_or(|s| s.contains("vs") || s.contains("ps"))) {
            hlsl.push_str(&engine_uniform(u, &mut next, &mut binds));
        }
        hlsl.push_str(&expand_includes(&d.body, sources.include, &mut seen));
        hlsl.push('\n');
    }
    let declared: HashSet<&str> = declaration_order(lib, includes.iter().copied()).iter().flat_map(|d| d.uniforms.iter().map(|u| u.name.as_str())).collect();
    for u in engine.values().filter(|u| !declared.contains(u.name.as_str()) && u.stages.as_deref().is_none_or(|s| s.contains("vs") || s.contains("ps"))) {
        hlsl.push_str(&engine_uniform(u, &mut next, &mut binds));
    }
    hlsl.push_str(&bound(&format!("cbuffer MaterialSlots\n{{\n\tfloat4 material_slots[{}];\n}};\n", binds.slots.len().max(1)), &mut next));
    for t in (0..binds.textures.len()).filter(|t| !binds.declared.contains(t)) {
        let ty = if binds.textures[t].cube { "TextureCube" } else { "Texture2D" };
        hlsl.push_str(&bound(&format!("{ty} material_texture_{t};\n"), &mut next));
    }
    hlsl.push_str(&bound("Texture2D material_texture_none;\n", &mut next));
    for (sem, ty) in TEMPLATE_SEMANTICS {
        let _ = writeln!(hlsl, "static {ty} {};", semantic_global(sem));
    }
    for (sem, ty) in &extra_semantics {
        let _ = writeln!(hlsl, "static {ty} {};", semantic_global(sem));
    }
    hlsl.push_str(&point_code);
    hlsl.push_str(&globals);
    hlsl.push_str(&functions);
    for (name, shader) in PHASES {
        let body = runs.get(name).cloned().unwrap_or_default();
        let guard = if shader == Shader::Vertex { "STAGE_VERTEX" } else { "STAGE_PIXEL" };
        let _ = writeln!(hlsl, "#ifdef {guard}\nvoid {name}()\n{{\n{body}}}\n#endif");
    }
    let _ = writeln!(hlsl, "void graph_start_vertex()\n{{\n{init_vertex}}}\nvoid graph_start_pixel()\n{{\n{init_pixel}}}");
    let _ = writeln!(hlsl, "#define VARYINGS {varyings}\n#define WRITE_VARYINGS(o) {write_v}\n#define READ_VARYINGS(i) {read_v}");
    hlsl.push_str(template);

    Ok(Composed {
        hlsl,
        slots: binds.slots,
        textures: binds.textures,
        luts: binds.luts,
        varyings: slots.len(),
        blend: material.blend().map(str::to_string),
        unlit: material.unlit(),
        depth_write: material.instances.iter().rev().find_map(|i| i.graph.depth_write),
    })
}

/// The global a node that hands on a texture or sampler leaves it in: its own uniform of that kind.
fn texture_of(p: &Placed<'_>, params: &[Value], binds: &mut Binds) -> Result<Option<String>, Problem> {
    for (k, u) in p.block.uniforms.iter().filter(|u| u.scope.is_none()).enumerate() {
        if is_resource(&u.ty) {
            return uniform_expr(binds, &u.ty, params.get(k), p.node.parameters.get(k), None).map(Some);
        }
    }
    Ok(None)
}

/// The shipped library's text as glslang and naga can take it. A `lerp` of matrices, which HLSL takes and the library
/// writes for the Hermite spline's coefficients, glslang turns into a SPIR-V mix naga refuses; it goes through
/// `PeLerpMatrix` of the prelude. (An overload of `lerp` itself would hide the intrinsic's own conversions.) The GI's
/// `GetBilinear3dSamples` assigns its `depth_sample` again inside the value it is declared with, which glslang does not
/// take: the inner assignment, which changes nothing, is left out.
pub fn portable(text: &str) -> String {
    text.replace("lerp(HermiteSplineCoefficients(", "PeLerpMatrix(HermiteSplineCoefficients(")
        .replace("\tdepth_sample = LOAD_TEX_BINDLESS(base_depth_tex", "\tLOAD_TEX_BINDLESS(base_depth_tex")
}

/// What the engine's platform layer defines and the shipped files do not: resource declarations and sampling.
pub(super) const PRELUDE: &str = r#"
float4x4 PeLerpMatrix(float4x4 a, float4x4 b, float t) { return a + (b - a) * t; }
// How many of the scene's lights the template gives the engine's lighting (`dynamic_light_infos`).
#define PE_LIGHTS 2
// The mip a sample at `uv` takes, as CalculateLevelOfDetail gives it, which naga cannot read: from the texels the
// pixel's step across the screen covers. A vertex has no such step and takes the largest mip.
float PeLevelOfDetail(uniform Texture2D tex, float2 uv)
{
#ifdef STAGE_PIXEL
	uint w, h;
	tex.GetDimensions(w, h);
	float2 dx = ddx(uv) * float2(w, h);
	float2 dy = ddy(uv) * float2(w, h);
	return max(0.0f, 0.5f * log2(max(max(dot(dx, dx), dot(dy, dy)), 1e-8f)));
#else
	return 0.0f;
#endif
}
// A comparison sample at level nought, as a linear comparison sampler (`SamplerDepth`, less or equal) gives it: the
// four texels around `uvz.xy` each compared with `uvz.z`, weighed bilinearly. Read with loads, since naga takes no
// texture sampled both with and without a comparison, as the engine's shadow code samples its map.
float PeCompareLevelZero(uniform Texture2D tex, float3 uvz)
{
	uint w, h;
	tex.GetDimensions(w, h);
	float2 t = uvz.xy * float2(w, h) - 0.5f;
	int2 b = int2(floor(t));
	float2 f = t - floor(t);
	int2 hi = int2(w, h) - 1;
	float r00 = uvz.z <= tex.Load(int3(clamp(b, 0, hi), 0)).x ? 1.0f : 0.0f;
	float r10 = uvz.z <= tex.Load(int3(clamp(b + int2(1, 0), 0, hi), 0)).x ? 1.0f : 0.0f;
	float r01 = uvz.z <= tex.Load(int3(clamp(b + int2(0, 1), 0, hi), 0)).x ? 1.0f : 0.0f;
	float r11 = uvz.z <= tex.Load(int3(clamp(b + int2(1, 1), 0, hi), 0)).x ? 1.0f : 0.0f;
	return lerp(lerp(r00, r10, f.x), lerp(r01, r11, f.x), f.y);
}
#define PLATFORM_PC 0
#define PLATFORM 0
#define DX11_UNROLL [unroll]
#define DX11_UNROLL_N(n) [unroll(n)]
#define isnan(x) ((asuint(x) & 0x7fffffffu) > 0x7f800000u)
#define isinf(x) ((asuint(x) & 0x7fffffffu) == 0x7f800000u)
#define isfinite(x) ((asuint(x) & 0x7f800000u) != 0x7f800000u)
#define splineColour int4
#define splineGrayscale int
#define TEXTURE2D_DECL(name) Texture2D name
#define TEXTURE3D_DECL(name) Texture3D name
#define TEXTURECUBE_DECL(name) TextureCube name
#define SAMPLER_DECL(name) SamplerState name
#define SAMPLER_CMPDECL(name) SamplerComparisonState name
#define BIND_SLOT_SAMPLER(n)
#define SAMPLE_TEX2D(tex, s, uv) (tex).Sample(s, (uv))
#define SAMPLE_TEX2DLOD(tex, s, uvw) (tex).SampleLevel(s, (uvw).xy, (uvw).w)
#define SAMPLE_TEX2DGRAD(tex, s, uv, dx, dy) (tex).SampleGrad(s, (uv), (dx), (dy))
#define SAMPLE_TEX2DPROJ(tex, s, uvw) (tex).Sample(s, (uvw).xy / (uvw).w)
#define SAMPLE_TEX3D(tex, s, uvw) (tex).Sample(s, (uvw))
#define SAMPLE_TEX3DLOD(tex, s, uvw) (tex).SampleLevel(s, (uvw).xyz, (uvw).w)
#define SAMPLE_TEXCUBELOD(tex, s, uvzw) (tex).SampleLevel(s, (uvzw).xyz, (uvzw).w)
#define SAMPLE_TEX_BIAS(tex, s, uv, b) (tex).SampleBias(s, (uv), (b))
#define SAMPLE_CMPLEVELZERO(tex, s, uvzw) PeCompareLevelZero(tex, (uvzw).xyz)
#define CALCULATE_TEX2DLOD(tex, s, uv) PeLevelOfDetail(tex, (uv))
#define LOAD_TEX(tex, location) (tex).Load(location)
#define GET_DIMENSIONS_2D(tex, x, y) (tex).GetDimensions(x, y)
#define GET_DIMENSIONS_2D_LOD(tex, level, x, y, z) (tex).GetDimensions(level, x, y, z)
#define GATHER_R(tex, s, pos) (tex).GatherRed(s, (pos))
#define GATHER_G(tex, s, pos) (tex).GatherGreen(s, (pos))
#define GATHER_B(tex, s, pos) (tex).GatherBlue(s, (pos))
#define GATHER_A(tex, s, pos) (tex).GatherAlpha(s, (pos))
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::effects::curve::{Ease, Key as CurveKey};

    #[test]
    fn stages_run_in_order_within_and_across_shaders() {
        let r = |s| rank(s).unwrap();
        assert!(r("VertexInit") < r("Animation") && r("Animation") < r("LocalTransform_Calc"));
        assert_eq!(phase(Shader::Vertex, r("Animation").1), "graph_local");
        assert_eq!(phase(Shader::Vertex, r("WorldTransform").1), "graph_world");
        // As the client's stage table runs them (immo-poe's ParticleLinker.PixelStages).
        assert!(r("LocalTransform") < r("LocalTransform_Calc") && r("LocalTransform_Calc") < r("LocalTransform_Final"));
        assert!(r("Texturing_Calc") < r("Texturing_Final") && r("VertexOutput_Final") < r("VertexOutput_Pass"));
        assert!(r("PreLighting_Final") < r("AlphaClip") && r("AlphaClip") < r("Lighting") && r("CustomLighting_Final") < r("LightingEnd"));
        assert_eq!(phase(Shader::Pixel, r("AlphaClip").1), "graph_pixel");
        assert_eq!(phase(Shader::Pixel, r("CustomLighting").1), "graph_lighting");
        assert_eq!(phase(Shader::Pixel, r("PostLighting").1), "graph_fog");
        assert!(r("Texturing_Init") < r("Texturing") && r("Texturing") < r("Texturing_Final"));
        assert!(r("PreLighting_Final") < r("FogStage_Calc"));
        assert_eq!(r("UVSetup").0, Shader::Pixel);
        assert_eq!(r("WorldTransform").0, Shader::Vertex);
        assert!(rank("Nowhere").is_none());
    }

    #[test]
    fn a_pass_is_lit_with_the_model_its_graphs_ask_for() {
        let with = |json: &str| {
            let graph = Graph::from_json(&serde_json::from_str(json).unwrap());
            Material { instances: vec![Instance { parent: "g.fxgraph".into(), graph: std::sync::Arc::new(graph), custom: HashMap::new() }] }
        };
        assert_eq!(pass_macros(&with(r#"{"nodes": []}"#)), ["OUTPUT_COLOR", "HAS_LIGHTING"]);
        assert_eq!(pass_macros(&with(r#"{"nodes": [], "overriden_lighting_model": "SpecGlossPbrMaterial"}"#)), ["OUTPUT_COLOR", "HAS_LIGHTING", "GGX"]);
        assert_eq!(pass_macros(&with(r#"{"nodes": [], "lighting_disabled": true}"#)), ["OUTPUT_COLOR"]);
        assert!(!defines().contains("PARTICLE"));
    }

    /// A fragment of no stage that reads nothing, as base.fxgraph's BeginLighting, runs at the stage of the
    /// connection it feeds, after the material's stages before it, not first of all.
    #[test]
    fn a_node_of_no_stage_runs_where_its_reader_needs_it() {
        const LIB: &str = "FRAGMENT Begin\n\tpixel\n\tout float connection\n{{\n\tconnection = 0.f;\n}}\n\nEXTENSIONPOINT ConnectionPixel\n\tgroup Material\n\tpixel\n\tnocode\n\ttype float\n\tgenerate: {{}}\n";
        let lib = Library::parse([("lib.ffx", LIB)], &HashSet::new());
        let graph = Graph::from_json(
            &serde_json::from_str(
                r#"{"nodes": [{"type": "Begin", "index": 0}, {"type": "ConnectionPixel", "index": 0, "stage": "Lighting"}],
                    "links": [{"src": {"type": "Begin", "index": 0, "variable": "connection"}, "dst": {"type": "ConnectionPixel", "index": 0, "stage": "Lighting", "variable": "input"}}]}"#,
            )
            .unwrap(),
        );
        let material = Material { instances: vec![Instance { parent: "base.fxgraph".into(), graph: std::sync::Arc::new(graph), custom: HashMap::new() }] };
        let mut include = |_: &str| None;
        let composed = compose(&material, Sources { library: &lib, common: "", samplers: "", include: &mut include }, "").unwrap();
        let lighting = composed.hlsl.split("void graph_lighting()").nth(1).and_then(|r| r.split("#endif").next()).unwrap();
        assert!(lighting.contains("node_0("), "{lighting}");
        let pixel = composed.hlsl.split("void graph_pixel()").nth(1).and_then(|r| r.split("#endif").next()).unwrap();
        assert!(!pixel.contains("node_0("), "{pixel}");
    }

    #[test]
    fn a_curve_fits_the_engines_four_pieces() {
        let curve = Curve {
            keys: vec![
                CurveKey { time: 0.0, value: 0.0, ease: Ease::Linear },
                CurveKey { time: 0.3, value: 1.0, ease: Ease::Smooth },
                CurveKey { time: 0.8, value: 0.5, ease: Ease::Smooth },
                CurveKey { time: 1.0, value: 2.0, ease: Ease::Linear },
            ],
            variance: 0.25,
        };
        let packed = spline5(&curve);
        // The engine's SampleSpline5: the piece the time falls in, as a cubic in absolute time.
        let sample = |t: f32| {
            let ends = packed[4];
            let i = if t < ends[0] { 0 } else if t < ends[1] { 1 } else if t < ends[2] { 2 } else { 3 };
            let p = packed[i];
            p[0] * t * t * t + p[1] * t * t + p[2] * t + p[3]
        };
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            assert!((sample(t) - curve.at(t)).abs() < 1e-3, "at {t}: {} vs {}", sample(t), curve.at(t));
        }
        assert_eq!(packed[4][3], 0.25);
    }

    #[test]
    fn a_value_is_converted_between_types() {
        assert_eq!(convert("x", "float", "float"), "x");
        assert_eq!(convert("x", "float", "float3"), "((float3)(float)(x))");
        assert_eq!(convert("v", "float4", "float2"), "((float2)((v).xy))");
        assert_eq!(convert("v", "float2", "float4"), "float4((float2)(v), (float)0, (float)0)");
    }

    #[test]
    fn a_write_is_read_back() {
        assert_eq!(read_back(" surfaceData.uv = value; "), "value = surfaceData.uv;");
        assert_eq!(read_back("#ifdef PHONG\n\ts.e = value;\n#endif"), "#ifdef PHONG\nvalue = s.e;\n#endif");
    }
}
