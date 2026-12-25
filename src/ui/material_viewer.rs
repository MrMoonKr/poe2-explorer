//! `.mat` material viewer: the textures it samples as thumbnails, its fxgraph
//! instances with their parameters, and the full document underneath.

use crate::ui::json_viewer::{self, JsonTreeViewer};
use crate::ui::{links, plot};
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
use std::collections::HashMap;

pub const THUMB_PX: f32 = 128.0;

/// Every `.dds` path mentioned anywhere in the document, deduplicated case-insensitively.
pub fn texture_paths(doc: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => {
                if s.to_ascii_lowercase().ends_with(".dds") && links::looks_like_path(s) {
                    let p = links::normalize(s);
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(&p)) {
                        out.push(p);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    walk(doc, &mut out);
    out
}

/// How a surface map packs its channels, which the name of the graph parameter that samples it tells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfaceMap {
    /// `NormalGlossAO_TEX`: the normal in red and green, occlusion in blue, gloss in alpha.
    NormalGlossAo,
    /// `base_normalspec_texture`: the normal in alpha and green, specular in red.
    NormalSpec,
}

/// How a surface map packs its channels, which the name of the graph parameter that samples it tells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PackedSurface {
    /// `NormalGlossAO_TEX`: the normal in red and green, occlusion in blue, gloss in alpha.
    NormalGlossAo,
    NormalRoughAo,
    /// `base_normalspec_texture`: the normal in alpha and green, specular in red.
    NormalSpec,
}

/// Each graph parameter's name with the texture it samples and whether it samples it as sRGB.
fn sampled(doc: &Value) -> impl Iterator<Item = (&str, String, bool)> + '_ {
    let parameters = doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|inst| inst.get("custom_parameters")?.as_array()).flatten();
    parameters.filter_map(|p| {
        let texture = p.get("parameters")?.as_array()?.iter().find(|value| value.get("path").is_some())?;
        Some((p.get("name")?.as_str()?, links::normalize(texture.get("path")?.as_str()?), texture.get("srgb").and_then(|s| s.as_bool()) == Some(true)))
    })
}

fn is_colour_param(name: &str) -> bool {
    matches!(name, "base_color_texture" | "AlbedoTransparency_TEX" | "AlbedoTransparency" | "AlbedoMetallic" | "Base_Albedo" | "Albedo_TEX" | "Colour_TEX" | "Diffuse_TEX")
}

fn is_non_colour_texture_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("_normal")
        || lower.contains("_mask")
        || lower.contains("_lut")
        || lower.contains("_roughness")
        || lower.contains("_ao_")
        || lower.contains("_depth")
        || lower.contains("flowmap")
        || lower.contains("noise_")
}

/// The texture a material is coloured by: the one its colour parameter samples, else the first sampled as sRGB, else its first non-normal texture.
pub fn colour_texture(doc: &Value) -> Option<String> {
    let named = sampled(doc).find(|(name, _, _)| is_colour_param(name));
    let colour = named
        .or_else(|| sampled(doc).find(|(_, path, srgb)| *srgb && !is_non_colour_texture_path(path)))
        .map(|(_, path, _)| path);
    colour.or_else(|| texture_paths(doc).into_iter().find(|p| !is_non_colour_texture_path(p)))
}

/// Default albedo texture defined inside a parent `.fxgraph` (used when a `.mat` overrides only its normal map).
pub fn graph_colour_texture(graph: &Value) -> Option<String> {
    let nodes = graph.get("nodes").and_then(Value::as_array)?;
    let tex_nodes = || {
        nodes.iter().filter_map(|n| {
            let kind = n.get("type").and_then(Value::as_str)?;
            if !matches!(kind, "InputTexture" | "SampleTexture") {
                return None;
            }
            let name = n.get("custom_parameter").and_then(Value::as_str).unwrap_or("");
            let param = n.get("parameters")?.as_array()?.iter().find(|v| v.get("path").is_some())?;
            let path = links::normalize(param.get("path")?.as_str()?);
            let srgb = param.get("srgb").and_then(Value::as_bool) == Some(true);
            Some((name, path, srgb))
        })
    };
    tex_nodes()
        .find(|(name, _, _)| is_colour_param(name))
        .or_else(|| tex_nodes().find(|(_, path, srgb)| *srgb && !is_non_colour_texture_path(path)))
        .map(|(_, path, _)| path)
}

fn instance_bool(params: &[Value], name: &str) -> Option<bool> {
    let entry = params.iter().find(|p| p.get("name").and_then(Value::as_str) == Some(name))?;
    let first = entry.get("parameters")?.as_array()?.first()?;
    // PoE `.mat` files encode a false/zero parameter as an empty object `{}`.
    Some(first.get("value").and_then(|v| v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.0))).unwrap_or(false))
}

