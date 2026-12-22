//! What an effect material looks like, read from the graph modules it is built from.

use crate::parsers::effects::curve::{ColourCurve, Curve};
use crate::ui::object_viewer::Loader;
use serde_json::Value;
use std::collections::HashMap;

pub const MAX_LAYERS: usize = 8;
pub const MAX_TEXTURES: usize = 4;
pub const RAMP: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    Alpha,
    Additive,
    /// Half way: the colour adds while the alpha still darkens what is behind.
    Premultiplied,
}

/// A layer target past the graphs' own (albedo 0, alpha 1, glow 2): a colour texture, its colour into albedo and its alpha into alpha.
pub const BOTH: u8 = 3;
/// A layer target that moves where every later layer reads its texture: by its red and green less a half, times its scalar,
/// read across `frames[0]` strips of the coordinates, tiled and scrolled (MuddleTexFlipbook); or, with the shape `MUDDLE`, a
/// noise the later masks that read it move by.
pub const DISTORT: u8 = 6;
/// The layer target for the graphs' subsurface (their channel 3): it starts black, and adds to albedo where the look is lit.
pub const SUBSURFACE: u8 = 4;
/// The shape of a layer that is how squarely the surface faces the camera: 1 face on, 0 edge on.
pub const FACING: u8 = 4;
/// The shape of a layer that reads albedo, alpha or glow as built so far, plus that channel.
pub const FROM: u8 = 5;
/// The shape of a layer that is one number per particle, picked between its first two remap values.
pub const PICKED: u8 = 8;
/// The shape of a layer that is one number per particle, its remap read at the share of its life gone (`LifetimeData_ToChannel`).
pub const LIFE: u8 = 10;
/// The shape of a layer that is one colour, its first three remap values (`MATERIAL_CustomMaterial` without its field).
pub const COLOUR: u8 = 11;
/// The shape of a layer that is a sphere about a point of the model's own space (`PXL_Mask_Sphere`), drawn on models only.
pub const SPHERE: u8 = 12;
/// The shape of a layer that reads the subsurface as built so far.
pub const FROM_SUBSURFACE: u8 = 13;

/// Graph modules that write the ambient occlusion, which otherwise stays the game's 1 (`IndirectColor.w`): a later copy
/// from it reads what this view does not know.
const WRITES_OCCLUSION: &[&str] = &[
    "addnormalaogloss_texinit",
    "aotex",
    "basic_flipbooklooppbr",
    "basic_flipbookpbr",
    "data_groundnormals",
    "data_groundnormals_triplanar",
    "data_inheritnormals",
    "data_inheritoriginalmaterial",
    "data_samplenormals",
    "decal_sampler_dielectric_flipbook",
    "decal_sampler_dieletric",
    "dielectric",
    "dielectricspecgloss_grdtbn",
    "disablereprojectedlight",
    "explosion_normalaoheat",
    "extranormal_local",
    "extranormal_world",
    "flipbookrandompick_dielectricspecglossbn",
    "flipbookrandompick_dielectricspecglossbn_ssrefrac",
    "groundbreak_direction",
    "groundbreak_radial",
    "groundtexture_onmeshparticles",
    "inherit_samplenormal_texcalc",
    "inherit_samplenormal_texturing",
    "innermaterial_local",
    "innermaterial_world",
    "innermaterial_tileground",
    "normal_add",
    "normalonly",
    "pbr_normalaogloss",
    "pbrspeccolouraoglossalpha",
    "prtcl_pbr_alpha",
    "prtcl_pbrspeccolouraoglossalpha",
    "shattered_insidematerial",
    "sim_smoke",
    "sim_smoke_samplegroundalbedo",
    "smoke",
    "specularpbr",
    "trail_samplerpbr",
    "vertex_ground_cracks",
    "vtx_ground_cracks",
    "vtx_ground_cracks_byalpha",
];
/// The shape of a `DISTORT` layer that is the game's muddle (`UTILITY_MuddleTexture`): a remapped grey noise the masks after it
/// may move their coordinates by, each as far as its `muddle` says.
pub const MUDDLE: u8 = 9;

/// One mask or texture the material samples, and what it does with the value.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// A `.dds` path; `None` for a mask made from the texture coordinates.
    pub texture: Option<String>,
    pub srgb: bool,
    /// For a coordinate mask: 1 along U, 2 along V, 3 out from the middle; else `FROM` or `PICKED`.
    pub shape: u8,
    /// The texture's channel: 0 colour, 1 red, 2 green, 3 blue, 4 alpha, 5 colour times alpha.
    pub channel: u8,
    pub target: u8,
    /// Add, subtract, multiply, override, max, min, erosion, threshold.
    pub op: u8,
    pub scalar: f32,
    pub tiling: [f32; 2],
    pub scroll: [f32; 2],
    pub offset: [f32; 2],
    /// How far each particle's coordinates are shifted at random, either way.
    pub jitter: [f32; 2],
    pub rotation: [f32; 2],
    pub frames: [f32; 2],
    pub remap: [f32; 8],
    /// How far the muddle moves this layer's coordinates, its `Muddle Intensity`, then the two `Muddle Edges Preservation`
    /// blends; 0 when it reads no muddle.
    pub muddle: [f32; 3],
    /// A coordinate mask made from the coordinates as UV_CTRLs leaves them (`UV Selection` 2) rather than the model's own.
    pub pixel_uvs: bool,
    /// Read around the middle, by distance and angle (`UV Axis` Radial), as the game's texture masks may be.
    pub radial: bool,
    /// The coordinates drawn in toward the middle by their distance from it raised to this (`UV Collapse`); 0 leaves them.
    pub collapse: f32,
    /// A `SPHERE` layer: its centre and radius in the model's own space, how much each axis counts, and its ramp.
    pub sphere: [f32; 8],
    /// Its value may pass one or fall below nought (`Mask Values` Unbound) rather than being clamped.
    pub unbound: bool,
}

impl Layer {
    /// A layer that overrides albedo with what it reads, untiled and unremapped, to fill in.
    fn plain() -> Self {
        Self { texture: None, srgb: false, shape: 0, channel: 0, target: 0, op: 3, scalar: 0.0, tiling: [1.0; 2], scroll: [0.0; 2], offset: [0.0; 2], jitter: [0.0; 2], rotation: [0.0; 2], frames: [1.0; 2], remap: sampled(None), muddle: [0.0; 3], pixel_uvs: false, radial: false, collapse: 0.0, sphere: [0.0; 8], unbound: false }
    }
}

/// One edge of a ring model as FX_Ring_CTRLs moves it: its corners near the middle (`inner`) or at its rim (`outer`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingEdge {
    /// The scale when it is not taken from the vertex alpha: the inner corners' own, the rim's less one.
    pub radius: f32,
    /// The scale is the vertex alpha raised to `power`, fitted from `ctrls[0]..ctrls[1]` onto `ctrls[2]..ctrls[3]`.
    pub by_alpha: bool,
    pub power: f32,
    pub ctrls: [f32; 4],
}

/// FX_Ring_CTRLs: a ring model's corners scaled out from its middle across the ground, those within its first metre by
/// the inner edge and those at the rim by the outer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    pub inner: RingEdge,
    pub outer: RingEdge,
    /// The vertex alpha over the particle's life, eight samples, as LifetimeData_to_VertexColor writes it; `None` for the
    /// particle's own alpha.
    pub life: Option<[f32; 8]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub layers: Vec<Layer>,
    pub blend: Blend,
    /// Colour read from the alpha built so far, through this ramp, as most effect materials colour a grey mask.
    pub ramp: Option<[[f32; 3]; RAMP]>,
    pub ramp_from_alpha: bool,
    /// The ramp reads the glow's red and recolours the glow alone (`Channel_LookUpColor` on emissive).
    pub ramp_from_glow: bool,
    pub alpha_life: Option<Curve>,
    /// How much the alpha curve eats into the mask rather than fading it evenly.
    pub erosion: f32,
    pub alpha_scale: f32,
    pub brightness_life: Option<Curve>,
    pub colour_life: Option<ColourCurve>,
    pub size_life: Vec<Curve>,
    pub size_range: [f32; 2],
    pub size_xyz: Option<[Curve; 3]>,
    pub roll: [f32; 2],
    pub lift: [f32; 3],
    /// The edge of a trail fades, from its width mask.
    pub soft_edge: bool,
    /// A flipbook that plays over each particle's life, its cells across and down.
    pub flipbook: Option<[f32; 2]>,
    /// How the flipbook plays, as `flipbook_cell` reads it: 0 once over life, above 0 that many times over life, looping,
    /// below 0 by the clock, that many times a second.
    pub flipbook_play: f32,
    /// What the colour is multiplied by.
    pub tint: [f32; 3],
    /// Alpha is also taken from how bright the colour is.
    pub luminance_alpha: bool,
    /// A trail's texture runs with distance travelled rather than along its length.
    pub standing: bool,
    /// The alpha's last step, the game's smoothstep around a centre with a steepness.
    pub alpha_step: Option<[f32; 2]>,
    /// Graph modules this view does not reproduce, by name.
    pub skipped: Vec<String>,
    /// Why the material is not drawn: it makes something this view cannot.
    pub left_out: Option<&'static str>,
    /// The material bends the picture behind it rather than drawing colour of its own.
    pub bend: Option<Bend>,
    /// The particles are joined in order into one ribbon, rather than drawn one by one.
    pub chains: bool,
    /// Fades where the particle nears what lies behind it: the gap in world units, then the smoothstep's centre and steepness.
    pub soft_particle: Option<[f32; 3]>,
    /// The scene's lights fall on its albedo, as on every effect material whose graphs do not turn lighting off.
    pub lit: bool,
    /// What albedo is multiplied by before the colour ramp (`DarkenTex`) and after it, just before lighting (`DarkenTex_PreLight`).
    pub darken: [f32; 2],
    /// Each particle's albedo times a number between the first two, picked by its seed through the game's smoothstep
    /// with the last two as centre and steepness (`PerParticle_AlbedoMulti`).
    pub vary: Option<[f32; 4]>,
    /// Every texture coordinate scaled then moved before any layer reads it (`UV_CTRLs`): x and y the scale, z and w the move.
    pub uv_ctrl: [f32; 4],
    /// A ring model's corners moved as `Ring` says.
    pub ring: Option<Ring>,
    /// The material compiled from its own graphs, drawn in place of what the fields above make of it.
    pub shader: Option<super::graph::Shader>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            blend: Blend::Alpha,
            ramp: None,
            ramp_from_alpha: false,
            ramp_from_glow: false,
            alpha_life: None,
            erosion: 0.0,
            alpha_scale: 1.0,
            brightness_life: None,
            colour_life: None,
            size_life: Vec::new(),
            size_range: [1.0, 1.0],
            size_xyz: None,
            roll: [0.0, 0.0],
            lift: [0.0; 3],
            soft_edge: false,
            flipbook: None,
            flipbook_play: 0.0,
            tint: [1.0; 3],
            luminance_alpha: false,
            standing: false,
            alpha_step: None,
            skipped: Vec::new(),
            left_out: None,
            bend: None,
            chains: false,
            soft_particle: None,
            lit: true,
            darken: [1.0; 2],
            vary: None,
            uv_ctrl: [1.0, 1.0, 0.0, 0.0],
            ring: None,
            shader: None,
        }
    }
}

/// How a haze material moves the picture behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bend {
    /// The red and green of its colour push the picture, scaled by this.
    Shimmer(f32),
    /// The picture is blurred outward from the particle's centre by this many centimetres, inward when negative.
    Blur(f32),
}

/// One graph module in a material, its parameters laid over the module's own.
pub struct Instance {
    pub name: String,
    pub(super) params: HashMap<String, Value>,
    /// The blend the module's graph forces on the material.
    pub(super) blend: Option<String>,
    /// The module's graph turns the scene's lighting off (`lighting_disabled`).
    pub(super) unlit: bool,
}

fn as_f32(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).or_else(|| v.as_bool().map(|b| b as u8 as f32))
}

impl Instance {
    fn value(&self, name: &str) -> Option<&Value> {
        self.params.get(name).and_then(|p| p.get("value"))
    }

    pub fn has(&self, name: &str) -> bool {
        self.params.contains_key(name)
    }

    pub fn uint(&self, name: &str) -> u32 {
        self.value(name).and_then(as_f32).map_or(0, |n| n.max(0.0) as u32)
    }

    pub fn float(&self, name: &str) -> f32 {
        self.value(name).and_then(|v| as_f32(v).or_else(|| v.get(0).and_then(as_f32))).unwrap_or(0.0)
    }

    /// A value given as `[least, most]`, or one number for both.
    pub fn range(&self, name: &str) -> [f32; 2] {
        match self.value(name) {
            Some(Value::Array(a)) => [a.first().and_then(as_f32).unwrap_or(0.0), a.get(1).and_then(as_f32).unwrap_or(0.0)],
            Some(v) => [as_f32(v).unwrap_or(0.0); 2],
            None => [0.0; 2],
        }
    }

    pub fn floats<const N: usize>(&self, name: &str) -> [f32; N] {
        let list = self.value(name).and_then(Value::as_array);
        std::array::from_fn(|i| list.and_then(|a| a.get(i)).and_then(as_f32).unwrap_or(0.0))
    }

    /// Pairs of `[least, most]` for x and then y, as a four-number parameter keeps them; each pair's middle.
    pub fn pairs_mid(&self, name: &str) -> [f32; 2] {
        let v = self.floats::<4>(name);
        [(v[0] + v[1]) * 0.5, (v[2] + v[3]) * 0.5]
    }

    pub fn curve(&self, name: &str) -> Option<Curve> {
        Curve::from_json(self.params.get(name)?)
    }

    pub fn colour(&self, name: &str) -> Option<ColourCurve> {
        ColourCurve::from_json(self.params.get(name)?)
    }

    pub fn texture(&self, name: &str) -> Option<String> {
        let path = self.params.get(name)?.get("path")?.as_str()?;
        (!path.is_empty()).then(|| path.to_string())
    }

