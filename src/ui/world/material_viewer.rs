//! Material properties used by the world renderer.
use crate::ui::links;
use serde_json::Value;
#[cfg(test)]
use crate::ui::material_viewer::texture_paths;
pub use crate::ui::material_viewer::{colour_texture, graph_colour_texture, packed_surface as surface_texture, PackedSurface as SurfaceMap};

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

/// The file name of each graph the material is built from, in lower case.
fn graph_names(doc: &Value) -> impl Iterator<Item = String> + '_ {
    let parents = doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|inst| inst.get("parent")?.as_str());
    parents.map(|parent| parent.rsplit('/').next().unwrap_or(parent).to_ascii_lowercase())
}

/// The graphs the material is built from, by path.
pub fn graph_paths(doc: &Value) -> Vec<String> {
    doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten().filter_map(|inst| Some(inst.get("parent")?.as_str()?.to_string())).collect()
}

/// The alpha a graph or a material's instance of one cuts its shapes out below, which its file keeps from 0 to 255.
pub fn own_alpha_cut(doc: &Value) -> Option<f32> {
    doc.get("alphatest_threshold").and_then(Value::as_u64).map(|t| t as f32 / 255.0)
}

/// The alpha a material's shapes are cut out below when one of its graphs or its instances of them sets it; `graph_cut` gives a graph's own.
pub fn alpha_cut(doc: &Value, graph_cut: impl Fn(&str) -> Option<f32>) -> Option<f32> {
    let instances = doc.get("graphinstances").and_then(|g| g.as_array()).into_iter().flatten();
    doc.get("defaultgraph").into_iter().chain(instances).filter_map(|i| own_alpha_cut(i).or_else(|| graph_cut(i.get("parent")?.as_str()?))).last()
}

/// The alpha every cut-out blend mode of the client cuts below unless a graph sets its own (its blend modes' table at 0x4bd8f50, sent by 0x156dd60).
pub const ALPHA_CUT: f32 = 128.0 / 255.0;

/// Whether an untextured stub material path names a water surface (e.g. `lowerprisonwaterc.mat`).
pub fn is_water_path(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let stem = file.strip_suffix(".mat").unwrap_or(&file);
    stem.ends_with("water") || stem.ends_with("waterc")
}

/// Whether the material is a water surface: one the engine draws as water by its `shadertype`, or one a graph draws over the scene behind it; `graph_blend` gives a graph's `overriden_blend_mode`.
pub fn is_water(doc: &Value, graph_blend: impl Fn(&str) -> Option<String>) -> bool {
    let typed = doc.get("shadertype").and_then(|t| t.as_str()).is_some_and(|t| {
        let t = t.to_ascii_lowercase();
        t.contains("water") || t == "ocean"
    });
    typed
        || graph_names(doc).any(|g| matches!(g.as_str(), "watersphere.fxgraph" | "subsurfacerefractivewater.fxgraph"))
        || graph_paths(doc).iter().any(|graph| graph_blend(graph).is_some_and(|blend| blend.eq_ignore_ascii_case("BackgroundGBufferSurfaces")))
}

/// Whether the material is an intentionally invisible alpha-discard mask (e.g. `transparentobjectsc.fxgraph`).
pub fn is_transparent_mask(doc: &Value) -> bool {
    graph_names(doc).any(|g| g == "transparentobjectsc.fxgraph")
}

/// Whether the material names no texture to colour its shapes with or make them glow, so only its graphs say how it looks.
pub fn is_untextured(doc: &Value) -> bool {
    colour_texture(doc).is_none() && glow(doc).is_none()
}

/// Whether the game draws the material in its opaque pass: neither the material nor any graph it is built from sets another blend.
pub fn is_opaque_pass(doc: &Value, graph_blend: impl Fn(&str) -> Option<String>) -> bool {
    is_opaque(doc) && graph_paths(doc).iter().all(|graph| graph_blend(graph).is_none_or(|blend| blend.eq_ignore_ascii_case("Opaque")))
}

/// Whether the material is drawn only into depth, as the far plane (a graph's `DepthOverride` blend).
pub fn is_depth_override(doc: &Value, graph_blend: impl Fn(&str) -> Option<String>) -> bool {
    let named = doc.pointer("/defaultgraph/overriden_blend_mode").and_then(Value::as_str).is_some_and(|mode| mode.eq_ignore_ascii_case("DepthOverride"));
    named || graph_paths(doc).iter().any(|graph| graph_blend(graph).is_some_and(|blend| blend.eq_ignore_ascii_case("DepthOverride")))
}

/// Whether the material is drawn only on the minimap, never in the world.
pub fn is_minimap_only(doc: &Value) -> bool {
    doc.get("minimaponly").and_then(Value::as_bool) == Some(true)
}