/// The map a material's surface detail is packed in, distinguishing gloss vs roughness alpha channels.
pub fn packed_surface(doc: &Value) -> Option<(String, PackedSurface)> {
    let instances = doc.get("graphinstances").and_then(Value::as_array)?;
    for inst in instances {
        let Some(params) = inst.get("custom_parameters").and_then(Value::as_array) else { continue };
        let parent = inst
            .get("parent")
            .and_then(Value::as_str)
            .map(|p| p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase())
            .unwrap_or_default();
        for p in params {
            let Some(name) = p.get("name").and_then(Value::as_str) else { continue };
            let Some(path) = p
                .get("parameters")
                .and_then(Value::as_array)
                .and_then(|arr| arr.iter().find_map(|v| v.get("path").and_then(Value::as_str)))
                .map(links::normalize)
            else {
                continue;
            };
            match name {
                "NormalGlossAO_TEX"
                | "03.NormalGlossAO_TEX"
                | "NormalOcclusionGloss"
                | "NormalAOGloss_TEX"
                | "01.NormalAoGloss"
                | "NormalRoughnessAO_TEX"
                | "NormalAOCurvature_TEX"
                | "NormalHeightGloss" => {
                    let is_roughness = if name == "NormalRoughnessAO_TEX" {
                        true
                    } else if let Some(rough_toggle) = instance_bool(params, "UseRoughness")
                        .or_else(|| instance_bool(params, "UsesRoughness"))
                        .or_else(|| instance_bool(params, "Gloss | Roughness Toggle"))
                        .or_else(|| instance_bool(params, "Gloss|Roughness_Toggle"))
                        .or_else(|| instance_bool(params, "Use_Roughness"))
                        .or_else(|| instance_bool(params, "04.Use_Roughness"))
                    {
                        rough_toggle
                    } else if let Some(uses_gloss) = instance_bool(params, "UsesGloss").or_else(|| instance_bool(params, "use gloss")) {
                        !uses_gloss
                    } else {
                        parent.contains("metalrough") || parent.contains("anisotropicspecgloss") || parent == "hair.fxgraph"
                    };
                    let packing = if is_roughness { PackedSurface::NormalRoughAo } else { PackedSurface::NormalGlossAo };
                    return Some((path, packing));
                }
                "base_normalspec_texture" => return Some((path, PackedSurface::NormalSpec)),
                _ => {}
            }
        }
    }
    None
}

/// WGPU passes the roughness flag separately in Shading.
pub fn surface_texture(doc: &Value) -> Option<(String, SurfaceMap)> {
    packed_surface(doc).map(|(path, packing)| (path, match packing {
        PackedSurface::NormalRoughAo | PackedSurface::NormalGlossAo => SurfaceMap::NormalGlossAo,
        PackedSurface::NormalSpec => SurfaceMap::NormalSpec,
    }))
}

/// How the game's base material graphs read a material's textures for lighting
/// (`DielectricSpecGloss`, `PBRDielectric`, `PBRMetallicOpaque` and their `BN` forms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shading {
    pub water: bool,
    pub wind: bool,
    /// The colour texture's alpha is metalness: the albedo darkens toward black and the specular colour turns toward the albedo.
    pub metal_in_alpha: bool,
    /// The surface map's alpha holds roughness rather than gloss.
    pub roughness: bool,
    /// The normal's green channel runs the other way.
    pub flip_green: bool,
    /// How far the normal map tilts the surface.
    pub normal_scale: f32,
    /// The specular colour of a dielectric, the graphs' constant.
    pub specular: f32,
    /// For a ground graph, the world units across one repeat of its textures, laid from above by where the ground is;
    /// zero to follow the mesh's own texture coordinates.
    pub ground_repeat: f32,
}

impl Default for Shading {
    fn default() -> Self {
        Self { water:false, wind:false, metal_in_alpha: false, roughness: false, flip_green: false, normal_scale: 1.0, specular: 0.04, ground_repeat: 0.0 }
    }
}

/// The shading a material's base graph sets up, from its parameters.
pub fn shading(doc: &Value) -> Shading {
    let mut shading = Shading { water: crate::ui::world::material_viewer::is_water(doc, |_| None), ..Default::default() };
    for instance in doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten() {
        let parent = instance.get("parent").and_then(|p| p.as_str()).unwrap_or_default().to_ascii_lowercase();
        let graph = parent.rsplit('/').next().unwrap_or(&parent).to_string();
        shading.wind |= graph.contains("wind") || graph.contains("foliage");
        // The ground graphs sample by where the ground lies, not by the mesh's coordinates; a repeat a tile across is a guess.
        if parent.contains("/groundgraphs/") {
            shading.ground_repeat = crate::parsers::arm::WORLD_UNITS_PER_TILE;
        }
        let value = |name: &str| -> Option<&Value> {
            let parameter = instance.get("custom_parameters")?.as_array()?.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))?;
            parameter.get("parameters")?.as_array()?.first()?.get("value")
        };
        let flag = |name: &str| value(name).and_then(|v| v.as_bool().or_else(|| v.as_f64().map(|f| f != 0.0))).unwrap_or(false);
        match graph.trim_end_matches(".fxgraph") {
            "dielectricspecgloss" | "dielectricspecglossbn" => {
                shading.roughness = flag("UseRoughness");
                shading.flip_green = flag("Normal_G_Flip");
                if let Some(scale) = value("Normal Intensity").and_then(|v| v.as_f64()) {
                    shading.normal_scale = scale as f32;
                }
            }
            "pbrdielectric" | "pbrdielectricbn" => shading.roughness = flag("Gloss | Roughness Toggle"),
            "pbrmetallicopaque" | "pbrmetallicopaquebn" => {
                shading.roughness = flag("Gloss | Roughness Toggle");
                shading.metal_in_alpha = true;
            }
            _ => {}
        }
    }
    if let Some((_, packing)) = packed_surface(doc) {
        shading.roughness = packing == PackedSurface::NormalRoughAo;
    }
    shading
}

/// What a material adds to its colour after lighting: a texture, the texture whose red masks it, and its colour times its intensity.
#[derive(Debug, Clone, PartialEq)]
pub struct Glow {
    pub texture: String,
    pub mask: Option<String>,
    pub colour: [f32; 3],
}