    fn srgb(&self, name: &str) -> bool {
        self.params.get(name).and_then(|p| p.get("srgb")).and_then(Value::as_bool).unwrap_or(false)
    }
}

/// The game's SmoothStep node, as the effect shader has it.
fn smooth_step(x: f32, centre: f32, steepness: f32) -> f32 {
    let c = centre.max(1e-4);
    let power = (2.0 / (1.0 - steepness).max(1e-3) - 1.0).clamp(-1e5, 1e5);
    let high = if c < 1.0 { ((1.0 - c.max(x)) / (1.0 - c)).clamp(0.0, 1.0) } else { 1.0 };
    let y = 1.0 - c - high.powf(power) * (1.0 - c) + (c.min(x) / c).clamp(0.0, 1.0).powf(power) * c;
    if y.is_nan() { c } else { y.clamp(0.0, 1.0) }
}

/// The game's `Vibrance`: a smoothstep raised to one over each colour channel, so the weakest channels fall away first.
/// The cell of a flipbook of `count` cells a particle `f` through its life shows at `now`, with its `seed` from 0 to 1, by
/// `play` (`Look::flipbook_play`): once over life (SampleFlipbookOnce2), `play` times over life looping
/// (SampleFlipbookLooping2), or by the clock from a start the seed picks. `particle_pool.wgsl` picks it the same way.
pub fn flipbook_cell(play: f32, count: f32, f: f32, now: f32, seed: f32) -> f32 {
    let count = count.max(1.0);
    if play > 0.0 {
        (f * play * count).floor().rem_euclid(count)
    } else if play < 0.0 {
        ((now * -play + seed) * count).floor().rem_euclid(count)
    } else {
        (f * count).floor().clamp(0.0, count - 1.0)
    }
}

fn vibrance(value: f32, colour: [f32; 3]) -> [f32; 3] {
    let v = value.clamp(0.0, 1.0);
    let s = (3.0 * v * v - 2.0 * v * v * v).clamp(0.0, 1.0);
    colour.map(|c| s.powf(1.0 / (c + 1e-5)))
}

#[derive(Default)]
struct Graph {
    params: HashMap<String, Value>,
    blend: Option<String>,
    unlit: bool,
}

/// Each graph module's own parameter values, read once per load.
#[derive(Default)]
pub struct Graphs {
    defaults: HashMap<String, Graph>,
}

/// A parameter's values by name: the first by the parameter's own, each after it (a fragment's further uniforms, such as a
/// sampled texture's size) by the name and `#1`, `#2`, ...
fn each_value<'a>(name: &'a str, list: &'a [Value]) -> impl Iterator<Item = (String, Value)> + 'a {
    list.iter().enumerate().map(move |(i, v)| (if i == 0 { name.to_string() } else { format!("{name}#{i}") }, v.clone()))
}

pub fn read_json(path: &str, loader: &mut Loader<'_>) -> Option<Value> {
    let text = crate::parsers::utils::decode_text_lossy(&loader(path)?);
    let (_, body) = crate::parsers::utils::split_json_body(&text)?;
    serde_json::from_str(body).ok()
}

impl Graphs {
    fn defaults(&mut self, graph: &str, loader: &mut Loader<'_>) -> &Graph {
        self.defaults.entry(graph.to_ascii_lowercase()).or_insert_with(|| {
            let doc = read_json(graph, loader);
            let nodes = doc.as_ref().and_then(|d| d.get("nodes")).and_then(Value::as_array);
            let params = nodes.into_iter().flatten().filter_map(|n| Some((n.get("custom_parameter")?.as_str()?, n.get("parameters")?.as_array()?))).flat_map(|(name, list)| each_value(name, list)).collect();
            let blend = doc.as_ref().and_then(|d| d.get("overriden_blend_mode")).and_then(Value::as_str).map(str::to_string);
            let unlit = doc.as_ref().and_then(|d| d.get("lighting_disabled")).and_then(Value::as_bool).unwrap_or(false);
            Graph { params, blend, unlit }
        })
    }

    /// A material's graph modules in order, each with its parameters resolved.
    pub fn instances(&mut self, material: &Value, loader: &mut Loader<'_>) -> Vec<Instance> {
        let list = material.get("graphinstances").and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .filter_map(|g| {
                let parent = g.get("parent")?.as_str()?;
                let graph = self.defaults(parent, loader);
                let (mut params, blend, unlit) = (graph.params.clone(), graph.blend.clone(), graph.unlit);
                for custom in g.get("custom_parameters").and_then(Value::as_array).into_iter().flatten() {
                    let (Some(name), Some(list)) = (custom.get("name").and_then(Value::as_str), custom.get("parameters").and_then(Value::as_array)) else { continue };
                    // A fragment's uniforms after the first, by `name#1`, `name#2`, ...
                    for (extra, own) in each_value(name, list).skip(1) {
                        if !own.as_object().is_some_and(|o| o.is_empty()) {
                            params.insert(extra, own);
                        }
                    }
                    let Some(own) = list.first() else { continue };
                    // A parameter written as `{}` was left at zero, except a curve, which the file then does not carry.
                    let curve_default = params.get(name).is_some_and(|d| d.get("points").is_some() || d.get("A").is_some());
                    if own.as_object().is_some_and(|o| o.is_empty()) && curve_default {
                        continue;
                    }
                    params.insert(name.to_string(), own.clone());
                }
                let name = parent.rsplit('/').next().unwrap_or(parent).trim_end_matches(".fxgraph").to_ascii_lowercase();
                Some(Instance { name, params, blend, unlit })
            })
            .collect()
    }
}

fn sampled(curve: Option<Curve>) -> [f32; 8] {
    std::array::from_fn(|i| curve.as_ref().map_or(i as f32 / 7.0, |c| c.at(i as f32 / 7.0)))
}