/// Whether the material only casts a shadow, so the shapes it covers are never seen.
pub fn is_shadow_only(doc: &Value) -> bool {
    graph_names(doc).any(|graph| graph.contains("shadowonly"))
}

/// Whether the material draws without alpha, so its texture's alpha channel holds something other than coverage.
pub fn is_opaque(doc: &Value) -> bool {
    let blend = doc.pointer("/defaultgraph/overriden_blend_mode").and_then(|m| m.as_str());
    blend.is_none_or(|mode| mode.eq_ignore_ascii_case("Opaque")) && !graph_names(doc).any(|graph| graph.contains("alpha"))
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
    fn distinguishes_roughness_and_gloss_surface_maps() {
        let dielectric_rough = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/BaseGraphs/PBRDielectric.fxgraph",
            "custom_parameters": [
                { "name": "AlbedoTransparency", "parameters": [{ "path": "Art/Npc_colour.dds", "srgb": true }] },
                { "name": "NormalOcclusionGloss", "parameters": [{ "path": "Art/Npc_normal.dds" }] },
                { "name": "Gloss | Roughness Toggle", "parameters": [{ "value": true }] }
            ]
        }] });
        assert_eq!(colour_texture(&dielectric_rough).as_deref(), Some("Art/Npc_colour.dds"));
        assert_eq!(surface_texture(&dielectric_rough), Some(("Art/Npc_normal.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let metal_rough_default = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/MetalRoughBN.fxgraph",
            "custom_parameters": [
                { "name": "NormalGlossAO_TEX", "parameters": [{ "path": "Art/Bag_normal.dds" }] },
                { "name": "UsesGloss", "parameters": [{}] }
            ]
        }] });
        assert_eq!(surface_texture(&metal_rough_default), Some(("Art/Bag_normal.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let metal_gloss = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/MetalRoughBN.fxgraph",
            "custom_parameters": [
                { "name": "NormalGlossAO_TEX", "parameters": [{ "path": "Art/Blade_normal.dds" }] },
                { "name": "UsesGloss", "parameters": [{ "value": true }] }
            ]
        }] });
        assert_eq!(surface_texture(&metal_gloss), Some(("Art/Blade_normal.dds".to_string(), SurfaceMap::NormalGlossAo)));
    }

    #[test]
    fn recognizes_well_water_and_transparent_mask_materials() {
        let well = json!({ "graphinstances": [{ "parent": "Metadata/Effects/Environment/Wells/graph/WaterSphere.fxgraph" }] });
        assert!(is_water(&well, |_| None));
        let mask = json!({ "graphinstances": [{ "parent": "Metadata/Art/Textures/masks/transparentobjectsc.fxgraph" }, { "parent": "Metadata/Effects/Graphs/General/ForceAlphaTest.fxgraph" }] });
        assert!(is_transparent_mask(&mask));
    }

    #[test]
    fn a_graph_that_overrides_depth_marks_its_material() {
        let cutout = json!({ "graphinstances": [{ "parent": "Metadata/Art/Textures/Misc/cutoutc.fxgraph" }, { "parent": "Metadata/Effects/Graphs/General/BasicColour.fxgraph" }] });
        let blend = |graph: &str| graph.ends_with("cutoutc.fxgraph").then(|| "DepthOverride".to_string());
        assert!(is_depth_override(&cutout, blend));
        assert!(!is_depth_override(&json!({ "graphinstances": [{ "parent": "Metadata/Effects/Graphs/General/BasicColour.fxgraph" }] }), blend));
        assert!(is_depth_override(&json!({ "defaultgraph": { "overriden_blend_mode": "DepthOverride" } }), |_: &str| None));
    }

    #[test]
    fn the_last_graph_to_set_an_alpha_cut_gives_it() {
        let cut = |doc: &Value| alpha_cut(doc, |graph| graph.ends_with("Thresh.fxgraph").then_some(0.25));
        assert_eq!(cut(&json!({ "graphinstances": [{ "parent": "Spec.fxgraph" }] })), None);
        assert_eq!(cut(&json!({ "graphinstances": [{ "parent": "Thresh.fxgraph" }, { "parent": "Spec.fxgraph" }] })), Some(0.25));
        assert_eq!(cut(&json!({ "graphinstances": [{ "parent": "Thresh.fxgraph", "alphatest_threshold": 51 }] })), Some(0.2));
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

    #[test]
    fn water_is_named_by_its_shader_type_or_drawn_over_the_scene_by_a_graph() {
        let none = |_: &str| None;
        assert!(is_water(&json!({ "version": 4, "shadertype": "NonsplashyFlowingWater" }), none));
        assert!(is_water(&json!({ "shadertype": "Ocean" }), none));
        let still = json!({ "graphinstances": [{ "parent": "Metadata/Effects/Graphs/Environment/StillWater.fxgraph" }] });
        assert!(is_water(&still, |g: &str| g.ends_with("StillWater.fxgraph").then(|| "BackgroundGBufferSurfaces".to_string())));
        let wet_rock = json!({ "graphinstances": [{ "parent": "Metadata/Effects/Graphs/General/BasicWaterMinus.fxgraph" }] });
        assert!(!is_water(&wet_rock, |_: &str| Some("Opaque".to_string())));
    }

    #[test]
    fn normal_only_material_does_not_use_normal_map_as_colour_and_reads_parent_graph_albedo() {
        let mat = json!({
            "textures": [{ "filename": "Art/Textures/Keth/Pillar01_normal_DXT5.dds" }],
            "graphinstances": [{
                "parent": "Metadata/Materials/KethArchitectureBN.fxgraph",
                "custom_parameters": [{
                    "name": "NormalAOCurvature_TEX",
                    "parameters": [{ "path": "Art/Textures/Keth/Pillar01_normal_DXT5.dds", "srgb": false }]
                }]
            }]
        });
        assert_eq!(colour_texture(&mat), None);
        assert_eq!(surface_texture(&mat), Some(("Art/Textures/Keth/Pillar01_normal_DXT5.dds".to_string(), SurfaceMap::NormalGlossAo)));
        let graph = json!({
            "nodes": [
                { "type": "InputTexture", "custom_parameter": "NoiseTex", "parameters": [{ "path": "Art/Mask.dds", "srgb": false }] },
                { "type": "SampleTexture", "custom_parameter": "Base_Albedo", "parameters": [{ "path": "Art/KethBaseStone_colour_DXT1.dds", "srgb": true }] },
                { "type": "LookUpTexture", "parameters": [{ "path": "Art/Dust_LUT_DXT5.dds", "srgb": true }] }
            ]
        });
        assert_eq!(graph_colour_texture(&graph), Some("Art/KethBaseStone_colour_DXT1.dds".to_string()));
        assert!(is_water_path("art/models/terrain/islands/tiles/prison/textures/lowerprisonwaterc.mat"));
        assert!(!is_water_path("art/textures/wetrockc.mat"));
    }

    #[test]
    fn recognizes_poe2_use_roughness_and_hair_surface_maps() {
        let skin = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/DielectricSpecGloss.fxgraph",
            "custom_parameters": [
                { "name": "NormalGlossAO_TEX", "parameters": [{ "path": "Art/Body_Normal_BC7.dds", "srgb": false }] },
                { "name": "UseRoughness", "parameters": [{ "value": true }] },
            ]
        }] });
        assert_eq!(surface_texture(&skin), Some(("Art/Body_Normal_BC7.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let spec_mask = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/SpecGlossSpecMaskOpaqueBN.fxgraph",
            "custom_parameters": [
                { "name": "NormalGlossAO_TEX", "parameters": [{ "path": "Art/Prop_Normal.dds", "srgb": false }] },
                { "name": "UsesRoughness", "parameters": [{ "value": true }] },
            ]
        }] });
        assert_eq!(surface_texture(&spec_mask), Some(("Art/Prop_Normal.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let pbr_bn = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/PBRDielectricBN.fxgraph",
            "custom_parameters": [
                { "name": "NormalOcclusionGloss", "parameters": [{ "path": "Art/Wall_Normal.dds", "srgb": false }] },
                { "name": "Gloss|Roughness_Toggle", "parameters": [{ "value": true }] },
            ]
        }] });
        assert_eq!(surface_texture(&pbr_bn), Some(("Art/Wall_Normal.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let hair = json!({ "graphinstances": [{
            "parent": "Metadata/Materials/Character/Hair.fxgraph",
            "custom_parameters": [
                { "name": "NormalAOGloss_TEX", "parameters": [{ "path": "Art/Hair_Normal.dds", "srgb": false }] },
            ]
        }] });
        assert_eq!(surface_texture(&hair), Some(("Art/Hair_Normal.dds".to_string(), SurfaceMap::NormalRoughAo)));

        let fur_noise = json!({ "graphinstances": [{
            "parent": "Metadata/Effects/Graphs/General/FurV2.fxgraph",
            "custom_parameters": [
                { "name": "01. Noise_TEX", "parameters": [{ "path": "Art/particles/noise_grain_02_BC7.dds", "srgb": false }] },
                { "name": "DepthMap_TEX", "parameters": [{ "path": "Art/Hair_Depth_BC1.dds", "srgb": false }] },
            ]
        }] });
        assert_eq!(colour_texture(&fur_noise), None);
    }
}