/// The glow a material's graphs add, from the glow modules this preview reads.
pub fn glow(doc: &Value) -> Option<Glow> {
    let mut glow: Option<Glow> = None;
    for instance in doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten() {
        let graph = instance.get("parent").and_then(|p| p.as_str()).map(|p| p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase()).unwrap_or_default();
        let parameter = |name: &str| -> Option<&Value> {
            let parameters = instance.get("custom_parameters")?.as_array()?.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))?;
            parameters.get("parameters")?.as_array()?.first()
        };
        let path = |name: &str| parameter(name).and_then(|p| p.get("path")?.as_str()).map(links::normalize);
        let number = |name: &str, default: f32| parameter(name).and_then(|p| p.get("value")?.as_f64()).map_or(default, |v| v as f32);
        // A colour picked in sRGB is stored that way, and the graph works in light.
        let colour = |name: &str| -> Option<[f32; 4]> {
            let p = parameter(name)?;
            let values: Vec<f32> = p.get("value")?.as_array()?.iter().filter_map(|v| v.as_f64()).map(|v| v as f32).collect();
            let srgb = p.get("srgb").and_then(|s| s.as_bool()) == Some(true);
            let light = |i: usize| values.get(i).map_or(1.0, |&v| if srgb { v.max(0.0).powf(2.2) } else { v });
            Some([light(0), light(1), light(2), values.get(3).copied().unwrap_or(1.0)])
        };
        match graph.as_str() {
            "glowadd.fxgraph" => {
                if let Some(texture) = path("Glow_TEX") {
                    let tint = colour("Glow_MULT3").unwrap_or([1.0; 4]);
                    let strength = number("Glow_MULT1", 1.0);
                    glow = Some(Glow { texture, mask: None, colour: [0, 1, 2].map(|i| tint[i] * strength) });
                }
            }
            "glowadd_mask_prelight.fxgraph" => {
                if let Some(texture) = path("00. Glow Texture") {
                    let tint = colour("03. RGB Multiplier & Intensity").unwrap_or([1.0; 4]);
                    let unmasked = parameter("04. Mask Glow Texture").and_then(|p| p.get("value")?.as_bool()) == Some(true);
                    let mask = path("05. Masking Texture").filter(|_| !unmasked);
                    let opacity = if mask.is_some() { number("06. Mask Opacity", 1.0) } else { 1.0 };
                    glow = Some(Glow { texture, mask, colour: [0, 1, 2].map(|i| tint[i] * tint[3] * opacity) });
                }
            }
            "rgbmult_emissive_hdr.fxgraph" => {
                if let Some(glow) = glow.as_mut() {
                    let tint = colour("00. Emissive Multiplier ( R G B )").unwrap_or([1.0; 4]);
                    let strength = number("01. Final Intensity", 1.0);
                    glow.colour = [0, 1, 2].map(|i| glow.colour[i] * tint[i] * strength);
                }
            }
            _ => {}
        }
    }
    glow.filter(|g| g.colour.iter().any(|&c| c > 0.0))
}

/// The values one of a material's graphs works with: what the material sets, else the graph's own defaults.
struct GraphValues {
    set: Vec<Value>,
    nodes: Vec<Value>,
}

impl GraphValues {
    /// Those of the graph whose path ends with `graph`, in lower case, if the material is built from it; `read_graph` gives a graph's document.
    fn of(doc: &Value, graph: &str, read_graph: impl Fn(&str) -> Option<Value>) -> Option<Self> {
        let named = |inst: &&Value| inst.get("parent").and_then(Value::as_str).is_some_and(|p| p.to_ascii_lowercase().ends_with(graph));
        let instance = doc.get("graphinstances")?.as_array()?.iter().find(named)?;
        let list = |of: &Value, key: &str| of.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let nodes = read_graph(instance.get("parent")?.as_str()?).map_or_else(Vec::new, |g| list(&g, "nodes"));
        Some(Self { set: list(instance, "custom_parameters"), nodes })
    }

    fn first(holder: &Value) -> Option<&Value> {
        holder.get("parameters")?.as_array()?.first()
    }

    fn own(&self, name: &str) -> Option<&Value> {
        self.set.iter().find(|p| p.get("name").and_then(Value::as_str) == Some(name)).and_then(Self::first)
    }

    fn default(&self, name: &str) -> Option<&Value> {
        self.nodes.iter().find(|n| n.get("custom_parameter").and_then(Value::as_str) == Some(name)).and_then(Self::first)
    }

    fn texture(&self, name: &str) -> Option<String> {
        let path = |value: Option<&Value>| Some(links::normalize(value?.get("path")?.as_str()?));
        path(self.own(name)).or_else(|| path(self.default(name)))
    }

    /// A number, or the zero a file leaves out.
    fn number(&self, name: &str) -> Option<f32> {
        let value = self.own(name).or_else(|| self.default(name))?;
        Some(value.get("value").and_then(Value::as_f64).unwrap_or(0.0) as f32)
    }