fn luminance(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

/// Graph modules that change nothing this view draws.
const QUIET: &[&str] = &[
    "disablezwrites",
    "cameradepthbias",
    "zbias",
    "renderorder_01",
    "renderorder_02",
    "groupseed",
    "indirectlightmult",
    "tweak_gloss",
    "tweak_speccolour",
    "disablealphatesting",
    "addvertexcolouralpha",
    "data_timedata_to_vtxc",
    "contactprojectivedecal",
    "heightterrainproject",
    "mask_contactstatic",
    "utility_muddleflowtex",
    "fxlit_init",
    "hdr",
    "renderorder_03",
    "sss_fromalbedo",
    "environmentcolor_overridesss",
    "addgrittyness_albedo",
    "postfx_trailphase_blur",
    "trail_uvselect",
    "shimmer",
    "6ptlighting",
    "darkentex_byalpha",
    "muddletex_byalpha",
    "alpha_traildistance_mask",
    "alpha_trailgradient_mask",
    "scalexyz_velocity",
    "custom_chaintotrail",
    "chaintotrail",
    "custom_mainuv_actorscale",
];

fn bending_texture(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    ["distort", "shimmer", "refract"].iter().any(|w| path.contains(w))
}

pub const BENDS: &str = "a haze or blur that bends the picture behind it";
pub const SHADOW_ONLY: &str = "a shadow cast with nothing drawn";
pub const LIQUID: &str = "liquid the game shapes from a field as it plays";

/// A graph's albedo, alpha, glow and subsurface by number; the rest are channels this view does not draw.
fn drawn(channel: u32) -> Option<u8> {
    match channel {
        0..=2 => Some(channel as u8),
        3 => Some(SUBSURFACE),
        _ => None,
    }
}

fn mid([low, high]: [f32; 2]) -> f32 {
    (low + high) * 0.5
}

/// How far a mask moves its coordinates by the muddle a `UTILITY_MuddleTexture` before it made, when it reads it
/// (`Muddle Data` 1): the middle of its `Muddle Intensity`, and its `Muddle Edges Preservation` where it has one.
fn muddled(g: &Instance) -> [f32; 3] {
    if g.uint("Muddle Data") != 1 {
        return [0.0; 3];
    }
    let [low, high] = g.range("Muddle Intensity");
    let [edges, rounding] = if g.has("Muddle Edges Preservation") { g.floats::<2>("Muddle Edges Preservation") } else { [0.0; 2] };
    [(low + high) * 0.5, edges, rounding]
}

impl Look {
    /// The look of a material from its graph modules, in the order the material lists them.
    pub fn from_instances(instances: &[Instance]) -> Self {
        let mut look = Look::default();
        let mut layers = Vec::new();
        let (mut warps, mut shadow_only, mut liquid) = (false, false, false);
        let (mut blur, mut shimmering, mut shimmer) = (None, false, 1.0);
        // How far the material's coordinates move a second before any layer reads them (`Scroll_UVs`).
        let mut uv_scroll = [0.0f32; 2];
        // The grid a UV_Flipbook cuts the coordinates into, a cell to each particle.
        let mut uv_cells: Option<[f32; 2]> = None;
        // A layer that moves where the others read, put first: the game moves the coordinates before any texture is read.
        let mut distort: Option<Layer> = None;
        // The vertex alpha over life, which a ring may be scaled by.
        let mut vertex_alpha: Option<[f32; 8]> = None;
        // The ambient occlusion is still the game's 1, no module having written it.
        let mut occlusion_known = true;
        // Each axis's size times this, from Scale_XYZ, over whatever other modules make of it.
        let mut scaled = [1.0f32; 3];
        for (at, g) in instances.iter().enumerate() {
            if WRITES_OCCLUSION.contains(&g.name.as_str()) {
                occlusion_known = false;
            }
            if g.unlit {
                look.lit = false;
            }
            // Saturation and hue shifts, which this view does not draw.
            if g.name.starts_with("mask_") && g.uint("Operation on Channel") > 7 {
                look.skipped.push(g.name.clone());
                continue;
            }
            let forced = match g.blend.as_deref() {
                Some("Shimmer") => {
                    if g.name.contains("blur") || g.name.ends_with("_centerobject") {
                        let intensity = g.float("Blur Intensity");
                        blur = Some(if intensity == 0.0 { 100.0 } else { intensity });
                    } else if g.name.contains("shimmer") {
                        shimmering = true;
                    } else {
                        warps = true;
                    }
                    true
                }
                Some(mode) if mode.contains("ShadowOnly") => {
                    shadow_only = true;
                    true
                }
                Some("Additive") => {
                    look.blend = Blend::Additive;
                    true
                }
                Some("Addablend" | "DownScaledAddablend" | "PremultipliedAlphaBlend") => {
                    look.blend = Blend::Premultiplied;
                    true
                }
                Some("AlphaBlend" | "NoZWriteAlphaBlend" | "DownScaledAlphaBlend" | "ForegroundAlphaBlend" | "AlphaBlendNoGI") => {
                    look.blend = Blend::Alpha;
                    true
                }
                _ => false,
            };
            match g.name.as_str() {
                "forceadditive" => look.blend = Blend::Additive,
                "disablelighting" | "nolighting" => look.lit = false,
                "darkentex" => look.darken[0] *= g.float("scale"),
                "darkentex_prelight" => look.darken[1] *= g.float("scale"),
                "perparticle_albedomulti" => {
                    let [low, high] = g.floats::<2>("00. Min & Max Variance");
                    let [centre, steepness] = g.floats::<2>("01. Variance Steepness");
                    look.vary = Some([low, high, centre, steepness]);
                }
                // Over vertex alpha rather than time, which the particles here do not carry.
                "scroll_uvs" if g.uint("Scroll Over:") != 0 => look.skipped.push(g.name.clone()),
                "scroll_uvs" => {
                    let speed = g.floats::<2>("00. Scrolling Speed");
                    uv_scroll = [uv_scroll[0] + speed[0], uv_scroll[1] + speed[1]];
                }
                "forceaddablend" => look.blend = Blend::Premultiplied,
                "forcealpha" | "forcedownscaledalphablend" | "forcenozwritealphablend" => look.blend = Blend::Alpha,
                "basiccolour" | "basiccolourlod" | "dielectricspecgloss" => {
                    let texture = g.texture("base_color_texture").or_else(|| g.texture("AlbedoTransparency_TEX"));
                    if let Some(texture) = texture {
                        layers.push(Layer { texture: Some(texture), srgb: true, target: BOTH, ..Layer::plain() });
                    }
                }
                "mask_texturestatic" | "mask_texturestatic_atlas" | "mask_dispersedtexturestatic" => {
                    let (Some(texture), Some(target)) = (g.texture("Texture"), drawn(g.uint("Channel to Affect"))) else { continue };
                    let multiplier = if g.has("UV Tiling Multiplier") { g.range("UV Tiling Multiplier") } else { [1.0, 1.0] };
                    let tiling = g.pairs_mid("UV Tiling");
                    let offset = g.floats::<4>("UV Offset");
                    let frames = if g.has("Number of Frames") { g.floats::<2>("Number of Frames").map(|f| f.max(1.0)) } else { [1.0; 2] };
                    layers.push(Layer {
                        texture: Some(texture),
                        srgb: g.srgb("Texture"),
                        shape: 0,
                        channel: g.uint("Texture Channel") as u8,
                        target,
                        op: g.uint("Operation on Channel") as u8,
                        scalar: g.float("Operations Scalar"),
                        tiling: [tiling[0] * (multiplier[0] + multiplier[1]) * 0.5, tiling[1] * (multiplier[0] + multiplier[1]) * 0.5],
                        scroll: g.pairs_mid("UV Scrolling"),
                        offset: [(offset[0] + offset[1]) * 0.5, (offset[2] + offset[3]) * 0.5],
                        jitter: [(offset[1] - offset[0]).abs() * 0.5, (offset[3] - offset[2]).abs() * 0.5],
                        rotation: g.range("UV Rotation"),
                        frames,
                        remap: sampled(g.curve("Texture Remap")),
                        muddle: muddled(g),
                        pixel_uvs: true,
                        radial: g.float("UV Axis") != 0.0,
                        collapse: mid(g.range("UV Collapse")),
                        ..Layer::plain()
                    });
                }
                "mask_uvs_static" | "mask_animated_particle" => {
                    let Some(target) = drawn(g.uint("Channel to Affect")) else { continue };
                    let scale = g.floats::<2>("Scale Adjustment");
                    layers.push(Layer {
                        shape: 1 + g.uint("Mask Type").min(2) as u8,
                        channel: 1,
                        target,
                        op: g.uint("Operation on Channel") as u8,
                        scalar: g.float("Operations Scalar"),
                        tiling: [if scale[0] == 0.0 { 1.0 } else { scale[0] }, if scale[1] == 0.0 { 1.0 } else { scale[1] }],
                        remap: sampled(g.curve("Mask Shape")),
                        muddle: muddled(g),
                        pixel_uvs: g.uint("UV Selection") == 2,
                        ..Layer::plain()
                    });
                }
                // Over world coordinates, which this view does not read the noise by.
                "utility_muddletexture" if g.uint("UV Type") >= 2 => look.skipped.push(g.name.clone()),
                "utility_muddletexture" => {
                    let Some(texture) = g.texture("Texture") else { continue };
                    // The noise starts at a random place for each particle, anywhere on the tile.
                    layers.push(Layer {
                        texture: Some(texture),
                        shape: MUDDLE,
                        channel: 1,
                        target: DISTORT,
                        tiling: g.pairs_mid("UV Tiling"),
                        scroll: g.pairs_mid("UV Scrolling"),
                        offset: [0.5; 2],
                        jitter: [0.5; 2],
                        rotation: g.range("UV Rotation"),
                        remap: sampled(g.curve("Texture Remap")),
                        radial: g.float("UV Axis") != 0.0,
                        collapse: mid(g.range("UV Collapse")),
                        ..Layer::plain()
                    });
                }
                // Over the particle's life: the other times it may run over are taken as that.
                "lifetimedata_to_vertexcolor" if g.uint("Channel") == 3 => vertex_alpha = Some(sampled(g.curve("Lifetime Control"))),
                "lifetimedata_to_vertexcolor" => {}
                // Over the particle's own life; the emitter's, a timeline's or custom data are not known to the cards here.
                "lifetimedata_tochannel" if g.uint("Lifetime Type") != 0 || g.uint("Operation on Channel") > 7 => look.skipped.push(g.name.clone()),
                // Its channels past emissive are subsurface, specular, glossiness and occlusion, which this view does not draw.
                "lifetimedata_tochannel" => match drawn(g.uint("Channel to Affect")) {
                    Some(target) => layers.push(Layer {
                        shape: LIFE,
                        target,
                        op: g.uint("Operation on Channel") as u8,
                        scalar: g.float("Operations Scalar"),
                        remap: sampled(g.curve("Lifetime Control Curve")),
                        ..Layer::plain()
                    }),
                    None => occlusion_known &= g.uint("Channel to Affect") != 6,
                },
                "uv_ctrls" => {
                    // The game's ScaleUVMaya: scaled about its pivot, given in Maya's coordinates with v upward, then moved.
                    let [sx, sy, mx, my] = g.floats::<4>("00. Scale & Move UV");
                    let [px, py] = g.floats::<2>("- Pivot Fix");
                    let (s, p) = ([1.0 + sx, 1.0 + sy], [px, 1.0 - py]);
                    let t = look.uv_ctrl;
                    look.uv_ctrl = [t[0] * s[0], t[1] * s[1], t[2] * s[0] + p[0] * (1.0 - s[0]) + mx, t[3] * s[1] + p[1] * (1.0 - s[1]) + my];
                }
                "fx_ring_ctrls" => {
                    let edge = |radius: &str, by: &str, power: &str, ctrls: &str| RingEdge { radius: g.float(radius), by_alpha: g.float(by) != 0.0, power: g.float(power), ctrls: g.floats::<4>(ctrls) };
                    look.ring = Some(Ring {
                        inner: edge("00. Radius", "- Radius by Alpha", "01. Alpha Power", "02. Alpha CTRLs"),
                        outer: edge("03. Outer Radius", "- Outer Radius by Alpha", "04. Outer Radius Alpha Power", "05. Outer Radius Alpha CTRLs"),
                        life: None,
                    });
                }
                "trail_sampler" | "alpha_texture_mask" => {
                    let Some(texture) = g.texture("00. Mask Texture ( GRAYSCALE )") else { continue };
                    look.standing = matches!(g.uint("- UV Selection"), 3 | 4);
                    let turn = g.float("- Rotate UV") * std::f32::consts::PI;
                    layers.push(Layer {
                        texture: Some(texture),
                        channel: 1,
                        target: if g.name == "trail_sampler" { BOTH } else { 1 },
                        op: if g.name == "trail_sampler" { 3 } else { 2 },
                        tiling: if g.has("02. Texture Tile") { g.floats::<2>("02. Texture Tile") } else { [1.0; 2] },
                        scroll: g.floats::<2>("03. Texture Scrolling"),
                        rotation: [turn, turn],
                        ..Layer::plain()
                    });
                }
                "basic_flipbook" => {
                    let Some(texture) = g.texture("00. Flipbook Texture") else { continue };
                    let frames = g.floats::<2>("01. Number of Frames X & Y").map(|f| f.max(1.0));
                    if g.float("- Random Frame per Particle") == 0.0 {
                        look.flipbook = Some(frames);
                    }
                    layers.push(Layer { texture: Some(texture), srgb: g.srgb("00. Flipbook Texture"), channel: 0, target: 0, op: 3, frames, ..Layer::plain() });
                }
                "mask_fresnelstatic" => {
                    let Some(target) = drawn(g.uint("Channel to Affect")) else { continue };
                    let shape = g.curve("Mask Shape");
                    let ramp = g.float("Fresnel Ramp");
                    let remap = std::array::from_fn(|i| {
                        let facing = (i as f32 / 7.0).powf(ramp);
                        shape.as_ref().map_or(facing, |c| c.at(facing))
                    });
                    layers.push(Layer { shape: FACING, channel: 1, target, op: g.uint("Operation on Channel") as u8, scalar: g.float("Operations Scalar"), remap, ..Layer::plain() });
                }
                "lightning_main" => {
                    let Some(texture) = g.texture("00. Lightning Texture ( 4x1 )") else { continue };
                    layers.push(Layer { texture: Some(texture), channel: 1, target: 1, op: 3, frames: [4.0, 1.0], ..Layer::plain() });
                    let [steepness, floor] = g.floats::<2>("01. Lightning Steepness & Vibrance Range");
                    let colour = g.floats::<3>("02. Lightning Color");
                    look.alpha_step = Some([0.0, steepness]);
                    look.ramp_from_alpha = true;
                    look.ramp = Some(std::array::from_fn(|i| {
                        let alpha = smooth_step(i as f32 / (RAMP - 1) as f32, 0.0, steepness);
                        let lit = vibrance(alpha * (1.0 - floor) + floor, colour);
                        std::array::from_fn(|k| lit[k] * colour[k] * 100.0)
                    }));
                }
                "6ptinputs_flipbook" => {
                    let Some(texture) = g.texture("6pt MDC1 + Albedo").or_else(|| g.texture("6pt MDC1 + Emissive")) else { continue };
                    let frames = g.floats::<2>("FlipbookSize(X,Y)").map(|f| if f < 1.0 { 6.0 } else { f });
                    look.flipbook = Some(frames);
                    let albedo = g.floats::<3>("Albedo Color");
                    if albedo != [0.0; 3] {
                        look.tint = std::array::from_fn(|i| look.tint[i] * albedo[i]);
                    }
                    layers.push(Layer { texture: Some(texture), target: BOTH, frames, ..Layer::plain() });
                }
                // Flipbooks the game plays once over life or loops: their colour into albedo (and, where the module says so,
                // their alpha into alpha), the frame by the particle's age unless each particle picks its own.
                "basic_flipbookpbr" | "basic_flipbooksmoke" | "basic_flipbookloop" | "basic_flipbooklooppbr" | "basic_flipbooklooppbr_trunk" => {
                    let (texture, size, speed) = match g.name.as_str() {
                        "basic_flipbookpbr" => ("00. Flipbook Albedo", "04. Number of Frames X & Y", ""),
                        "basic_flipbooksmoke" => ("00. Flipbook Albedo", "03. Number of Frames X & Y", ""),
                        "basic_flipbookloop" => ("00. Looping Flipbook Texture", "01. Number of Frames X & Y", "02. Animation Speed & Curve"),
                        _ => ("00. Looping Flipbook Albedo", "04. Number of Frames X & Y", "05. Animation Speed & Curve"),
                    };
                    let Some(map) = g.texture(texture) else { continue };
                    let frames = if g.has(size) { g.floats::<2>(size).map(|f| f.max(1.0)) } else { [16.0; 2] };
                    if g.float("- Random Frame per Particle") == 0.0 {
                        look.flipbook = Some(frames);
                        look.flipbook_play = if speed.is_empty() {
                            0.0
                        } else if g.float("- Fixed Animation") != 0.0 {
                            // By the clock, the fixed speed's plays a second.
                            -(if g.has("- Fixed Animation Speed") { g.float("- Fixed Animation Speed") } else { 1.0 }).abs().max(1e-3)
                        } else {
                            (if g.has(speed) { g.floats::<2>(speed)[0] } else { 1.0 }).abs().max(1e-3)
                        };
                    }
                    let both = g.name.starts_with("basic_flipbooklooppbr") && g.float("00. Use_FlipbookAlbedoAlpha") != 0.0;
                    layers.push(Layer { texture: Some(map), srgb: g.srgb(texture), channel: 0, target: if both { BOTH } else { 0 }, op: 3, frames, ..Layer::plain() });
                }
                // A flipbook each particle picks one cell of, its colour and alpha both read.
                "flipbookrandompick_basic" | "flipbookrandompick_dielectricspecglossbn" => {
                    let texture = if g.name == "flipbookrandompick_basic" { "base_color_texture" } else { "AlbedoTransparency_TEX" };
                    let Some(map) = g.texture(texture) else { continue };
                    let n = if g.has("Flipbook_Size(XY)") { g.float("Flipbook_Size(XY)").max(1.0) } else { 2.0 };
                    layers.push(Layer { texture: Some(map), srgb: g.srgb(texture), target: BOTH, frames: [n, n], ..Layer::plain() });
                }
                // A flame baked into a square flipbook (SIM_Fire_TexInit, SIM_Fire_Loop_TexInit): its density in blue and
                // its cover in alpha, the alpha their product; no albedo, and a glow of the cover through the hue. The
                // first plays once over life, the loop by the clock from a start each particle picks.
                "sim_fire_texinit" | "sim_fire_loop_texinit" => {
                    let Some(map) = g.texture("02.MVDensity_Tex") else { continue };
                    let n = if g.has("01.FlipbookSize(X,Y)") { g.float("01.FlipbookSize(X,Y)").max(1.0) } else { 8.0 };
                    let frames = [n, n];
                    look.flipbook = Some(frames);
                    look.flipbook_play = if g.name == "sim_fire_texinit" { 0.0 } else { -(if g.has("Time Multi") { g.float("Time Multi") } else { 1.0 }).abs().max(1e-3) };
                    layers.push(Layer { texture: Some(map.clone()), channel: 4, target: 1, frames, ..Layer::plain() });
                    layers.push(Layer { texture: Some(map), channel: 3, target: 1, op: 2, frames, ..Layer::plain() });
                    let hue = if g.has("03.Hue") { g.floats::<3>("03.Hue") } else { [1.0, 0.35, 0.1] };
                    let boost = if g.has("04.RGB Channel Boost") { g.floats::<3>("04.RGB Channel Boost") } else { [1.0; 3] };
                    let range = if g.has("06.Range") { g.float("06.Range") } else { 1.0 };
                    let multi = if g.has("05.Emissive_Multi") { g.float("05.Emissive_Multi") } else { 1.0 };
                    look.ramp_from_alpha = true;
                    look.ramp = Some(std::array::from_fn(|i| {
                        let glow = vibrance(i as f32 / (RAMP - 1) as f32 * range, hue);
                        std::array::from_fn(|k| glow[k] * boost[k] * multi)
                    }));
                }
                // The old flipbook (FlipbookVtx): every texture's coordinates cut into a strip of cells across, stepped by the
                // clock at its speed in cells a second from where each particle's offset starts it.
                "flipbookold" => {
                    let n = match g.uint("flipbook_params") {
                        0 => 4.0,
                        n => n as f32,
                    };
                    let speed = if g.has("flipbook_params#1") { g.float("flipbook_params#1") } else { 2.0 };
                    uv_cells = Some([n, 1.0]);
                    look.flipbook = Some([n, 1.0]);
                    look.flipbook_play = -(speed / n).abs().max(1e-3);
                }
                // A flipbook stepped by the particle's alpha (SampleFlipbook), which mostly fades over its life: played once
                // over life here, its colour and alpha both read.
                "flipbookfromalpha" => {
                    let Some(map) = g.texture("Flipbook_tex") else { continue };
                    let frames = if g.has("Flipbook_tex#2") { g.floats::<2>("Flipbook_tex#2").map(|f| f.round().max(1.0)) } else { [4.0; 2] };
                    look.flipbook = Some(frames);
                    layers.push(Layer { texture: Some(map), srgb: g.srgb("Flipbook_tex"), target: BOTH, frames, ..Layer::plain() });
                }
                // MuddleTexFlipbook: every texture's coordinates moved by a distortion texture's red and green, read across
                // as many strips as the flipbook has cells and scrolled by the clock, the move held to one cell's width.
                // Its uniforms in order: the texture, its sampler, the frequency, the scroll, the intensity, the cells.
                "muddletexflipbook" => {
                    let Some(map) = g.texture("params") else { continue };
                    let given = |name: &str| g.params.get(name).and_then(|p| p.get("value")).is_some();
                    let freq = if given("params#2") { g.float("params#2") } else { 1.0 };
                    let scroll = if given("params#3") { g.floats::<2>("params#3") } else { [0.0; 2] };
                    let intensity = if given("params#4") { g.float("params#4") } else { 0.0 };
                    let frames = if given("params#5") { g.float("params#5").round().max(1.0) } else { 4.0 };
                    if intensity != 0.0 {
                        distort = Some(Layer { texture: Some(map), target: DISTORT, scalar: intensity / frames, tiling: [freq; 2], scroll, frames: [frames, 1.0], ..Layer::plain() });
                    }
                }
                // Each particle reads one cell of a grid of the texture coordinates, for every texture the material reads.
                "uv_flipbook" => uv_cells = Some(if g.has("Flipbook Size") { g.floats::<2>("Flipbook Size").map(|f| f.round().max(1.0)) } else { [2.0; 2] }),
                // A smoke simulation baked into a square flipbook (SIM_Smoke, SIM_Smoke2): each cell holds the normal in red
                // and green, the smoke's density in blue and its cover in alpha. SampleFlipbookOnce2 plays it once over
                // the particle's life; the main colour is the light it lets through (the SSS colour) times the density.
                "sim_smoke" | "sim_smoke2" => {
                    let (texture, size, sss) = if g.name == "sim_smoke" {
                        ("- SIMULATION TEXTURE", "00. Number of Frames", "04. SSS Color ( Main Color )")
                    } else {
                        ("02.NormalDensity_Tex", "00.FlipbookSize(X,Y)", "06.SSS_RGB")
                    };
                    let Some(texture) = g.texture(texture) else { continue };
                    let n = if g.has(size) { g.float(size).max(1.0) } else { 4.0 };
                    let frames = [n, n];
                    if g.float("- Random Frame per Particle") == 0.0 {
                        look.flipbook = Some(frames);
                    }
                    let colour = if g.has(sss) { g.floats::<3>(sss) } else { [0.5; 3] };
                    look.tint = std::array::from_fn(|i| look.tint[i] * colour[i]);
                    layers.push(Layer { texture: Some(texture.clone()), channel: 3, target: 0, frames, ..Layer::plain() });
                    layers.push(Layer { texture: Some(texture), channel: 4, target: 1, frames, ..Layer::plain() });
                }
                "col_rgb_mult" | "rgbmult_albedo_hdr" | "rgbmult_albedo_hdr_prelight" => {
                    let (colour, intensity) = if g.name == "col_rgb_mult" { ("Col_RGB_Mult", "Multiplier") } else { ("00. Albedo Multiplier ( R G B )", "01. Final Intensity") };
                    let c = if g.has(colour) { g.floats::<3>(colour) } else { [1.0; 3] };
                    let k = if g.has(intensity) { g.float(intensity) } else { 1.0 };
                    look.tint = std::array::from_fn(|i| look.tint[i] * c[i] * k);
                }
                "vibrance_albedo" | "vibrance_albedo_prelightfinal" => {
                    let hue = if g.has("- Hue") { g.floats::<3>("- Hue") } else { [1.0; 3] };
                    let boost = if g.has("- RGB Channel Boost") { g.floats::<3>("- RGB Channel Boost") } else { [1.0; 3] };
                    let k = if g.has("- Intensity") { g.float("- Intensity") } else { 1.0 };
                    look.tint = std::array::from_fn(|i| look.tint[i] * hue[i] * boost[i] * k);
                }
                // The smoothstep variants ship as empty graphs, with nothing to say where their step lies: their
                // alpha is taken from the brightness as the plain module takes it.
                "luminancealpha" | "luminancealphasmoothstep" | "luminancealphasmoothstep2" | "flipbookrandompick_luminancealphasmoothstep2" => look.luminance_alpha = true,
                "alpha_trailphase_mask" => {
                    look.alpha_life = g.curve("00. Alpha Curve");
                    look.erosion = g.float("01. Erosion Intensity");
                }
                "alpha_lifetime_mask_texturing" => {
                    look.alpha_life = g.curve("Alpha Mask Curve");
                    look.erosion = g.float("Erosion Intensity");
                }
                "vtx_trailphase_scale" => look.size_life.extend(g.curve("00. Scale Curve")),
                "alpha_trailwidth_mask" => look.soft_edge = true,
                "color_lifetime_albedomulti_texturing" | "color_lifetime_albedomulti_prelighting" => look.brightness_life = g.curve("Albedo Multiplier Curve"),
                "color_lifetime_emissivemulti_texturing" => look.brightness_life = g.curve("Emissive Multiplier Curve"),
                "colour" => look.colour_life = g.colour("Colour"),
                "alpha_multiply" => look.alpha_scale *= g.float("- Intensity"),
                "channeltochannel" => match (g.uint("From Channel"), drawn(g.uint("To Channel"))) {
                    (1, Some(target @ (0 | 2))) => {
                        let adjust = g.curve("Adjustment Curve");
                        look.ramp_from_alpha = true;
                        look.ramp = Some(std::array::from_fn(|i| [adjust.as_ref().map_or(i as f32 / (RAMP - 1) as f32, |c| c.at(i as f32 / (RAMP - 1) as f32)); 3]));
                        // The ramp colours the end result, so the copy is made as a layer too only when a later module reads it back.
                        if instances[at + 1..].iter().any(|later| later.name == "channeltochannel" && later.uint("From Channel") == target as u32) {
                            layers.push(Layer { shape: FROM + 1, target, op: g.uint("Operation") as u8, remap: sampled(adjust), ..Layer::plain() });
                        }
                    }
                    (from @ 0..=3, Some(target)) => {
                        let shape = if from == 3 { FROM_SUBSURFACE } else { FROM + from as u8 };
                        layers.push(Layer { shape, target, op: g.uint("Operation") as u8, remap: sampled(g.curve("Adjustment Curve")), ..Layer::plain() })
                    }
                    // From the occlusion no module has written: the game's 1 through the curve, the same for every particle.
                    (5, Some(target)) if occlusion_known => {
                        let one = g.curve("Adjustment Curve").map_or(1.0, |c| c.at(1.0));
                        let mut remap = [0.0; 8];
                        remap[..2].copy_from_slice(&[one, one]);
                        layers.push(Layer { shape: PICKED, target, op: g.uint("Operation") as u8, scalar: g.float("Operations Scalar"), remap, ..Layer::plain() });
                    }
                    // Into a channel this view does not draw: nothing changes here, but the occlusion may be no longer 1.
                    (_, None) if g.uint("Operation") <= 7 => occlusion_known &= g.uint("To Channel") != 5,
                    _ => look.skipped.push(g.name.clone()),
                },
                "channel_randomness" => match drawn(g.uint("Channel to Affect")) {
                    Some(target) => {
                        let [least, most] = g.range("Randomness Value");
                        let mut remap = [0.0; 8];
                        remap[..2].copy_from_slice(&[least, most]);
                        layers.push(Layer { shape: PICKED, target, op: g.uint("Operation on Channel") as u8, remap, ..Layer::plain() });
                    }
                    None => look.skipped.push(g.name.clone()),
                },
                "alpha_smoothstep" => look.alpha_step = Some(g.floats::<2>("00. Smoothstep")),
                // The same step, taken just before lighting rather than at the end, which for the alpha is the same.
                "alpha_smoothstep_prelight" if look.alpha_step.is_none() => look.alpha_step = Some([g.float("Center_value"), g.float("Steepness_value")]),
                // Alpha times one channel of a texture, read where the card's own coordinates say: the last of red, green, blue
                // and alpha switched on. One that blends between channels, turns the texture or fits its values to a range is
                // not drawn here.
                "addmask" => {
                    let uses = ["Use_R_channel", "Use_G_channel", "Use_B_channel", "Use_A_channel"].map(|p| g.float(p));
                    let channel = uses.iter().rposition(|&u| u != 0.0);
                    let whole = uses.iter().all(|&u| u == 0.0 || u == 1.0);
                    match (g.texture("Mask_tex"), channel) {
                        (Some(texture), Some(c)) if whole && g.float("RotateUV(Radians)") == 0.0 && g.float("Use Alpha Test Range") == 0.0 => {
                            layers.push(Layer { texture: Some(texture), srgb: g.srgb("Mask_tex"), channel: c as u8 + 1, target: 1, op: 2, ..Layer::plain() })
                        }
                        _ => look.skipped.push(g.name.clone()),
                    }
                }
                "custom_rune_engrave" => {
                    let Some(texture) = g.texture("Rune Texture") else { continue };
                    layers.push(Layer { texture: Some(texture), shape: 0, channel: 1, target: 1, op: 2, ..Layer::plain() });
                }
                "channel_lookupcolor" => {
                    let Some(colours) = g.colour("Color Look Up RGB") else { continue };
                    let multiplier = if g.has("Final Color Multiplier") { g.float("Final Color Multiplier") } else { 1.0 };
                    let map = |x: f32| {
                        let c = colours.at(x);
                        [c[0] * multiplier, c[1] * multiplier, c[2] * multiplier]
                    };
                    match g.uint("Channel Selection") {
                        // The glow alone, read by its red.
                        2 if look.ramp.is_none() || look.ramp_from_glow => {
                            let base = look.ramp.unwrap_or_else(|| std::array::from_fn(|i| [i as f32 / (RAMP - 1) as f32; 3]));
                            look.ramp = Some(base.map(|c| map(c[0].clamp(0.0, 1.0))));
                            look.ramp_from_glow = true;
                        }
                        // The albedo, or the glow where a ramp already colours albedo and glow together from the alpha.
                        0 | 2 => look.recolour(map),
                        _ => look.skipped.push(g.name.clone()),
                    }
                }
                "sssmult" => {
                    let strength = g.float("SSS_MultA");
                    let mut remap = [0.0; 8];
                    remap[..3].copy_from_slice(&g.floats::<3>("SSS_MultRGB").map(|c| c * strength));
                    layers.push(Layer { shape: COLOUR, target: SUBSURFACE, op: 2, remap, ..Layer::plain() });
                }
                "channel_vibrance" | "particle_channel_vibrance" => {
                    let adjust = g.curve("Adjustment Curve");
                    let has_mult = g.has("Vibrance RGB Multiplier");
                    let has_colour = g.has("Vibrance Color");
                    let mult = if has_mult { g.floats::<3>("Vibrance RGB Multiplier") } else { [1.0; 3] };
                    let base = if has_colour { g.floats::<3>("Vibrance Color") } else { [1.0; 3] };
                    look.recolour(|x| {
                        let k = adjust.as_ref().map_or(x, |c| c.at(x));
                        if has_colour && base != [0.0; 3] {
                            let v = vibrance(k, base);
                            if has_mult && mult != [0.0; 3] {
                                std::array::from_fn(|i| v[i] * mult[i])
                            } else {
                                std::array::from_fn(|i| v[i] * base[i])
                            }
                        } else {
                            mult.map(|t| t * k)
                        }
                    });
                }
                "scale" => look.size_life.extend(g.curve("Scale")),
                "scale_overlife" => {
                    look.size_range = if g.has("Scale") { g.range("Scale") } else { [1.0; 2] };
                    if let Some(curve) = g.curve("Over-Life Multiplier") {
                        look.size_life.push(curve);
                    }
                }
                "scalexyz" => look.size_xyz = Some(["Scale X", "Scale Y", "Scale Z"].map(|n| g.curve(n).unwrap_or_else(|| Curve::constant(1.0)))),
                // The middle of each axis's range: each particle's own pick within it is not kept.
                "scale_xyz" => {
                    for (k, name) in scaled.iter_mut().zip(["X Scale", "Y Scale", "Z Scale"]) {
                        *k *= if g.has(name) { mid(g.range(name)) } else { 1.0 };
                    }
                }
                // Its field's height, which colours it, is nought without the field modules, which leave the material out.
                "material_custommaterial" => {
                    let height = g.curve("Albedo Remap").map_or(0.0, |c| c.at(0.0));
                    let colour = if g.float("Material Type") != 0.0 { [0.0; 3] } else { g.floats::<3>("Albedo Color").map(|c| c * height) };
                    let mut remap = [0.0; 8];
                    remap[..3].copy_from_slice(&colour);
                    layers.push(Layer { shape: COLOUR, target: 0, op: 3, remap, ..Layer::plain() });
                }
                // Moved or stepped by animation data, placed by gameplay, or about the world's origin: none known here.
                "pxl_mask_sphere" if g.float("Read Animation") != 0.0 || g.uint("Gameplay Override") != 4 || !g.has("Object Reference") || g.uint("Operation on Channel") > 7 => {
                    look.skipped.push(g.name.clone())
                }
                "pxl_mask_sphere" => {
                    if let Some(target) = drawn(g.uint("Channel to Affect")) {
                        let at = g.floats::<3>("Mask Position Offset");
                        let dims = if g.has("Mask Dimensions") { g.floats::<3>("Mask Dimensions") } else { [1.0; 3] };
                        let radius = if g.has("Sphere Mask Radius") { g.float("Sphere Mask Radius") } else { 100.0 };
                        let ramp = if g.has("Sphere Mask Ramp") { g.float("Sphere Mask Ramp") } else { 1.0 };
                        layers.push(Layer {
                            shape: SPHERE,
                            target,
                            op: g.uint("Operation on Channel") as u8,
                            scalar: g.float("Operations Scalar"),
                            remap: sampled(g.curve("Sphere Mask Shape")),
                            muddle: muddled(g),
                            sphere: [at[0], at[1], at[2], radius, dims[0], dims[1], dims[2], ramp],
                            unbound: g.float("Mask Values") != 0.0,
                            ..Layer::plain()
                        });
                    }
                }
                "scale_xyz_overlife" => {
                    let axis = |scale: &str, life: &str| {
                        let r = if g.has(scale) { g.range(scale) } else { [1.0; 2] };
                        let mut c = g.curve(life).unwrap_or_else(|| Curve::constant(1.0));
                        c.keys.iter_mut().for_each(|k| k.value *= (r[0] + r[1]) * 0.5);
                        c
                    };
                    look.size_xyz = Some([axis("X Scale", "Over-Life Multiplier ( X )"), axis("Y Scale", "Over-Life Multiplier ( Y )"), axis("Z Scale", "Over-Life Multiplier ( Z )")]);
                }
                "offsetlocal" | "translate_local" => {
                    look.lift = ["Offset X", "Offset Y", "Offset Z"].map(|n| {
                        let r = g.range(n);
                        (r[0] + r[1]) * 0.5
                    });
                    if g.has("Rotate Z") {
                        look.roll = g.range("Rotate Z");
                    }
                }
                "rotate_local" => look.roll = g.range("Rotate Z"),
                "softalphaparticle" | "softalphaparticle_prelight" => {
                    let [centre, steepness] = g.floats::<2>("Distance Center & Steepness");
                    let gap = g.float("Distance");
                    look.soft_particle = (gap > 0.0).then_some([gap, centre, steepness]);
                }
                "chaintotrail" | "custom_chaintotrail" => look.chains = true,
                "shimmermulti" => shimmer *= g.float("- Shimmer Multi"),
                name if name.contains("shimmer") => shimmering = true,
                name if name.contains("distort") || name.contains("refract") => warps = true,
                name if name.starts_with("field_") => liquid = true,
                _ if forced => {}
                name if QUIET.contains(&name) => {}
                name => look.skipped.push(name.to_string()),
            }
        }
        if let Some(ring) = &mut look.ring {
            ring.life = vertex_alpha;
        }
        if scaled != [1.0; 3] {
            let xyz = look.size_xyz.get_or_insert_with(|| [Curve::constant(1.0), Curve::constant(1.0), Curve::constant(1.0)]);
            for (curve, k) in xyz.iter_mut().zip(scaled) {
                curve.keys.iter_mut().for_each(|key| key.value *= k);
            }
        }
        let bending = shimmering || layers.iter().any(|l: &Layer| l.texture.as_deref().is_some_and(bending_texture));
        look.bend = blur.map(Bend::Blur).or_else(|| bending.then_some(Bend::Shimmer(shimmer)));
        look.left_out = if shadow_only {
            Some(SHADOW_ONLY)
        } else if liquid {
            Some(LIQUID)
        } else if warps && look.bend.is_none() {
            Some(BENDS)
        } else {
            None
        };
        // The coordinates every texture is read at moved, so each layer's own tiling scales the move.
        if let Some(distort) = distort {
            layers.insert(0, distort);
        }
        for layer in layers.iter_mut().filter(|l| l.texture.is_some() && l.target != DISTORT) {
            layer.scroll = std::array::from_fn(|i| layer.scroll[i] + uv_scroll[i] * layer.tiling[i]);
            // Set up before any texture is read, the grid holds for each one that is not a flipbook of its own.
            if let Some(cells) = uv_cells.filter(|_| layer.frames == [1.0; 2]) {
                layer.frames = cells;
            }
        }
        let mut textures = 0;
        look.layers = layers
            .into_iter()
            .filter(|l| {
                textures += l.texture.is_some() as usize;
                l.texture.is_none() || textures <= MAX_TEXTURES
            })
            .take(MAX_LAYERS)
            .collect();
        look
    }

    /// Passes the colour built so far through `map`, which takes its brightness.
    fn recolour(&mut self, map: impl Fn(f32) -> [f32; 3]) {
        let base = self.ramp.unwrap_or_else(|| std::array::from_fn(|i| [i as f32 / (RAMP - 1) as f32; 3]));
        self.ramp = Some(base.map(|c| map(luminance(c).clamp(0.0, 1.0))));
    }

    /// The look of a material file; `None` when it cannot be read.
    pub fn read(path: &str, graphs: &mut Graphs, loader: &mut Loader<'_>) -> Option<Self> {
        let doc = read_json(path, loader)?;
        let mut look = Self::from_instances(&graphs.instances(&doc, loader));
        // A material whose modules give nothing to draw (a distortion only moves where others read) shows its colour texture.
        if look.layers.iter().all(|l| l.target == DISTORT) {
            if let Some(texture) = crate::ui::material_viewer::colour_texture(&doc) {
                if bending_texture(&texture) {
                    look.bend = Some(Bend::Shimmer(1.0));
                }
                look.layers.push(Layer { texture: Some(texture), srgb: true, target: BOTH, ..Layer::plain() });
            }
        }
        // Haze bends what is behind it, which the compiled shaders do not take yet.
        if super::graph::enabled() && look.left_out.is_none() && look.bend.is_none() {
            look.shader = super::graph::build(path, loader).map(super::graph::Shader);
        }
        Some(look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(name: &str, params: &str) -> Instance {
        Instance { name: name.to_string(), params: serde_json::from_str(params).unwrap(), blend: None, unlit: false }
    }

    #[test]
    fn a_grey_mask_coloured_through_a_ramp() {
        let look = Look::from_instances(&[
            instance("forceaddablend", "{}"),
            instance(
                "mask_texturestatic",
                r#"{"Texture": {"path": "Art/n.dds"}, "Channel to Affect": {"value": 1}, "Operation on Channel": {"value": 2}, "Texture Channel": {"value": 1},
                   "UV Tiling": {"value": [1.0, 1.0, 1.4, 1.4]}, "UV Scrolling": {"value": [0.0, 0.0, -0.9, -0.5]}, "UV Offset": {"value": [-10.0, 10.0, -10.0, 10.0]}}"#,
            ),
            instance("channeltochannel", r#"{"From Channel": {"value": 1}}"#),
            instance("channel_vibrance", r#"{"Vibrance Color": {"value": [1.0, 0.74, 0.5]}, "Vibrance RGB Multiplier": {"value": [10.0, 7.1, 5.0]}}"#),
            instance("softalphaparticle", "{}"),
            instance("warp_tunnel", "{}"),
        ]);
        assert_eq!(look.blend, Blend::Premultiplied);
        let layer = &look.layers[0];
        assert_eq!((layer.channel, layer.target, layer.op), (1, 1, 2));
        assert_eq!(layer.tiling, [1.0, 1.4]);
        assert_eq!(layer.scroll, [0.0, -0.7]);
        assert_eq!(layer.jitter, [10.0, 10.0]);
        assert!(look.ramp_from_alpha);
        let ramp = look.ramp.unwrap();
        assert!((ramp[RAMP - 1][0] - 10.0).abs() < 1e-3 && (ramp[RAMP - 1][2] - 5.0).abs() < 1e-3);
        assert_eq!(ramp[0], [0.0; 3]);
        assert_eq!(look.skipped, vec!["warp_tunnel".to_string()]);
    }

    #[test]
    fn a_smoke_whose_alpha_is_its_brightness_is_not_drawn_as_an_opaque_card() {
        for name in ["luminancealpha", "luminancealphasmoothstep", "luminancealphasmoothstep2"] {
            let look = Look::from_instances(&[instance(name, "{}")]);
            assert!(look.luminance_alpha, "{name}");
            assert!(look.skipped.is_empty(), "{name}: {:?}", look.skipped);
        }
    }

    #[test]
    fn lighting_darkening_variance_and_scrolling_come_from_their_modules() {
        let texture = r#"{"Texture": {"path": "Art/n.dds"}, "Channel to Affect": {"value": 1}, "UV Tiling": {"value": [2.0, 2.0, 1.0, 1.0]}}"#;
        let look = Look::from_instances(&[
            instance("mask_texturestatic", texture),
            instance("darkentex", r#"{"scale": {"value": 0.5}}"#),
            instance("darkentex_prelight", r#"{"scale": {"value": 0.01}}"#),
            instance("perparticle_albedomulti", r#"{"00. Min & Max Variance": {"value": [0.2, 0.8]}, "01. Variance Steepness": {"value": [0.5, 0.3]}}"#),
            instance("scroll_uvs", r#"{"00. Scrolling Speed": {"value": [0.25, -1.0]}, "Scroll Over:": {"value": false}}"#),
        ]);
        assert!(look.lit);
        assert_eq!(look.darken, [0.5, 0.01]);
        assert_eq!(look.vary, Some([0.2, 0.8, 0.5, 0.3]));
        // Moved before the layer reads them, the coordinates' scroll is tiled with the layer.
        assert_eq!(look.layers[0].scroll, [0.5, -1.0]);
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
        assert!(!Look::from_instances(&[instance("disablelighting", "{}")]).lit);
        let graph_unlit = Instance { unlit: true, ..instance("hdr", "{}") };
        assert!(!Look::from_instances(&[graph_unlit]).lit);
        let over_alpha = Look::from_instances(&[instance("scroll_uvs", r#"{"Scroll Over:": {"value": true}}"#)]);
        assert_eq!(over_alpha.skipped, vec!["scroll_uvs".to_string()]);
    }

    #[test]
    fn scale_modules_multiply_and_a_colour_texture_fills_both_channels() {
        let look = Look::from_instances(&[
            instance("basiccolour", r#"{"base_color_texture": {"path": "Art/fire_2X2.dds"}}"#),
            instance("scale", r#"{"Scale": {"points": [{"time": 0.0, "type": "Linear", "value": 0.0}, {"time": 1.0, "type": "Linear", "value": 5.4}]}}"#),
            instance("scale_overlife", r#"{"Scale": {"value": [2.0, 4.0]}, "Over-Life Multiplier": {"A": {"points": [{"time": 0.0, "type": "Linear", "value": 1.0}]}}}"#),
        ]);
        assert_eq!(look.layers[0].target, BOTH);
        assert!(look.layers[0].srgb);
        assert_eq!(look.size_life.len(), 2);
        assert_eq!(look.size_range, [2.0, 4.0]);
    }

    fn kinds(look: &Look) -> Vec<(u8, u8, u8)> {
        look.layers.iter().map(|l| (l.shape, l.target, l.op)).collect()
    }

    #[test]
    fn alpha_copied_from_the_colour_and_picked_per_particle_is_drawn_in_order() {
        let look = Look::from_instances(&[
            instance("dielectricspecgloss", r#"{"AlbedoTransparency_TEX": {"path": "Art/liquid_color.dds"}}"#),
            instance("channeltochannel", r#"{"To Channel": {"value": 1}, "Operation": {"value": 3}}"#),
            instance("channel_randomness", r#"{"Channel to Affect": {"value": 1}, "Operation on Channel": {"value": 2}, "Randomness Value": {"value": [1.0, 2.0]}}"#),
            instance("channel_randomness", r#"{"Channel to Affect": {"value": 4}, "Randomness Value": {"value": [0.5, 1.0]}}"#),
            instance("alpha_smoothstep", r#"{"00. Smoothstep": {"value": [0.5, 0.81]}}"#),
        ]);
        assert_eq!(kinds(&look), vec![(0, BOTH, 3), (FROM, 1, 3), (PICKED, 1, 2)]);
        assert_eq!(look.layers[2].remap[..2], [1.0, 2.0]);
        assert_eq!(look.alpha_step, Some([0.5, 0.81]));
        assert_eq!(look.skipped, vec!["channel_randomness".to_string()]);
    }

    #[test]
    fn a_copy_into_the_ramp_is_also_a_layer_when_read_back() {
        let look = Look::from_instances(&[
            instance("channeltochannel", r#"{"From Channel": {"value": 1}, "To Channel": {"value": 2}, "Operation": {"value": 3}}"#),
            instance("channeltochannel", r#"{"From Channel": {"value": 2}, "To Channel": {"value": 1}, "Operation": {"value": 2}}"#),
            instance("mask_uvs_static", r#"{"Channel to Affect": {"value": 2}, "Operation on Channel": {"value": 9}}"#),
            instance("mask_uvs_static", r#"{"Channel to Affect": {"value": 4}, "Operation on Channel": {"value": 2}}"#),
        ]);
        assert!(look.ramp_from_alpha);
        assert_eq!(kinds(&look), vec![(FROM + 1, 2, 3), (FROM + 2, 1, 2)]);
        assert_eq!(look.skipped, vec!["mask_uvs_static".to_string()]);
    }

    #[test]
    fn only_four_layers_carry_textures() {
        let mut instances: Vec<Instance> = (0..5).map(|_| instance("mask_texturestatic", r#"{"Texture": {"path": "Art/n.dds"}, "Channel to Affect": {"value": 1}}"#)).collect();
        instances.push(instance("channeltochannel", r#"{"To Channel": {"value": 1}}"#));
        let look = Look::from_instances(&instances);
        assert_eq!(look.layers.iter().filter(|l| l.texture.is_some()).count(), MAX_TEXTURES);
        assert_eq!(look.layers.last().map(|l| l.shape), Some(FROM));
    }

    #[test]
    fn a_graph_that_forces_a_blend_sets_it_or_leaves_the_material_out() {
        let forcing = |name: &str, mode: &str| Instance { name: name.to_string(), params: HashMap::new(), blend: Some(mode.to_string()), unlit: false };
        assert_eq!(Look::from_instances(&[forcing("forcepremulalphablend", "PremultipliedAlphaBlend")]).blend, Blend::Premultiplied);
        let blur = Look::from_instances(&[forcing("blur_centerobject", "Shimmer")]);
        assert_eq!((blur.left_out, blur.bend, blur.skipped.len()), (None, Some(Bend::Blur(100.0)), 0));
        let haze = Look::from_instances(&[forcing("shimmer", "Shimmer"), instance("shimmermulti", r#"{"- Shimmer Multi": {"value": 0.5}}"#)]);
        assert_eq!((haze.left_out, haze.bend), (None, Some(Bend::Shimmer(0.5))));
        assert_eq!(Look::from_instances(&[instance("subsurfacerefraction", "{}")]).left_out, Some(BENDS));
        assert_eq!(Look::from_instances(&[forcing("forcealphatestshadowonly", "ShadowOnlyAlphaTest")]).left_out, Some(SHADOW_ONLY));
        assert_eq!(Look::from_instances(&[instance("field_liquid_init", "{}")]).left_out, Some(LIQUID));
        assert_eq!(Look::from_instances(&[forcing("cutout", "DepthOverride")]).skipped, vec!["cutout".to_string()]);
    }

    #[test]
    fn a_fresnel_mask_reads_how_squarely_the_surface_faces_the_camera() {
        let look = Look::from_instances(&[instance(
            "mask_fresnelstatic",
            r#"{"Channel to Affect": {"value": 1}, "Operation on Channel": {"value": 2}, "Fresnel Ramp": {"value": 2.0}, "Mask Shape": {"A": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 1.0}]}}}"#,
        )]);
        let layer = &look.layers[0];
        assert_eq!((layer.shape, layer.target, layer.op), (FACING, 1, 2));
        assert!((layer.remap[7] - 1.0).abs() < 1e-4 && (layer.remap[3] - (3.0f32 / 7.0).powi(2)).abs() < 0.02, "{:?}", layer.remap);
    }

    #[test]
    fn lightning_picks_one_of_four_bolts_and_colours_it_by_its_alpha() {
        let look = Look::from_instances(&[instance(
            "lightning_main",
            r#"{"00. Lightning Texture ( 4x1 )": {"path": "Art/strike.dds"}, "01. Lightning Steepness & Vibrance Range": {"value": [0.75, 0.8]}, "02. Lightning Color": {"value": [0.04, 0.04, 0.27]}}"#,
        )]);
        assert_eq!((look.layers[0].frames, look.layers[0].target, look.alpha_step), ([4.0, 1.0], 1, Some([0.0, 0.75])));
        let ramp = look.ramp.expect("lightning colours itself");
        assert!(look.ramp_from_alpha && ramp[RAMP - 1][2] > 20.0 && ramp[RAMP - 1][2] > ramp[RAMP - 1][0] * 5.0, "{:?}", ramp[RAMP - 1]);
    }

    /// A flipbook plays once over life and holds its last cell, loops a number of times over life, or runs by the clock
    /// from where each particle's seed starts it.
    #[test]
    fn flipbooks_play_once_loop_or_run_by_the_clock() {
        let cells = |play: f32, f: f32, now: f32, seed: f32| flipbook_cell(play, 4.0, f, now, seed);
        assert_eq!([0.0, 0.3, 0.99, 1.0].map(|f| cells(0.0, f, 0.0, 0.0)), [0.0, 1.0, 3.0, 3.0]);
        assert_eq!([0.0, 0.3, 0.5, 0.8].map(|f| cells(2.0, f, 0.0, 0.0)), [0.0, 2.0, 0.0, 2.0]);
        assert_eq!([0.0, 0.25, 0.5, 1.0].map(|now| cells(-1.0, 0.0, now, 0.0)), [0.0, 1.0, 2.0, 0.0]);
        assert_eq!(cells(-1.0, 0.0, 0.0, 0.5), 2.0, "the seed starts each particle elsewhere");
        assert_eq!(cells(-1.0, 0.0, 0.0, 0.0), cells(-1.0, 0.9, 0.0, 0.0), "by the clock the particle's age does not count");
    }

    /// The flipbook samplers the game plays by age or loops read their sheet as one, a cell at a time.
    #[test]
    fn looping_and_pbr_flipbooks_play_their_cells() {
        let pbr = Look::from_instances(&[instance("basic_flipbookpbr", r#"{"00. Flipbook Albedo": {"path": "Art/a.dds"}, "04. Number of Frames X & Y": {"value": [8.0, 4.0]}}"#)]);
        assert_eq!((pbr.flipbook, pbr.flipbook_play, pbr.layers[0].frames, pbr.layers[0].target), (Some([8.0, 4.0]), 0.0, [8.0, 4.0], 0));
        let looping = Look::from_instances(&[instance("basic_flipbookloop", r#"{"00. Looping Flipbook Texture": {"path": "Art/a.dds"}, "01. Number of Frames X & Y": {"value": [4.0, 4.0]}, "02. Animation Speed & Curve": {"value": [3.0, 1.0]}}"#)]);
        assert_eq!((looping.flipbook, looping.flipbook_play), (Some([4.0, 4.0]), 3.0));
        let fixed = Look::from_instances(&[instance("basic_flipbookloop", r#"{"00. Looping Flipbook Texture": {"path": "Art/a.dds"}, "01. Number of Frames X & Y": {"value": [4.0, 4.0]}, "- Fixed Animation": {"value": true}, "- Fixed Animation Speed": {"value": 0.5}}"#)]);
        assert_eq!(fixed.flipbook_play, -0.5, "a fixed animation runs by the clock");
        let alpha = Look::from_instances(&[instance("basic_flipbooklooppbr", r#"{"00. Looping Flipbook Albedo": {"path": "Art/a.dds"}, "04. Number of Frames X & Y": {"value": [4.0, 4.0]}, "00. Use_FlipbookAlbedoAlpha": {"value": true}}"#)]);
        assert_eq!(alpha.layers[0].target, BOTH);
        let random = Look::from_instances(&[instance("basic_flipbookloop", r#"{"00. Looping Flipbook Texture": {"path": "Art/a.dds"}, "01. Number of Frames X & Y": {"value": [4.0, 4.0]}, "- Random Frame per Particle": {"value": true}}"#)]);
        assert_eq!((random.flipbook, random.layers[0].frames), (None, [4.0, 4.0]), "each particle picks its own cell");
    }

    /// Flipbooks each particle picks one cell of, and a UV grid that cuts every texture the material reads.
    #[test]
    fn a_picked_cell_and_a_uv_grid_read_one_cell_of_the_sheet() {
        let picked = Look::from_instances(&[instance("flipbookrandompick_dielectricspecglossbn", r#"{"AlbedoTransparency_TEX": {"path": "Art/rocks.dds"}, "Flipbook_Size(XY)": {"value": 3.0}}"#)]);
        assert_eq!((picked.flipbook, picked.layers[0].frames, picked.layers[0].target), (None, [3.0, 3.0], BOTH));
        let basic = Look::from_instances(&[instance("flipbookrandompick_basic", r#"{"base_color_texture": {"path": "Art/leaf.dds"}}"#)]);
        assert_eq!(basic.layers[0].frames, [2.0, 2.0], "the graph's own size, two a side");
        let grid = Look::from_instances(&[
            instance("uv_flipbook", r#"{"Flipbook Size": {"value": [4.0, 2.0]}}"#),
            instance("trail_sampler", r#"{"00. Mask Texture ( GRAYSCALE )": {"path": "Art/b.dds"}}"#),
            instance("basic_flipbook", r#"{"00. Flipbook Texture": {"path": "Art/c.dds"}, "01. Number of Frames X & Y": {"value": [8.0, 8.0]}}"#),
        ]);
        let framed: Vec<_> = grid.layers.iter().filter(|l| l.texture.is_some()).map(|l| (l.texture.clone().unwrap(), l.frames)).collect();
        assert_eq!(framed, vec![("Art/b.dds".to_string(), [4.0, 2.0]), ("Art/c.dds".to_string(), [8.0, 8.0])]);
        assert!(!grid.skipped.contains(&"uv_flipbook".to_string()));
    }

    /// A fragment's further uniforms (a sampled flipbook's size, the old flipbook's speed) are read by `name#1`, `name#2`,
    /// from the material where it sets them and from the graph where it does not.
    #[test]
    fn a_fragments_later_uniforms_are_read_by_their_place() {
        let graph = br#"{"nodes": [{"type": "SampleFlipbook", "index": 0, "custom_parameter": "Flipbook_tex", "parameters": [{"srgb": true}, {}, {"value": [4.0, 0.99]}]}], "links": []}"#.to_vec();
        let mut loader = |p: &str| (p == "Metadata/G/FlipbookFromAlpha.fxgraph").then(|| graph.clone());
        let material: Value = serde_json::from_str(r#"{"graphinstances": [{"parent": "Metadata/G/FlipbookFromAlpha.fxgraph", "custom_parameters": [{"name": "Flipbook_tex", "parameters": [{"path": "Art/static_7x7.dds", "srgb": true}, {}, {"value": [7.0, 7.0]}]}]}]}"#).unwrap();
        let unset: Value = serde_json::from_str(r#"{"graphinstances": [{"parent": "Metadata/G/FlipbookFromAlpha.fxgraph", "custom_parameters": [{"name": "Flipbook_tex", "parameters": [{"path": "Art/static.dds"}]}]}]}"#).unwrap();
        let mut graphs = Graphs::default();
        let set = graphs.instances(&material, &mut loader);
        assert_eq!((set[0].texture("Flipbook_tex").as_deref(), set[0].floats::<2>("Flipbook_tex#2")), (Some("Art/static_7x7.dds"), [7.0, 7.0]));
        let look = Look::from_instances(&set);
        assert_eq!((look.flipbook, look.layers[0].frames, look.layers[0].target), (Some([7.0, 7.0]), [7.0, 7.0], BOTH));
        let from_graph = graphs.instances(&unset, &mut loader);
        assert_eq!(from_graph[0].floats::<2>("Flipbook_tex#2"), [4.0, 0.99]);
        assert_eq!(Look::from_instances(&from_graph).flipbook, Some([4.0, 1.0]));
    }

    /// MuddleTexFlipbook moves where every texture is read, so it comes first, read across one strip a cell, its move held
    /// to a cell's width; one the graph leaves at no intensity moves nothing and is left out.
    #[test]
    fn a_muddle_flipbook_moves_where_the_textures_are_read() {
        let graph = br#"{"nodes": [{"type": "MuddleTexFlipbook", "index": 0, "custom_parameter": "params", "parameters": [{"srgb": true}, {}, {}, {}, {"value": 0.31}, {}]}], "links": []}"#.to_vec();
        let mut loader = |p: &str| (p == "Metadata/G/MuddleTexFlipbook.fxgraph").then(|| graph.clone());
        let read = |params: &str, loader: &mut dyn FnMut(&str) -> Option<Vec<u8>>| {
            let material: Value = serde_json::from_str(&format!(r#"{{"graphinstances": [
                {{"parent": "Metadata/G/BasicColour.fxgraph", "custom_parameters": [{{"name": "base_color_texture", "parameters": [{{"path": "Art/smoke_02_grain.dds"}}]}}]}},
                {{"parent": "Metadata/G/MuddleTexFlipbook.fxgraph", "custom_parameters": [{{"name": "params", "parameters": {params}}}]}}]}}"#)).unwrap();
            Look::from_instances(&Graphs::default().instances(&material, loader))
        };
        let look = read(r#"[{"path": "Art/muddle_double.dds"}, {}, {"value": 0.582}, {"value": [0.19, 0.33]}, {"value": 0.5}, {"value": 2}]"#, &mut loader);
        let first = &look.layers[0];
        assert_eq!((first.texture.as_deref(), first.target, first.frames, first.tiling, first.scroll), (Some("Art/muddle_double.dds"), DISTORT, [2.0, 1.0], [0.582; 2], [0.19, 0.33]));
        assert!((first.scalar - 0.25).abs() < 1e-6, "half the intensity for two cells: {}", first.scalar);
        assert_eq!(look.layers[1].texture.as_deref(), Some("Art/smoke_02_grain.dds"));
        assert!(!look.skipped.contains(&"muddletexflipbook".to_string()));
        // Left at the graph's own: four cells, a frequency of one, no scroll, its intensity.
        let plain = read(r#"[{"path": "Art/muddle.dds"}]"#, &mut loader);
        assert_eq!((plain.layers[0].frames, plain.layers[0].tiling, plain.layers[0].scroll), ([4.0, 1.0], [1.0; 2], [0.0; 2]));
        assert!((plain.layers[0].scalar - 0.31 / 4.0).abs() < 1e-6);
        let still = read(r#"[{"path": "Art/muddle.dds"}, {}, {}, {}, {"value": 0.0}]"#, &mut loader);
        assert!(still.layers.iter().all(|l| l.target != DISTORT), "no intensity, no move");
    }

    /// UTILITY_MuddleTexture makes a noise in place, read anywhere on its tile for each particle; the masks after it that read
    /// it (`Muddle Data` 1) keep how far it moves them, and one over world coordinates is left out.
    #[test]
    fn a_muddle_texture_moves_the_masks_that_read_it() {
        let look = Look::from_instances(&[
            instance("utility_muddletexture", r#"{"Texture": {"path": "Art/noise.dds"}, "UV Tiling": {"value": [2.0, 4.0, 3.0, 3.0]}, "UV Scrolling": {"value": [0.1, 0.1, 0.0, 0.2]}, "Texture Remap": {"A": {"points": [{"time": 0.0, "value": 1.0}, {"time": 1.0, "value": 0.0}]}}}"#),
            instance("mask_texturestatic", r#"{"Texture": {"path": "Art/mask.dds"}, "Channel to Affect": {"value": 1}, "Muddle Data": {"value": 1}, "Muddle Intensity": {"value": [0.2, 0.4]}}"#),
            instance("mask_uvs_static", r#"{"Channel to Affect": {"value": 1}, "Operation on Channel": {"value": 2}, "Muddle Data": {"value": 1}, "Muddle Intensity": {"value": [0.5, 0.5]}, "Muddle Edges Preservation": {"value": [0.25, 0.5]}}"#),
            instance("mask_texturestatic", r#"{"Texture": {"path": "Art/plain.dds"}, "Channel to Affect": {"value": 1}, "Muddle Intensity": {"value": [0.9, 0.9]}}"#),
        ]);
        let noise = &look.layers[0];
        assert_eq!((noise.texture.as_deref(), noise.shape, noise.target, noise.channel), (Some("Art/noise.dds"), MUDDLE, DISTORT, 1));
        assert_eq!((noise.tiling, noise.scroll, noise.offset, noise.jitter), ([3.0, 3.0], [0.1, 0.1], [0.5; 2], [0.5; 2]));
        assert!((noise.remap[0] - 1.0).abs() < 1e-6 && noise.remap[7].abs() < 1e-6, "its remap runs one to nought: {:?}", noise.remap);
        let moves: Vec<[f32; 3]> = look.layers[1..].iter().map(|l| l.muddle).collect();
        assert!((moves[0][0] - 0.3).abs() < 1e-6 && moves[0][1..] == [0.0, 0.0], "{moves:?}");
        assert_eq!(moves[1], [0.5, 0.25, 0.5]);
        assert_eq!(moves[2], [0.0; 3], "not read without Muddle Data");
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
        let world = Look::from_instances(&[instance("utility_muddletexture", r#"{"Texture": {"path": "Art/noise.dds"}, "UV Type": {"value": 2}}"#)]);
        assert_eq!((world.layers.len(), world.skipped.clone()), (0, vec!["utility_muddletexture".to_string()]));
    }

    /// UV_CTRLs scales the coordinates about the pivot, which Maya gives with v upward, and then moves them; two in a row
    /// make one.
    #[test]
    fn uv_controls_scale_about_their_pivot_then_move() {
        let at = |t: [f32; 4], uv: [f32; 2]| [uv[0] * t[0] + t[2], uv[1] * t[1] + t[3]];
        let look = Look::from_instances(&[instance("uv_ctrls", r#"{"00. Scale & Move UV": {"value": [-0.75, -0.5, -0.5, 0.0]}}"#)]);
        // A quarter as wide and half as tall about the corner where v is one, then half a texture to the left.
        assert_eq!(at(look.uv_ctrl, [1.0, 0.0]), [-0.25, 0.5]);
        assert_eq!(at(look.uv_ctrl, [0.0, 1.0]), [-0.5, 1.0]);
        let twice = Look::from_instances(&[
            instance("uv_ctrls", r#"{"00. Scale & Move UV": {"value": [1.0, 0.0, 0.0, 0.0]}, "- Pivot Fix": {"value": [0.5, 0.5]}}"#),
            instance("uv_ctrls", r#"{"00. Scale & Move UV": {"value": [0.0, 0.0, 0.25, 0.0]}}"#),
        ]);
        assert_eq!(at(twice.uv_ctrl, [0.0, 0.0]), [-0.25, 0.0]);
        assert_eq!(at(twice.uv_ctrl, [1.0, 1.0]), [1.75, 1.0]);
        assert!(twice.skipped.is_empty(), "{:?}", twice.skipped);
        // A coordinate mask is made from the model's own coordinates unless it asks for these.
        let masks = Look::from_instances(&[
            instance("mask_uvs_static", r#"{"Channel to Affect": {"value": 1}}"#),
            instance("mask_uvs_static", r#"{"Channel to Affect": {"value": 1}, "UV Selection": {"value": 2}}"#),
        ]);
        assert_eq!(masks.layers.iter().map(|l| l.pixel_uvs).collect::<Vec<_>>(), vec![false, true]);
        assert_eq!(Look::from_instances(&[]).uv_ctrl, [1.0, 1.0, 0.0, 0.0]);
    }

    /// FX_Ring_CTRLs keeps both edges' settings, and takes its vertex alpha over life from LifetimeData_to_VertexColor
    /// when that writes the alpha, wherever in the list it comes.
    #[test]
    fn a_ring_takes_its_edges_and_the_vertex_alpha_over_life() {
        let ring = |life: &str| {
            Look::from_instances(&[
                instance("lifetimedata_to_vertexcolor", life),
                instance("fx_ring_ctrls", r#"{"- Radius by Alpha": {"value": true}, "00. Radius": {"value": -1.0}, "01. Alpha Power": {"value": 2.0}, "02. Alpha CTRLs": {"value": [0.0, 1.0, -1.0, 0.0]}, "03. Outer Radius": {"value": 0.5}, "04. Outer Radius Alpha Power": {"value": 1.0}, "05. Outer Radius Alpha CTRLs": {"value": [0.0, 1.0, 0.0, 1.0]}}"#),
            ])
        };
        let look = ring(r#"{"Channel": {"value": 3}, "Lifetime Control": {"A": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 1.0}]}}}"#);
        let r = look.ring.expect("a ring");
        assert_eq!(r.inner, RingEdge { radius: -1.0, by_alpha: true, power: 2.0, ctrls: [0.0, 1.0, -1.0, 0.0] });
        assert_eq!(r.outer, RingEdge { radius: 0.5, by_alpha: false, power: 1.0, ctrls: [0.0, 1.0, 0.0, 1.0] });
        let life = r.life.expect("the curve");
        assert!(life[0].abs() < 1e-6 && (life[7] - 1.0).abs() < 1e-6, "{life:?}");
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
        // Written to red, the alpha stays the particle's own.
        assert_eq!(ring(r#"{"Channel": {"value": 0}}"#).ring.unwrap().life, None);
    }

    /// A texture mask or muddle set to read around the middle keeps that, and how far it collapses toward it.
    #[test]
    fn a_mask_read_around_the_middle() {
        let look = Look::from_instances(&[
            instance("utility_muddletexture", r#"{"Texture": {"path": "Art/noise.dds"}, "UV Axis": {"value": true}}"#),
            instance("mask_texturestatic", r#"{"Texture": {"path": "Art/mask.dds"}, "Channel to Affect": {"value": 1}, "UV Axis": {"value": true}, "UV Collapse": {"value": [-0.5, -1.5]}}"#),
            instance("mask_texturestatic", r#"{"Texture": {"path": "Art/flat.dds"}, "Channel to Affect": {"value": 1}}"#),
        ]);
        assert_eq!(look.layers.iter().map(|l| (l.radial, l.collapse)).collect::<Vec<_>>(), vec![(true, 0.0), (true, -1.0), (false, 0.0)]);
    }

    /// LifetimeData_ToChannel lays its curve over the particle's life on a channel; over another time it is skipped, and
    /// onto a channel this view does not draw it changes nothing.
    #[test]
    fn a_lifetime_curve_onto_a_channel() {
        let curve = r#""Lifetime Control Curve": {"A": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 1.0}]}}"#;
        let look = Look::from_instances(&[
            instance("lifetimedata_tochannel", &format!(r#"{{"Channel to Affect": {{"value": 1}}, "Operation on Channel": {{"value": 6}}, "Operations Scalar": {{"value": 0.3}}, {curve}}}"#)),
            instance("lifetimedata_tochannel", &format!(r#"{{"Channel to Affect": {{"value": 4}}, {curve}}}"#)),
            instance("lifetimedata_tochannel", &format!(r#"{{"Channel to Affect": {{"value": 2}}, "Lifetime Type": {{"value": 5}}, {curve}}}"#)),
        ]);
        assert_eq!(look.layers.len(), 1);
        let layer = &look.layers[0];
        assert_eq!((layer.shape, layer.target, layer.op, layer.scalar), (LIFE, 1, 6, 0.3));
        assert!(layer.remap[0].abs() < 1e-6 && (layer.remap[7] - 1.0).abs() < 1e-6, "{:?}", layer.remap);
        assert_eq!(look.skipped, vec!["lifetimedata_tochannel".to_string()]);
    }

    /// A copy from the ambient occlusion reads the game's 1 through its curve while nothing has written it; after a module
    /// that does, it is skipped. A copy into a channel this view does not draw changes nothing.
    #[test]
    fn a_copy_from_the_occlusion_no_module_wrote() {
        let copy = || instance("channeltochannel", r#"{"From Channel": {"value": 5}, "To Channel": {"value": 2}, "Operation": {"value": 2}, "Adjustment Curve": {"A": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 0.4}]}}}"#);
        let look = Look::from_instances(&[copy(), instance("channeltochannel", r#"{"From Channel": {"value": 1}, "To Channel": {"value": 4}}"#)]);
        assert_eq!(look.layers.len(), 1);
        let layer = &look.layers[0];
        assert_eq!((layer.shape, layer.target, layer.op), (PICKED, 2, 2));
        assert!((layer.remap[0] - 0.4).abs() < 1e-6 && (layer.remap[1] - 0.4).abs() < 1e-6);
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
        let written = Look::from_instances(&[instance("pbr_normalaogloss", "{}"), copy()]);
        assert!(written.skipped.contains(&"channeltochannel".to_string()), "{:?}", written.skipped);
        let copied_in = Look::from_instances(&[instance("channeltochannel", r#"{"From Channel": {"value": 1}, "To Channel": {"value": 5}}"#), copy()]);
        assert_eq!(copied_in.skipped, vec!["channeltochannel".to_string()]);
    }

    /// Scale_XYZ multiplies each axis by the middle of its range, over a scale the other modules make over life.
    #[test]
    fn a_scale_on_each_axis() {
        let look = Look::from_instances(&[
            instance("scale_xyz", r#"{"X Scale": {"value": [1.0, 3.0]}, "Z Scale": {"value": [0.5, 0.5]}}"#),
            instance("scale_xyz_overlife", r#"{"Over-Life Multiplier ( Y )": {"A": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 4.0}]}}}"#),
        ]);
        let xyz = look.size_xyz.expect("each axis");
        assert_eq!([xyz[0].at(0.5), xyz[1].at(0.5), xyz[2].at(0.5)], [2.0, 2.0, 0.5]);
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
    }

    /// MATERIAL_CustomMaterial without its field colours albedo from a height of nought; a metallic one leaves it black.
    #[test]
    fn a_custom_material_without_its_field() {
        let look = Look::from_instances(&[instance("material_custommaterial", r#"{"Albedo Color": {"value": [1.0, 0.5, 0.25]}, "Albedo Remap": {"A": {"points": [{"time": 0.0, "value": 0.8}, {"time": 1.0, "value": 0.0}]}}}"#)]);
        let layer = &look.layers[0];
        assert_eq!((layer.shape, layer.target, layer.op), (COLOUR, 0, 3));
        assert_eq!(layer.remap[..3], [0.8, 0.4, 0.2]);
        let metal = Look::from_instances(&[instance("material_custommaterial", r#"{"Albedo Color": {"value": [1.0, 1.0, 1.0]}, "Material Type": {"value": true}}"#)]);
        assert_eq!(metal.layers[0].remap[..3], [0.0; 3]);
    }

    /// The subsurface starts black and is copied, scaled and read back like the drawn channels; a colour look-up on the
    /// glow recolours the glow alone from its red.
    #[test]
    fn a_subsurface_copied_into_the_glow_and_coloured_there() {
        let look = Look::from_instances(&[
            instance("channeltochannel", r#"{"From Channel": {"value": 1}, "To Channel": {"value": 3}, "Operation": {"value": 3}}"#),
            instance("sssmult", r#"{"SSS_MultRGB": {"value": [1.0, 0.0, 0.0]}, "SSS_MultA": {"value": 0.5}}"#),
            instance("channeltochannel", r#"{"From Channel": {"value": 3}, "To Channel": {"value": 2}, "Operation": {"value": 3}}"#),
            instance("channel_lookupcolor", r#"{"Channel Selection": {"value": 2}, "Color Look Up RGB": {"R": {"points": [{"time": 0.0, "value": 0.0}, {"time": 1.0, "value": 4.0}]}, "G": {"points": [{"time": 0.0, "value": 0.0}]}, "B": {"points": [{"time": 0.0, "value": 0.0}]}}}"#),
        ]);
        assert_eq!(look.layers.iter().map(|l| (l.shape, l.target, l.op)).collect::<Vec<_>>(), vec![(FROM + 1, SUBSURFACE, 3), (COLOUR, SUBSURFACE, 2), (FROM_SUBSURFACE, 2, 3)]);
        assert_eq!(look.layers[1].remap[..3], [0.5, 0.0, 0.0]);
        let ramp = look.ramp.unwrap();
        assert!(look.ramp_from_glow && !look.ramp_from_alpha && (ramp[RAMP - 1][0] - 4.0).abs() < 1e-3 && ramp[RAMP - 1][1] == 0.0, "{:?}", ramp[RAMP - 1]);
        assert!(look.skipped.is_empty(), "{:?}", look.skipped);
        let specular = Look::from_instances(&[instance("channel_lookupcolor", r#"{"Channel Selection": {"value": 4}, "Color Look Up RGB": {"R": {"points": [{"time": 0.0, "value": 1.0}]}}}"#)]);
        assert!(specular.ramp.is_none() && specular.skipped == ["channel_lookupcolor"]);
    }

    /// AddMask multiplies the alpha by the last channel it switches on, read by the card's own coordinates; the step
    /// before lighting is the plain step.
    #[test]
    fn a_mask_texture_into_the_alpha_and_a_step_before_lighting() {
        let look = Look::from_instances(&[
            instance("addmask", r#"{"Mask_tex": {"path": "Art/splash.dds"}, "Use_G_channel": {"value": 1.0}, "Use_A_channel": {"value": 1.0}}"#),
            instance("addmask", r#"{"Mask_tex": {"path": "Art/splash.dds"}, "Use_R_channel": {"value": 0.5}}"#),
            instance("alpha_smoothstep_prelight", r#"{"Center_value": {}, "Steepness_value": {"value": 0.5}}"#),
        ]);
        let layer = &look.layers[0];
        assert_eq!((layer.texture.as_deref(), layer.channel, layer.target, layer.op, layer.pixel_uvs), (Some("Art/splash.dds"), 4, 1, 2, false));
        assert_eq!(look.layers.len(), 1);
        assert_eq!(look.skipped, ["addmask"]);
        assert_eq!(look.alpha_step, Some([0.0, 0.5]));
    }

    /// PXL_Mask_Sphere in the model's own space keeps its centre, radius, axes and ramp; one stepped by animation, placed by
    /// gameplay or about the world's origin is skipped.
    #[test]
    fn a_sphere_about_a_point_of_the_model() {
        let local = r#""Object Reference": {}, "Gameplay Override": {"value": 4}, "Channel to Affect": {"value": 1}, "Operation on Channel": {"value": 2}, "Mask Position Offset": {"value": [0.0, 0.0, -50.0]}, "Sphere Mask Radius": {"value": 80.0}, "Mask Dimensions": {"value": [1.0, 1.0, 2.0]}, "Sphere Mask Ramp": {"value": 2.0}"#;
        let look = Look::from_instances(&[instance("pxl_mask_sphere", &format!("{{{local}}}"))]);
        let layer = &look.layers[0];
        assert_eq!((layer.shape, layer.target, layer.op), (SPHERE, 1, 2));
        assert_eq!(layer.sphere, [0.0, 0.0, -50.0, 80.0, 1.0, 1.0, 2.0, 2.0]);
        for other in [format!(r#"{{{local}, "Read Animation": {{"value": true}}}}"#), format!("{{{}}}", local.replace(r#""Gameplay Override": {"value": 4}"#, r#""Gameplay Override": {"value": 1}"#)), r#"{"Channel to Affect": {"value": 1}}"#.to_string()] {
            let skipped = Look::from_instances(&[instance("pxl_mask_sphere", &other)]);
            assert_eq!((skipped.layers.len(), skipped.skipped.clone()), (0, vec!["pxl_mask_sphere".to_string()]), "{other}");
        }
    }

    /// The old flipbook cuts every texture into a strip across, stepped by the clock at its speed in cells a second.
    #[test]
    fn the_old_flipbook_steps_a_strip_by_the_clock() {
        let old = Look::from_instances(&[
            instance("flipbookold", r#"{"flipbook_params": {}, "flipbook_params#1": {"value": 8.0}}"#),
            instance("trail_sampler", r#"{"00. Mask Texture ( GRAYSCALE )": {"path": "Art/bolts.dds"}}"#),
        ]);
        assert_eq!((old.flipbook, old.flipbook_play, old.layers[0].frames), (Some([4.0, 1.0]), -2.0, [4.0, 1.0]));
        assert_eq!(flipbook_cell(old.flipbook_play, 4.0, 0.0, 0.125, 0.0), 1.0, "eight cells a second: the second cell an eighth in");
        assert!(old.skipped.is_empty(), "{:?}", old.skipped);
        // The smoke and trunk versions read as their families do.
        let smoke = Look::from_instances(&[instance("basic_flipbooksmoke", r#"{"00. Flipbook Albedo": {"path": "Art/smoke.dds"}, "03. Number of Frames X & Y": {"value": [6.0, 6.0]}}"#)]);
        assert_eq!((smoke.flipbook, smoke.flipbook_play), (Some([6.0, 6.0]), 0.0));
        let trunk = Look::from_instances(&[instance("basic_flipbooklooppbr_trunk", r#"{"00. Looping Flipbook Albedo": {"path": "Art/swarm.dds"}, "04. Number of Frames X & Y": {"value": [4.0, 4.0]}, "05. Animation Speed & Curve": {"value": [2.0, 1.0]}}"#)]);
        assert_eq!((trunk.flipbook, trunk.flipbook_play), (Some([4.0, 4.0]), 2.0));
    }

    /// A baked flame: cover times density for alpha, the cover through the hue for colour, once over life or by the clock.
    #[test]
    fn a_fire_simulation_glows_through_its_hue() {
        let fire = Look::from_instances(&[instance("sim_fire_texinit", r#"{"02.MVDensity_Tex": {"path": "Art/flame_8X8.dds"}, "01.FlipbookSize(X,Y)": {"value": 8.0}, "03.Hue": {"value": [1.0, 0.35, 0.1]}}"#)]);
        assert_eq!((fire.flipbook, fire.flipbook_play), (Some([8.0, 8.0]), 0.0));
        assert_eq!(fire.layers.iter().map(|l| (l.channel, l.target, l.op)).collect::<Vec<_>>(), vec![(4, 1, 3), (3, 1, 2)]);
        let ramp = fire.ramp.unwrap();
        assert!(fire.ramp_from_alpha && ramp[0] == [0.0; 3] && ramp[RAMP - 1][0] > 0.99 && ramp[RAMP / 2][0] > ramp[RAMP / 2][2], "{:?}", ramp);
        let looping = Look::from_instances(&[instance("sim_fire_loop_texinit", r#"{"02.MVDensity_Tex": {"path": "Art/flame.dds"}, "Time Multi": {"value": 2.0}}"#)]);
        assert_eq!(looping.flipbook_play, -2.0);
    }

    /// A baked smoke simulation is a square flipbook played once over life: its density is the colour, tinted by the
    /// light it lets through, and its last channel the alpha; never the whole sheet at once.
    #[test]
    fn a_smoke_simulation_plays_its_square_flipbook() {
        let smoke = Look::from_instances(&[instance("sim_smoke", r#"{"- SIMULATION TEXTURE": {"path": "Art/smoke_6X6.dds"}, "00. Number of Frames": {"value": 6.0}, "04. SSS Color ( Main Color )": {"value": [0.5, 0.6, 1.0]}}"#)]);
        assert_eq!(smoke.flipbook, Some([6.0, 6.0]));
        assert_eq!(smoke.layers.iter().map(|l| (l.texture.as_deref(), l.channel, l.target, l.frames)).collect::<Vec<_>>(), vec![(Some("Art/smoke_6X6.dds"), 3, 0, [6.0, 6.0]), (Some("Art/smoke_6X6.dds"), 4, 1, [6.0, 6.0])]);
        assert_eq!(smoke.tint, [0.5, 0.6, 1.0]);
        assert!(smoke.skipped.is_empty(), "{:?}", smoke.skipped);
        // The graph's own default is four frames a side; the second version names its size and colour otherwise.
        let plain = Look::from_instances(&[instance("sim_smoke", r#"{"- SIMULATION TEXTURE": {"path": "Art/smoke.dds"}}"#)]);
        assert_eq!(plain.flipbook, Some([4.0, 4.0]));
        let second = Look::from_instances(&[instance("sim_smoke2", r#"{"02.NormalDensity_Tex": {"path": "Art/smoke2.dds"}, "00.FlipbookSize(X,Y)": {"value": 8.0}}"#)]);
        assert_eq!((second.flipbook, second.layers.len()), (Some([8.0, 8.0]), 2));
    }

    #[test]
    fn a_basic_flipbook_plays_over_life_unless_each_particle_picks_a_frame() {
        let book = |random: bool| Look::from_instances(&[instance("basic_flipbook", &format!(r#"{{"00. Flipbook Texture": {{"path": "Art/tuft.dds"}}, "01. Number of Frames X & Y": {{"value": [4.0, 4.0]}}, "- Random Frame per Particle": {{"value": {random}}}}}"#))]);
        assert_eq!((book(false).flipbook, book(false).layers[0].frames, book(false).layers[0].target), (Some([4.0, 4.0]), [4.0, 4.0], 0));
        assert_eq!(book(true).flipbook, None);
    }

    #[test]
    fn asymmetric_uv_offset_splits_into_midpoint_offset_and_half_jitter() {
        let look = Look::from_instances(&[instance(
            "mask_texturestatic",
            r#"{"Texture": {"path": "Art/n.dds"}, "Channel to Affect": {"value": 1}, "UV Offset": {"value": [0.2, 0.6, -0.4, 0.0]}}"#,
        )]);
        let layer = &look.layers[0];
        assert!((layer.offset[0] - 0.4).abs() < 1e-5 && (layer.offset[1] - -0.2).abs() < 1e-5, "{:?}", layer.offset);
        assert!((layer.jitter[0] - 0.2).abs() < 1e-5 && (layer.jitter[1] - 0.2).abs() < 1e-5, "{:?}", layer.jitter);
    }

    #[test]
    fn soft_particles_fade_over_their_distance_through_a_smoothstep() {
        let soft = |name: &str, params: &str| Look::from_instances(&[instance(name, params)]).soft_particle;
        assert_eq!(soft("softalphaparticle", r#"{"Distance": {"value": 40.0}, "Distance Center & Steepness": {"value": [2.0, 0.1]}}"#), Some([40.0, 2.0, 0.1]));
        assert_eq!(soft("softalphaparticle_prelight", r#"{"Distance": {"value": 20.0}, "Distance Center & Steepness": {}}"#), Some([20.0, 0.0, 0.0]));
        assert_eq!(soft("softalphaparticle", r#"{"Distance": {}}"#), None);
    }

    #[test]
    fn smooth_step_matches_the_game_node_with_its_centre_past_one() {
        assert!((smooth_step(0.3, 0.5, 0.0) - 0.3).abs() < 1e-5, "no steepness is a straight line");
        let power = 2.0 / 0.9 - 1.0;
        assert!((smooth_step(0.5, 2.0, 0.1) - 2.0 * 0.25_f32.powf(power)).abs() < 1e-5);
        assert_eq!(smooth_step(3.0, 2.0, 0.1), 1.0);
    }
}

#[cfg(test)]
mod survey {
    use super::*;

    /// `cargo test --release effect_materials_real_data -- --ignored --nocapture`: what the effect materials use that this view skips.
    #[test]
    #[ignore]
    fn effect_materials_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut paths: Vec<String> = index.files.values().map(|f| f.path.clone()).filter(|p| p.ends_with(".mat") && p.to_ascii_lowercase().contains("effects")).collect();
        paths.sort();
        println!("reading {} materials", paths.len());
        // All at once, a bundle each, then the graphs one by one as they come up.
        let read: HashMap<String, Vec<u8>> = paths.iter().cloned().zip(crate::bundles::extract::extract_many(&paths, &index, reader.as_ref(), steam.as_ref())).filter_map(|(p, b)| Some((p.to_ascii_lowercase(), b?))).collect();
        let mut loader = |p: &str| {
            read.get(&p.to_ascii_lowercase()).cloned().or_else(|| crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref())))
        };
        let mut graphs = Graphs { defaults: HashMap::new() };
        let (mut skipped, mut left, mut bends, mut chains, mut done, mut lit, mut darkened) = (HashMap::<String, usize>::new(), HashMap::<&str, usize>::new(), 0, 0, 0, 0, 0);
        let mut modules = HashMap::<String, usize>::new();
        let find: Vec<String> = std::env::var("SURVEY_FIND").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_default();
        let mut found = HashMap::<String, Vec<String>>::new();
        // `SURVEY_PARAMS=module:a,b`: how many of that module's uses set its parameters `a` and `b` to each pair of values.
        let asked = std::env::var("SURVEY_PARAMS").ok();
        let (wanted_module, wanted_params) = asked.as_deref().and_then(|v| v.split_once(':')).map_or(("", Vec::new()), |(m, ps)| (m, ps.split(',').collect()));
        let mut settings = HashMap::<String, usize>::new();
        // `SURVEY_ALONGSIDE=module:param=value`: the modules that come before such a use in its material, and after it, by how
        // many, and how many of those materials are left out and why.
        let alongside = std::env::var("SURVEY_ALONGSIDE").ok();
        let beside: Option<(&str, &str, &str)> = alongside.as_deref().and_then(|v| {
            let (m, rest) = v.split_once(':')?;
            let (p, value) = rest.split_once('=')?;
            Some((m, p, value))
        });
        let mut before = HashMap::<String, usize>::new();
        let mut drawn_examples = Vec::new();
        for path in &paths {
            let Some(doc) = read_json(path, &mut loader) else { continue };
            let instances = graphs.instances(&doc, &mut loader);
            for i in &instances {
                *modules.entry(i.name.clone()).or_default() += 1;
                // `SURVEY_FIND=a,b`: a few of the materials that use these modules, to look one up.
                if find.contains(&i.name) && found.entry(i.name.clone()).or_default().len() < 3 {
                    found.get_mut(&i.name).unwrap().push(path.clone());
                }
                if i.name == wanted_module {
                    let values: Vec<String> = wanted_params.iter().map(|p| i.value(p).map_or("-".to_string(), Value::to_string)).collect();
                    *settings.entry(values.join(" ")).or_default() += 1;
                }
            }
            if let Some((m, p, value)) = beside {
                if let Some(at) = instances.iter().position(|i| i.name == m && i.value(p).map(Value::to_string).as_deref() == Some(value)) {
                    for name in instances[..at].iter().map(|i| &i.name).collect::<std::collections::HashSet<_>>() {
                        *before.entry(name.clone()).or_default() += 1;
                    }
                    *before.entry(format!("(uses) {m}")).or_default() += 1;
                    for name in instances[at + 1..].iter().map(|i| &i.name).collect::<std::collections::HashSet<_>>() {
                        *before.entry(format!("(after) {name}")).or_default() += 1;
                    }
                    match Look::from_instances(&instances).left_out {
                        Some(why) => *before.entry(format!("(left out) {why}")).or_default() += 1,
                        None if drawn_examples.len() < 3 => drawn_examples.push(path.clone()),
                        None => {}
                    }
                }
            }
            let look = Look::from_instances(&instances);
            done += 1;
            for s in look.skipped.iter().collect::<std::collections::HashSet<_>>() {
                *skipped.entry(s.clone()).or_default() += 1;
            }
            if let Some(why) = look.left_out {
                *left.entry(why).or_default() += 1;
            }
            bends += look.bend.is_some() as usize;
            chains += look.chains as usize;
            lit += (look.lit && look.bend.is_none()) as usize;
            darkened += (look.darken != [1.0; 2]) as usize;
        }
        println!("{done} of {} effect materials read; {lit} lit, {darkened} darkened, {bends} bend, {chains} chain into trails", paths.len());
        let mut left: Vec<_> = left.into_iter().collect();
        left.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!("left out: {left:?}");
        let mut skipped: Vec<_> = skipped.into_iter().collect();
        skipped.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (name, n) in skipped.iter().take(60) {
            println!("skipped {n:>6} {name}");
        }
        let mut modules: Vec<_> = modules.into_iter().collect();
        modules.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (name, n) in modules.iter().take(80) {
            println!("module {n:>6} {name}");
        }
        for (name, paths) in &found {
            println!("found {name} in {paths:?}");
        }
        let mut before: Vec<_> = before.into_iter().collect();
        before.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (name, n) in before.iter().take(40) {
            println!("before {n:>6} {name}");
        }
        if beside.is_some() {
            println!("drawn, for example {drawn_examples:?}");
        }
        let mut settings: Vec<_> = settings.into_iter().collect();
        settings.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (values, n) in settings.iter().take(40) {
            println!("set {n:>6} {wanted_module} {wanted_params:?} = {values}");
        }
        // Every module that plays a flipbook or a baked simulation, and whether this view reads it.
        for (name, n) in modules.iter().filter(|(name, _)| name.contains("flip") || name.starts_with("sim_")) {
            let read = if skipped.iter().any(|(s, _)| s == name) { "skipped" } else { "read" };
            println!("flipbook {n:>6} {name} ({read})");
        }
    }
}