    /// A colour, or the black a file leaves out.
    fn colour(&self, name: &str) -> Option<[f32; 3]> {
        let value = self.own(name).or_else(|| self.default(name))?;
        let channel = |k: usize| value.get("value").and_then(|v| v.get(k)?.as_f64()).unwrap_or(0.0) as f32;
        Some([0, 1, 2].map(channel))
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The light an sRGB channel stands for.
fn to_light(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The sRGB channel that stands for an amount of light.
fn from_light(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    ((if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
}

/// `map` at the size of the texture it is read beside.
fn fitted(map: &image::RgbaImage, (width, height): (u32, u32)) -> image::RgbaImage {
    if map.dimensions() == (width, height) { map.clone() } else { image::imageops::resize(map, width, height, image::imageops::FilterType::Triangle) }
}

/// How the characters' hair graph (`Character/Hair.fxgraph`) colours its grey textures, brows and lashes among them.
#[derive(Debug, Clone, PartialEq)]
pub struct Hair {
    /// What is not hair in red, how near a strand's tip in green, the fibres that go grey in blue.
    pub mask: Option<String>,
    pub colour: [f32; 3],
    pub tip: [f32; 3],
    /// How much of the greying fibres keep the texture's own grey.
    pub greying: f32,
}

/// The hair a material draws, if its graphs include the hair graph; `read_graph` gives a graph's document.
pub fn hair(doc: &Value, read_graph: impl Fn(&str) -> Option<Value>) -> Option<Hair> {
    let values = GraphValues::of(doc, "character/hair.fxgraph", read_graph)?;
    let colour = values.colour("Hair Colour")?;
    Some(Hair { mask: values.texture("Hair Mask"), colour, tip: values.colour("Hair Tip Colour").unwrap_or(colour), greying: values.number("Greying Fibres").unwrap_or(0.0) })
}

/// The colour the hair graph gives each texel of its grey texture, whose alpha it leaves as it is.
pub fn paint_hair(albedo: &mut image::RgbaImage, mask: Option<&image::RgbaImage>, hair: &Hair) {
    let mask = mask.map(|mask| fitted(mask, albedo.dimensions()));
    for (x, y, texel) in albedo.enumerate_pixels_mut() {
        let [other, tip, grey] = mask.as_ref().map_or([0.0; 3], |map| [0, 1, 2].map(|k| map.get_pixel(x, y).0[k] as f32 / 255.0));
        for k in 0..3 {
            let base = to_light(texel.0[k]);
            let dyed = mix(base, base * mix(hair.colour[k], hair.tip[k], tip), 1.0 - other);
            texel.0[k] = from_light(mix(dyed, base, grey * hair.greying));
        }
    }
}

/// What the characters' eye graph (`Character/Eye.fxgraph`) paints an eyeball from. A material usually sets only the
/// iris colour and leaves the textures to the graph's own defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Eye {
    pub albedo: String,
    /// The iris in red, the pupil in green, the light caught under the surface in blue, how near the surface it is in alpha.
    pub mask: String,
    /// The light caught under the surface, which no material sets.
    pub caught: Option<String>,
    pub colour: [f32; 3],
}

/// The eye a material draws, if its graphs include the eye graph; `read_graph` gives a graph's document.
pub fn eye(doc: &Value, read_graph: impl Fn(&str) -> Option<Value>) -> Option<Eye> {
    let values = GraphValues::of(doc, "character/eye.fxgraph", read_graph)?;
    let caught = values.nodes.iter().find(|n| n.get("type").and_then(Value::as_str) == Some("SubsurfaceGlow")).and_then(|n| GraphValues::first(n)?.get("path")?.as_str());
    Some(Eye {
        albedo: values.texture("Eye Albedo/AO Texture")?,
        mask: values.texture("Eye Mask Texture")?,
        caught: caught.map(links::normalize),
        colour: values.colour("Eye Colour").unwrap_or([1.0; 3]),
    })
}

/// The gloss and the specular colour the eye graph gives the whole eyeball.
pub const EYE_GLOSS: f32 = 0.856;
pub const EYE_SPECULAR: f32 = 0.032;

/// The colour the eye graph gives each texel of an eyeball seen face on, whose constants these are. What it leaves out:
/// the light under the surface shifting with the view, and the lids' shade, which lies in the albedo's alpha over a second
/// set of texture coordinates the preview does not keep.
pub fn paint_eye(albedo: &image::RgbaImage, mask: &image::RgbaImage, caught: Option<&image::RgbaImage>, tint: [f32; 3]) -> image::RgbaImage {
    const SCLERA_EDGE: [f32; 3] = [0.196_390_21, 0.112_222_716, 0.099_334_45];
    const PUPIL_ADD: [f32; 3] = [0.158_878_5, 0.026_892_368, 0.006_681_808];
    const ABSORB: f32 = 2.0;
    let (width, height) = albedo.dimensions();
    let (mask, caught) = (fitted(mask, (width, height)), caught.map(|map| fitted(map, (width, height))));
    // The fresnel factor face on, which the graph holds above 1e-5, to the power 0.134 and doubled.
    let facing = 2.0 * 1e-5_f32.powf(0.134);
    image::RgbaImage::from_fn(width, height, |x, y| {
        let [iris, pupil, glow, near] = mask.get_pixel(x, y).0.map(|c| c as f32 / 255.0);
        let texel = albedo.get_pixel(x, y).0;
        let under = caught.as_ref().map_or([0.0; 3], |map| [0, 1, 2].map(|k| to_light(map.get_pixel(x, y).0[k])));
        // SmoothStep with its centre past one, where only its lower half is left.
        let bright = 1.0 - 1.773 * (glow / 1.773).powf(2.0 / (1.0 - 0.295) - 1.0);
        let depth = mix(10.0, 5.0, near);
        let left = (-depth * ABSORB).exp();
        let share = (iris + 0.37) / (1.0 - pupil).max(0.57) - 1.0;
        let colour = [0, 1, 2].map(|k| {
            let base = to_light(texel[k]);
            let base = mix(base, base * tint[k], iris);
            let shone = under[k] * base * 1e6 * glow * bright;
            let lit = (ABSORB * depth * left * 2.0 * base * shone).clamp(0.0, 1.0) + (left * shone).clamp(0.0, 1.0);
            let around = mix(base * (1.0 - glow), lit, facing);
            let within = mix(base, 0.31 * mix(SCLERA_EDGE[k], base + PUPIL_ADD[k], iris), share);
            from_light(mix(mix(around, within, pupil), lit, share))
        });
        image::Rgba([colour[0], colour[1], colour[2], 255])
    })
}

/// The file name of each graph the material is built from, in lower case.
fn graph_names(doc: &Value) -> impl Iterator<Item = String> + '_ {
    let parents = doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|inst| inst.get("parent")?.as_str());
    parents.map(|parent| parent.rsplit('/').next().unwrap_or(parent).to_ascii_lowercase())
}

/// Whether the material only casts a shadow, so the shapes it covers are never seen.
pub fn is_shadow_only(doc: &Value) -> bool {
    graph_names(doc).any(|graph| graph.contains("shadowonly"))
}

/// Whether the preview leaves the material's shapes out: it only casts a shadow, or it is grass the game draws by casting
/// rays through a shell over the ground (`GrassMeshWorld`), which the preview cannot, so the ground beneath shows instead.
/// The same goes for a shell of nothing but fur (`FurV2`), which lies over hair of its own and names no colour.
pub fn is_unseen(doc: &Value) -> bool {
    let only_fur = graph_names(doc).next().is_some() && graph_names(doc).all(|graph| graph == "furv2.fxgraph");
    is_shadow_only(doc) || only_fur || graph_names(doc).any(|graph| graph == "grassmeshworld.fxgraph")
}

/// Whether the material draws without alpha, so its texture's alpha channel holds something other than coverage.
pub fn is_opaque(doc: &Value) -> bool {
    let blend = doc.pointer("/defaultgraph/overriden_blend_mode").and_then(|m| m.as_str());
    blend.is_none_or(|mode| mode.eq_ignore_ascii_case("Opaque")) && !graph_names(doc).any(|graph| graph.contains("alpha"))
}

fn value_summary(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(value_summary).collect::<Vec<_>>().join(", "),
        Value::Object(o) if o.is_empty() => "—".into(),
        Value::Object(o) => o.keys().cloned().collect::<Vec<_>>().join(" "),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub struct MaterialViewer;

impl MaterialViewer {
    /// `thumbs` holds decoded thumbnails by path (`None` = failed); paths still needed are
    /// pushed to `wanted`. Returns a path when a link or thumbnail is clicked.
    pub fn show(ui: &mut egui::Ui, id: u64, doc: &Value, thumbs: &HashMap<String, Option<egui::TextureHandle>>, wanted: &mut Vec<String>) -> Option<String> {
        let mut opened = None;
        let dark = ui.visuals().dark_mode;
        let dim = if dark { Color32::from_rgb(120, 120, 130) } else { Color32::from_rgb(140, 140, 150) };
        let textures = texture_paths(doc);
        let instances: Vec<&Value> = doc.get("graphinstances").and_then(|g| g.as_array()).map(|a| a.iter().collect()).unwrap_or_default();

        ui.horizontal_wrapped(|ui| {
            if let Some(v) = doc.get("version").and_then(|v| v.as_u64()) {
                crate::ui::components::badge(ui, &format!("v{}", v));
            }
            crate::ui::components::badge(ui, &format!("{} textures", textures.len()));
            crate::ui::components::badge(ui, &format!("{} graph instances", instances.len()));
            for key in ["blend", "blend_mode", "shader", "type"] {
                if let Some(s) = doc.get(key).and_then(|v| v.as_str()) {
                    crate::ui::components::badge(ui, &format!("{} {}", key, s));
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical().id_salt(("material_view", id)).auto_shrink([false, false]).show(ui, |ui| {
            if !textures.is_empty() {
                ui.label(RichText::new("Textures").strong());
                let per_row = ((ui.available_width() / (THUMB_PX + 16.0)).floor() as usize).max(1);
                for chunk in textures.chunks(per_row) {
                    ui.horizontal(|ui| {
                        for path in chunk {
                            ui.vertical(|ui| {
                                ui.set_width(THUMB_PX + 8.0);
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(THUMB_PX, THUMB_PX), egui::Sense::click());
                                match thumbs.get(path) {
                                    Some(Some(tex)) => {
                                        let size = tex.resolution_vec2();
                                        let scale = (THUMB_PX / size.x).min(THUMB_PX / size.y);
                                        let draw = egui::Rect::from_center_size(rect.center(), size * scale);
                                        ui.painter().rect_filled(rect, 3.0, if dark { Color32::from_rgb(20, 20, 24) } else { Color32::from_rgb(230, 230, 236) });
                                        ui.painter().image(tex.id(), draw, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                    }
                                    Some(None) => {
                                        ui.painter().rect_filled(rect, 3.0, if dark { Color32::from_rgb(40, 24, 24) } else { Color32::from_rgb(250, 230, 230) });
                                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "no preview", egui::FontId::proportional(11.0), dim);
                                    }
                                    None => {
                                        wanted.push(path.clone());
                                        ui.painter().rect_filled(rect, 3.0, if dark { Color32::from_rgb(30, 30, 36) } else { Color32::from_rgb(236, 236, 240) });
                                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "loading…", egui::FontId::proportional(11.0), dim);
                                    }
                                }
                                if resp.clicked() {
                                    opened = Some(path.clone());
                                }
                                let name = path.rsplit('/').next().unwrap_or(path);
                                let r = ui.add(egui::Label::new(RichText::new(name).size(11.0)).truncate());
                                r.on_hover_text(path);
                                links::maybe_link(ui, path, false, &mut opened).on_hover_text("Open texture");
                            });
                        }
                    });
                }
                ui.add_space(6.0);
            }

            if !instances.is_empty() {
                ui.label(RichText::new("Graph instances").strong());
                for (i, inst) in instances.iter().enumerate() {
                    let parent = inst.get("parent").and_then(|p| p.as_str()).unwrap_or("(no parent)");
                    let title = parent.rsplit('/').next().unwrap_or(parent).to_string();
                    egui::CollapsingHeader::new(RichText::new(format!("{} · {}", i + 1, title)).strong()).id_salt(("mat_inst", id, i)).default_open(true).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("parent").weak());
                            links::maybe_link(ui, parent, true, &mut opened);
                        });
                        if let Some(params) = inst.get("custom_parameters").and_then(|p| p.as_array()) {
                            egui::Grid::new(("mat_params", id, i)).num_columns(2).spacing([16.0, 4.0]).striped(true).show(ui, |ui| {
                                for (pi, p) in params.iter().enumerate() {
                                    ui.label(RichText::new(p.get("name").and_then(|n| n.as_str()).unwrap_or("?")).strong());
                                    ui.horizontal_wrapped(|ui| {
                                        for (vi, val) in p.get("parameters").and_then(|v| v.as_array()).map(|a| a.iter().collect::<Vec<_>>()).unwrap_or_default().into_iter().enumerate() {
                                            let mut drawn = false;
                                            if let Some(obj) = val.as_object() {
                                                for (k, v) in obj {
                                                    if let Some(pts) = json_viewer::curve_points(v) {
                                                        ui.vertical(|ui| {
                                                            ui.label(RichText::new(k).weak().size(10.0));
                                                            plot::draw(ui, &[plot::Series { points: &pts, color: plot::series_color(vi, dark) }], egui::vec2(140.0, 44.0));
                                                        });
                                                        drawn = true;
                                                    } else if let Some(s) = v.as_str() {
                                                        links::maybe_link(ui, s, true, &mut opened);
                                                        drawn = true;
                                                    } else if let Some(c) = v.as_array().and_then(|a| json_viewer::as_color(Some(k), a)) {
                                                        let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                                        ui.painter().rect_filled(rect, 2.0, c);
                                                        drawn = true;
                                                    }
                                                }
                                            }
                                            if !drawn {
                                                ui.label(RichText::new(value_summary(val)).monospace());
                                            }
                                            let _ = pi;
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        }
                    });
                }
                ui.add_space(6.0);
            }

            egui::CollapsingHeader::new(RichText::new("Full document").strong()).id_salt(("mat_json", id)).default_open(instances.is_empty() && textures.is_empty()).show(ui, |ui| {
                JsonTreeViewer::show_linked(ui, doc, &mut opened);
            });
        });
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_glow_module_adds_its_texture_times_colour_and_intensity() {
        let doc = json!({ "graphinstances": [
            { "parent": "Metadata/Materials/SpecGlossSpecMaskOpaqueBN.fxgraph", "custom_parameters": [{ "name": "AlbedoSpecMask_TEX", "parameters": [{ "path": "Art/Helm_colour.dds", "srgb": true }] }] },
            { "parent": "Metadata/Materials/GlowAdd.fxgraph", "custom_parameters": [
                { "name": "Glow_MULT1", "parameters": [{ "value": 8.0 }] },
                { "name": "Glow_MULT3", "parameters": [{ "value": [0.5, 0.25, 1.0] }] },
                { "name": "Glow_TEX", "parameters": [{ "path": "Art/Helm_glow.dds", "srgb": true }, { "value": "SamplerDynamicWrap" }] }
            ] },
            { "parent": "Metadata/Effects/Graphs/General/ColorCorrection/RGBMult_Emissive_HDR.fxgraph", "custom_parameters": [{ "name": "01. Final Intensity", "parameters": [{ "value": 0.5 }] }] }
        ] });
        assert_eq!(glow(&doc), Some(Glow { texture: "Art/Helm_glow.dds".into(), mask: None, colour: [2.0, 1.0, 4.0] }));
    }

    #[test]
    fn a_masked_glow_keeps_its_mask_unless_told_not_to() {
        let masked = json!({ "graphinstances": [{ "parent": "Metadata/Materials/GlowAdd_Mask_PreLight.fxgraph", "custom_parameters": [
            { "name": "00. Glow Texture", "parameters": [{ "path": "Art/noise.dds", "srgb": true }] },
            { "name": "03. RGB Multiplier & Intensity", "parameters": [{ "srgb": true, "value": [1.0, 0.0, 0.0, 15.0] }] },
            { "name": "05. Masking Texture", "parameters": [{ "path": "Art/Rune_Glow.dds", "srgb": false }] }
        ] }] });
        assert_eq!(glow(&masked), Some(Glow { texture: "Art/noise.dds".into(), mask: Some("Art/Rune_Glow.dds".into()), colour: [15.0, 0.0, 0.0] }));
        assert_eq!(glow(&json!({ "graphinstances": [{ "parent": "Metadata/Materials/DielectricSpecGlossBN.fxgraph" }] })), None);
    }

    #[test]
    fn base_graphs_say_how_the_surface_is_read() {
        let metal = json!({ "graphinstances": [{ "parent": "Metadata/Materials/BaseGraphs/PBRMetallicOpaque.fxgraph", "custom_parameters": [
            { "name": "AlbedoMetallic", "parameters": [{ "path": "Art/Sword_colour.dds", "srgb": true }] },
            { "name": "NormalOcclusionGloss", "parameters": [{ "path": "Art/Sword_normal.dds", "srgb": false }] },
            { "name": "Gloss | Roughness Toggle", "parameters": [{ "value": true }] }
        ] }] });
        assert_eq!(colour_texture(&metal).as_deref(), Some("Art/Sword_colour.dds"));
        assert_eq!(surface_texture(&metal), Some(("Art/Sword_normal.dds".to_string(), SurfaceMap::NormalGlossAo)));
        assert_eq!(shading(&metal), Shading { metal_in_alpha: true, roughness: true, ..Shading::default() });

        let dielectric = json!({ "graphinstances": [{ "parent": "Metadata/Materials/DielectricSpecGloss.fxgraph", "custom_parameters": [
            { "name": "Normal_G_Flip", "parameters": [{ "value": true }] },
            { "name": "Normal Intensity", "parameters": [{ "value": 2.5 }] }
        ] }] });
        assert_eq!(shading(&dielectric), Shading { flip_green: true, normal_scale: 2.5, ..Shading::default() });
        let ground = serde_json::json!({ "graphinstances": [{ "parent": "Metadata/Materials/GroundGraphs/PBRGroundDielectricBN.fxgraph", "custom_parameters": [] }] });
        assert_eq!(shading(&ground).ground_repeat, crate::parsers::arm::WORLD_UNITS_PER_TILE);
        let grass = json!({ "graphinstances": [{ "parent": "Metadata/Materials/Environment/GrassMeshWorld.fxgraph" }] });
        assert!(is_unseen(&grass) && !is_shadow_only(&grass));
        let fur = |parents: &[&str]| json!({ "graphinstances": parents.iter().map(|p| json!({ "parent": p })).collect::<Vec<_>>() });
        let shell = "Metadata/Effects/Graphs/General/FurV2.fxgraph";
        assert!(is_unseen(&fur(&[shell, shell])) && !is_unseen(&fur(&["Metadata/Materials/DielectricSpecGloss.fxgraph", shell])) && !is_unseen(&json!({})));
        assert_eq!(shading(&json!({})), Shading::default());
    }

    /// The Ranger's eye sets only its iris colour; the textures are the graph's own.
    #[test]
    fn an_eye_takes_what_its_material_leaves_out_from_its_graph() {
        let graph = json!({ "nodes": [
            { "type": "InputTexture", "custom_parameter": "Eye Albedo/AO Texture", "parameters": [{ "path": "Art/Eye_Colour.dds", "srgb": true }] },
            { "type": "InputTexture", "custom_parameter": "Eye Mask Texture", "parameters": [{ "path": "Art/Eye_Mask.dds", "srgb": false }] },
            { "type": "ConstantPixel3", "custom_parameter": "Eye Colour", "parameters": [{ "value": [0.5, 0.5, 0.5] }] },
            { "type": "SubsurfaceGlow", "parameters": [{ "path": "Art/Eye_Glow.dds", "srgb": true }, { "value": "SamplerDynamicWrap" }] }
        ] });
        let material = |parameters: Value| json!({ "graphinstances": [
            { "parent": "Metadata/Materials/Character/Eye.fxgraph", "custom_parameters": parameters },
            { "parent": "Metadata/Effects/Graphs/General/ForceAlphaTestWithShadow.fxgraph" }
        ] });
        let read = |_: &str| Some(graph.clone());
        let green = material(json!([{ "name": "Eye Colour", "parameters": [{ "value": [0.25, 0.5, 0.125] }] }]));
        assert_eq!(colour_texture(&green), None);
        let found = eye(&green, read).unwrap();
        assert_eq!(found, Eye { albedo: "Art/Eye_Colour.dds".into(), mask: "Art/Eye_Mask.dds".into(), caught: Some("Art/Eye_Glow.dds".into()), colour: [0.25, 0.5, 0.125] });
        let own = material(json!([{ "name": "Eye Albedo/AO Texture", "parameters": [{ "path": "Art/Other.dds" }] }]));
        let found = eye(&own, read).unwrap();
        assert_eq!((found.albedo.as_str(), found.colour), ("Art/Other.dds", [0.5; 3]));
        assert_eq!(eye(&json!({ "graphinstances": [{ "parent": "Metadata/Materials/Character/Hair.fxgraph" }] }), read), None);
    }

    /// Hair takes the material's colours over its grey texture, along the strand and all but where the mask says; a mask
    /// the material names no texture for is the graph's, and its alpha still cuts it out.
    #[test]
    fn hair_is_dyed_by_its_materials_colours() {
        let graph = json!({ "nodes": [
            { "type": "ConstantPixel3", "custom_parameter": "Hair Tip Colour", "parameters": [{ "value": [0.5, 0.25, 0.125] }] },
            { "type": "SampleTexture", "custom_parameter": "Hair Mask", "parameters": [{ "path": "Art/Null.dds", "srgb": false }] },
            { "type": "MultiplyConst", "custom_parameter": "Greying Fibres", "parameters": [{ "layout": {} }] }
        ] });
        let doc = json!({ "graphinstances": [{ "parent": "Metadata/Materials/Character/Hair.fxgraph", "custom_parameters": [
            { "name": "Hair Colour", "parameters": [{ "value": [0.25, 0.125, 0.0625] }] },
            { "name": "Hair Mask", "parameters": [{ "srgb": false }, { "value": "SamplerDynamicWrap" }] }
        ] }] });
        let mut found = hair(&doc, |_| Some(graph.clone())).unwrap();
        assert_eq!(found, Hair { mask: Some("Art/Null.dds".into()), colour: [0.25, 0.125, 0.0625], tip: [0.5, 0.25, 0.125], greying: 0.0 });
        found.greying = 1.0;
        let row = |texels: [[u8; 4]; 4]| image::RgbaImage::from_fn(4, 1, |x, _| image::Rgba(texels[x as usize]));
        let mut painted = row([[255, 255, 255, 90]; 4]);
        paint_hair(&mut painted, Some(&row([[0, 0, 0, 0], [0, 255, 0, 0], [255, 0, 0, 0], [0, 0, 255, 0]])), &found);
        assert_eq!([0, 1, 2, 3].map(|x| painted.get_pixel(x, 0).0), [[137, 99, 71, 90], [188, 137, 99, 90], [255, 255, 255, 90], [255, 255, 255, 90]]);
        assert_eq!(hair(&json!({ "graphinstances": [{ "parent": "Metadata/Materials/Character/Eye.fxgraph" }] }), |_| None), None);
    }

    /// The white keeps its colour, the iris takes the material's and the pupil is black, whatever the albedo's alpha holds.
    #[test]
    fn an_eye_is_painted_white_iris_and_pupil() {
        let row = |texels: [[u8; 4]; 3]| image::RgbaImage::from_fn(3, 1, |x, _| image::Rgba(texels[x as usize]));
        let albedo = row([[180, 170, 170, 0], [80, 80, 80, 0], [0, 0, 0, 255]]);
        let mask = row([[0, 0, 0, 0], [255, 60, 50, 255], [255, 255, 160, 0]]);
        let caught = row([[0, 0, 0, 255], [90, 90, 90, 255], [130, 130, 130, 255]]);
        let painted = paint_eye(&albedo, &mask, Some(&caught), [0.1, 0.4, 0.1]);
        let [white, iris, pupil] = [0, 1, 2].map(|x| painted.get_pixel(x, 0).0);
        assert!((0..3).all(|k| white[k].abs_diff(albedo.get_pixel(0, 0).0[k]) < 12), "{white:?}");
        assert!(iris[1] > iris[0] + 10 && iris[1] > iris[2] + 10, "{iris:?}");
        assert!(pupil[..3].iter().all(|&c| c < 10), "{pupil:?}");
        assert!([white, iris, pupil].iter().all(|p| p[3] == 255));
    }

    #[test]
    fn collects_unique_texture_paths() {
        let doc = json!({ "textures": [ { "filename": "Art/A.dds" }, { "filename": "art/a.dds" } ], "graphinstances": [ { "custom_parameters": [ { "parameters": [ { "value": "Art/B.dds" } ] } ] } ] });
        let mut paths = texture_paths(&doc);
        paths.sort();
        assert_eq!(paths, vec!["Art/A.dds", "Art/B.dds"]);
    }

    #[test]
    fn the_colour_texture_is_the_one_sampled_as_srgb() {
        let normal_first = json!({
            "textures": [{ "filename": "Art/Wolfns.dds" }, { "filename": "Art/Wolf_colour.dds" }],
            "defaultgraph": { "overriden_blend_mode": "Opaque" },
            "graphinstances": [{ "custom_parameters": [
                { "name": "base_normalspec_texture", "parameters": [{ "path": "Art/Wolfns.dds", "srgb": false }, {}] },
                { "name": "base_color_texture", "parameters": [{ "path": "Art/Wolf_colour.dds", "srgb": true }, {}] }
            ] }]
        });
        assert_eq!(colour_texture(&normal_first).as_deref(), Some("Art/Wolf_colour.dds"));
        assert_eq!(surface_texture(&normal_first), Some(("Art/Wolfns.dds".to_string(), SurfaceMap::NormalSpec)));
        assert!(is_opaque(&normal_first));

        let glow_first = json!({ "graphinstances": [{ "custom_parameters": [
            { "name": "SSS_TEX", "parameters": [{ "path": "Art/Twig_sss.dds", "srgb": true }, {}] },
            { "name": "AlbedoTransparency_TEX", "parameters": [{ "path": "Art/Twig_colour.dds", "srgb": true }, {}] },
            { "name": "NormalGlossAO_TEX", "parameters": [{ "path": "Art/Twig_normal.dds", "srgb": false }, {}] }
        ] }] });
        assert_eq!(colour_texture(&glow_first).as_deref(), Some("Art/Twig_colour.dds"));
        assert_eq!(surface_texture(&glow_first), Some(("Art/Twig_normal.dds".to_string(), SurfaceMap::NormalGlossAo)));

        let no_graph = json!({ "textures": [{ "filename": "Art/Leaf.dds" }], "defaultgraph": { "overriden_blend_mode": "AlphaTest" } });
        assert_eq!(colour_texture(&no_graph).as_deref(), Some("Art/Leaf.dds"));
        assert!(!is_opaque(&no_graph));
        assert_eq!(colour_texture(&json!({})), None);
    }

    #[test]
    fn graphs_say_when_a_material_is_cut_out_or_only_casts_a_shadow() {
        let shadow = json!({ "graphinstances": [{ "parent": "Metadata/Art/Textures/Misc/black_shadowonlyc.fxgraph" }, { "parent": "Metadata/Effects/Graphs/General/ForceOpaqueShadowOnly.fxgraph" }] });
        assert!(is_shadow_only(&shadow) && is_opaque(&shadow));
        let cut_out = json!({ "graphinstances": [{ "parent": "Metadata/Materials/SpecGlossSpecMask.fxgraph" }, { "parent": "Metadata/Effects/Graphs/General/ForceAlphaTestWithShadow.fxgraph" }] });
        assert!(!is_shadow_only(&cut_out) && !is_opaque(&cut_out));
        let plain = json!({ "graphinstances": [{ "parent": "Metadata/Effects/Graphs/General/ForceOpaqueNoShadow.fxgraph" }] });
        assert!(!is_shadow_only(&plain) && is_opaque(&plain));
    }
}
