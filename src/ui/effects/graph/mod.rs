//! Effect materials compiled from the game's own shader graphs: each material's `.fxgraph` nodes put together with the
//! node library the game ships (`shaders/renderer/**/*.ffx`) into one HLSL shader, as the game's shader builder does,
//! then made into WGSL. The game's code is read from the installed game each time and never kept in this program.
// The explorer draws effects without compiling them (`ENABLED` stays off there), so some of this is unused in it.
#![allow(dead_code)]

pub mod compile;
pub mod compose;
pub mod ffx;
pub mod graph;
pub mod template;

use crate::ui::object_viewer::Loader;
use compose::{Composed, Problem, Sources};
use graph::{Graph, Material};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// The node library's files, as the game ships them.
pub const LIBRARY: [&str; 28] = [
    "shaders/renderer/common.ffx",
    "shaders/renderer/decals.ffx",
    "shaders/renderer/dynamicinput.ffx",
    "shaders/renderer/flipbook.ffx",
    "shaders/renderer/grass.ffx",
    "shaders/renderer/ground.ffx",
    "shaders/renderer/lighting.ffx",
    "shaders/renderer/muddle.ffx",
    "shaders/renderer/normalmapping.ffx",
    "shaders/renderer/outline.ffx",
    "shaders/renderer/particles.ffx",
    "shaders/renderer/projection.ffx",
    "shaders/renderer/shadows.ffx",
    "shaders/renderer/skinning.ffx",
    "shaders/renderer/texturing.ffx",
    "shaders/renderer/trails.ffx",
    "shaders/renderer/water.ffx",
    "shaders/renderer/nodes/debug.ffx",
    "shaders/renderer/nodes/dynamicnodes.ffx",
    "shaders/renderer/nodes/effects.ffx",
    "shaders/renderer/nodes/gpuparticles.ffx",
    "shaders/renderer/nodes/gputrails.ffx",
    "shaders/renderer/nodes/inputoutput.ffx",
    "shaders/renderer/nodes/internalonly.ffx",
    "shaders/renderer/nodes/legacy.ffx",
    "shaders/renderer/nodes/utilitynodes.ffx",
    "shaders/renderer/nodes/volumetricfx.ffx",
    "shaders/renderer/nodes/windeffects.ffx",
];

fn text(path: &str, loader: &mut Loader<'_>) -> Option<String> {
    loader(&path.to_ascii_lowercase()).map(|b| crate::parsers::utils::decode_text_lossy(&b))
}

fn json(path: &str, loader: &mut Loader<'_>) -> Option<Value> {
    let t = text(path, loader)?;
    let body = crate::parsers::utils::split_json_body(&t).map(|(_, b)| b.to_string()).unwrap_or(t);
    serde_json::from_str(&body).ok().or_else(|| serde_json::from_str(&crate::parsers::utils::remove_trailing_commas(&body)).ok())
}

/// The game's shader library, read once, and the graphs read so far.
pub struct Shaders {
    pub library: ffx::Library,
    common: String,
    samplers: String,
    graphs: HashMap<String, Option<Arc<Graph>>>,
    includes: HashMap<String, Option<String>>,
    /// `base_pixel`, once read.
    base: Option<Arc<Graph>>,
}

/// The engine graph every pass is built on.
const BASE_GRAPH: &str = "Metadata/EngineGraphs/base.fxgraph";

impl Shaders {
    /// The library from the installed game, or `None` when it does not ship one.
    pub fn load(loader: &mut Loader<'_>) -> Option<Self> {
        let files: Vec<(String, String)> = LIBRARY.iter().filter_map(|p| Some((p.to_string(), compose::portable(&text(p, loader)?)))).collect();
        if files.is_empty() {
            return None;
        }
        let library = ffx::Library::parse(files.iter().map(|(p, t)| (p.as_str(), t.as_str())), &compose::defines());
        Some(Shaders {
            library,
            common: text("shaders/commondeclarations.inc", loader)?,
            samplers: text("shaders/samplerdeclarations.inc", loader)?,
            graphs: HashMap::new(),
            includes: HashMap::new(),
            base: None,
        })
    }

    pub fn graph(&mut self, path: &str, loader: &mut Loader<'_>) -> Option<Arc<Graph>> {
        self.graphs.entry(path.to_ascii_lowercase()).or_insert_with(|| json(path, loader).map(|d| Arc::new(Graph::from_json(&d)))).clone()
    }

    /// The material at `path`, read with its graphs.
    pub fn material(&mut self, path: &str, loader: &mut Loader<'_>) -> Option<Material> {
        let doc = json(path, loader)?;
        Some(Material::from_json(&doc, |p| self.graph(p, loader)))
    }

    /// The pixel work of the engine's `base.fxgraph`, which every pass is built on: the surface's normal from its
    /// basis, the alpha clip, and the lighting from `BeginLighting` to `EndLighting` (or `FullBrightDirectLight` where
    /// the pass has no lighting). Its vertex work, what it reads in (`PixelInput`) and what it writes out the template
    /// does itself; the motion vector it hands on is left out.
    pub fn base_pixel(&mut self, loader: &mut Loader<'_>) -> Option<graph::Instance> {
        if self.base.is_none() {
            let whole = self.graph(BASE_GRAPH, loader)?;
            // PixelInput reads the shader's own inputs into the semantics, which the template fills itself; the motion
            // vector is for the engine's temporal passes, which the preview has none of.
            let mut part = whole.part(|n| {
                let stage = n.stage.as_deref().unwrap_or("");
                compose::rank(stage).is_some_and(|(shader, _)| shader == ffx::Shader::Pixel) && !stage.starts_with("PixelOutput") && n.ty != "MotionVector"
            });
            part.nodes.retain(|n| n.ty != "PixelInput");
            part.links.retain(|l| l.src.ty != "PixelInput" && l.dst.ty != "PixelInput");
            self.base = Some(Arc::new(part));
        }
        Some(graph::Instance { parent: BASE_GRAPH.to_string(), graph: self.base.clone()?, custom: HashMap::new() })
    }

    /// A material put together around `template`, after the engine's own pixel work (`base_pixel`).
    pub fn compose(&mut self, material: &Material, template: &str, loader: &mut Loader<'_>) -> Result<Composed, Problem> {
        let mut material = material.clone();
        if let Some(base) = self.base_pixel(loader) {
            material.instances.insert(0, base);
        }
        let includes = &mut self.includes;
        let mut include = |p: &str| includes.entry(p.to_ascii_lowercase()).or_insert_with(|| text(p, loader).map(|t| compose::portable(&t))).clone();
        compose::compose(&material, Sources { library: &self.library, common: &self.common, samplers: &self.samplers, include: &mut include }, template)
    }
}

/// A material compiled for drawing particles: its two shaders, what they bind, and the values to bind.
#[derive(Debug)]
pub struct Built {
    pub path: String,
    pub vertex: String,
    /// The vertex shader for a model particle, or why there is none.
    pub mesh: Result<String, String>,
    pub pixel: String,
    /// What either shader binds, each once.
    pub bindings: Vec<compile::Binding>,
    pub slots: Vec<[u32; 4]>,
    pub textures: Vec<compose::Texture>,
    pub luts: Vec<[f32; compose::LUT]>,
    /// How many particles each group of its emitter holds, as `particles_emitter_data` tells the engine's
    /// `ParticleGroupSize`: 1 unless built for an emitter of groups (`build_model`).
    pub group: u32,
}

/// A look's compiled shader, compared by which one it is.
#[derive(Debug, Clone)]
pub struct Shader(pub Arc<Built>);

impl PartialEq for Shader {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Whether materials are compiled as they load, to be drawn by their own shaders where they can be. Off until an app
/// turns it on, since compiling takes a while for each material.
pub static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

struct Cache {
    shaders: Option<Shaders>,
    tried: bool,
    built: HashMap<String, Result<Arc<Built>, String>>,
}

static CACHE: std::sync::LazyLock<std::sync::Mutex<Cache>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(Cache { shaders: None, tried: false, built: HashMap::new() }));

/// Why the material at `path` is drawn without its own shader, once it was tried.
pub fn problem(path: &str) -> Option<String> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.built.get(&path.to_ascii_lowercase()).and_then(|b| b.as_ref().err().cloned())
}

/// The material at `path` compiled for drawing particles, once per path for the run of the program; `None` when the
/// game ships no library or the material does not compile, so its look is drawn as before.
pub fn build(path: &str, loader: &mut Loader<'_>) -> Option<Arc<Built>> {
    let key = path.to_ascii_lowercase();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = cache.built.get(&key) {
        return known.as_ref().ok().cloned();
    }
    if !cache.tried {
        cache.tried = true;
        cache.shaders = Shaders::load(loader);
    }
    let built = match cache.shaders.as_mut() {
        Some(shaders) => build_with(shaders, path, loader).map(Arc::new),
        None => Err("the game ships no shader library".to_string()),
    };
    if let Err(why) = &built {
        eprintln!("{path}: not compiled from its graphs: {why}");
    }
    cache.built.insert(key, built.clone());
    built.ok()
}

/// The engine's particle graphs' folder.
const ENGINE_GRAPHS: &str = "Metadata/EngineGraphs/GpuParticles/";

/// The engine's `face_lock` names in its enum's order; `None` is nought.
pub const FACES: [&str; 38] = [
    "None", "Camera", "Camera_Z", "Camera_Fixed", "Camera_Velocity", "Camera_Emitter", "Camera_Along", "Velocity", "Velocity_Fixed",
    "Velocity_Camera", "Emitter", "Emitter_Fixed", "Emitter_Camera", "EmitterShape", "EmitterShape_Fixed", "EmitterShape_Camera", "Along",
    "Along_Fixed", "Along_Camera", "X", "X_Fixed", "Y", "Y_Fixed", "Z", "Z_Fixed", "Z_Camera", "Z_Velocity", "Z_Emitter", "Z_Along", "Old_X",
    "Old_Y", "Old_Along_Camera", "Old_Camera_Along", "Old_Camera_Emitter", "Old_Camera_Velocity", "Old_Emitter_Camera", "Old_EmitterShape_Camera",
    "Old_Velocity_Camera",
];

/// Whether a pass of this face is turned and sized by `render_transform.fxgraph`: the first four faces, and those from
/// there on whose own graph only turns the particle. The rest place the vertex themselves.
pub fn takes_transform(face: &str) -> bool {
    const TURNED_ONLY: [&str; 20] = [
        "Velocity", "Velocity_Fixed", "Emitter", "Emitter_Fixed", "EmitterShape", "EmitterShape_Fixed", "Along", "Along_Fixed", "X", "X_Fixed", "Y",
        "Y_Fixed", "Z", "Z_Fixed", "Z_Camera", "Z_Velocity", "Z_Emitter", "Z_Along", "Old_X", "Old_Y",
    ];
    FACES.iter().position(|f| *f == face).is_none_or(|at| at < 4) || TURNED_ONLY.contains(&face)
}

/// The engine graphs that place a model particle of a pass with this face before its material runs, in the engine's
/// order: the face's own graph, then `render_transform` where the face takes it. (The engine's graphs before them,
/// which read its own particle buffers, are stood in for by the template.)
pub fn placing_graphs(face: &str) -> Vec<String> {
    grouped_placing_graphs(face, 1)
}

/// `placing_graphs`, then `render_group_N` for particles drawn `group` at a time (N the group size rounded up to a
/// power of two, as the composer takes it; it defines PARTICLE_GROUP_SIZE for the graphs that read a group).
pub fn grouped_placing_graphs(face: &str, group: u32) -> Vec<String> {
    let mut out = Vec::new();
    if face != "None" {
        out.push(format!("{ENGINE_GRAPHS}face_{}.fxgraph", face.to_ascii_lowercase()));
    }
    if takes_transform(face) {
        out.push(format!("{ENGINE_GRAPHS}render_transform.fxgraph"));
    }
    if (2..=64).contains(&group) {
        out.push(format!("{ENGINE_GRAPHS}render_group_{}.fxgraph", group.next_power_of_two()));
    }
    out
}

/// The material at `path` compiled for drawing model particles of a pass with face `face`: its model vertex shader
/// leaves the placing to the engine's graphs, put before the material's. `None` as for `build`.
pub fn build_model(path: &str, face: &str, group: u32, loader: &mut Loader<'_>) -> Option<Arc<Built>> {
    let key = format!("{}|model {} group {group}", path.to_ascii_lowercase(), face.to_ascii_lowercase());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = cache.built.get(&key) {
        return known.as_ref().ok().cloned();
    }
    if !cache.tried {
        cache.tried = true;
        cache.shaders = Shaders::load(loader);
    }
    let built = match cache.shaders.as_mut() {
        Some(shaders) => build_placed(shaders, path, &grouped_placing_graphs(face, group), loader).map(|b| Arc::new(Built { group: group.max(1), ..b })),
        None => Err("the game ships no shader library".to_string()),
    };
    if let Err(why) = &built {
        eprintln!("{path}: its model particles ({face}) not compiled from the engine's graphs: {why}");
    }
    cache.built.insert(key, built.clone());
    built.ok()
}

fn build_with(shaders: &mut Shaders, path: &str, loader: &mut Loader<'_>) -> Result<Built, String> {
    build_placed(shaders, path, &[], loader)
}

/// `path`'s material after the engine graphs `engine`, which place the vertex when there are any.
fn build_placed(shaders: &mut Shaders, path: &str, engine: &[String], loader: &mut Loader<'_>) -> Result<Built, String> {
    let mut material = shaders.material(path, loader).ok_or("no material")?;
    let mut placing = Vec::new();
    for g in engine {
        let graph = shaders.graph(g, loader).ok_or_else(|| format!("the engine graph {g} is not in the index"))?;
        placing.push(graph::Instance { parent: g.clone(), graph, custom: HashMap::new() });
    }
    let template = if engine.is_empty() { template::RENDER.to_string() } else { format!("#define PE_ENGINE_PLACES\n{}", template::RENDER) };
    // `PE_SKIP_GRAPHS`: graphs of the material left out, by words of their paths, to look into what each one does.
    if let Ok(skip) = std::env::var("PE_SKIP_GRAPHS") {
        let words: Vec<String> = skip.split(',').map(|w| w.trim().to_ascii_lowercase()).filter(|w| !w.is_empty()).collect();
        material.instances.retain(|i| !words.iter().any(|w| i.parent.to_ascii_lowercase().contains(w)));
    }
    placing.append(&mut material.instances);
    material.instances = placing;
    let composed = shaders.compose(&material, &template, loader).map_err(|e| e.to_string())?;
    let vertex = compile::compile(&composed.hlsl, compile::Stage::Vertex, "vs_main")?;
    let pixel = compile::compile(&composed.hlsl, compile::Stage::Pixel, "ps_main")?;
    let mesh = compile::compile(&composed.hlsl, compile::Stage::Vertex, "vs_mesh");
    let mut bindings = vertex.bindings.clone();
    for b in pixel.bindings.into_iter().chain(mesh.as_ref().map(|m| m.bindings.clone()).unwrap_or_default()) {
        if !bindings.iter().any(|v| v.group == b.group && v.binding == b.binding) {
            bindings.push(b);
        }
    }
    bindings.sort_by_key(|b| (b.group, b.binding));
    Ok(Built { path: path.to_string(), vertex: vertex.wgsl, mesh: mesh.map(|m| m.wgsl), pixel: pixel.wgsl, bindings, slots: composed.slots, textures: composed.textures, luts: composed.luts, group: 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fireball's four materials, put together and compiled as the game's own shaders. Writes each shader to `FX_OUT`
    /// when it is set, to read what went wrong.
    #[test]
    #[ignore]
    fn fireball_materials_compile_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| {
            crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()))
        };
        let mut shaders = Shaders::load(&mut loader).expect("the game's shader library");
        let out = std::env::var("FX_OUT").ok();
        let mut failed = Vec::new();
        let paths = ["head", "ember", "flames", "distortion"].map(|part| (part.to_string(), format!("Art/particles/fire_fireball/tex/projectile/{part}_render.mat")));
        let surge = ("surge".to_string(), "Art/particles/spell_surges/MAT/surgeWaveFIRE_Render.mat".to_string());
        for (part, path) in paths.into_iter().chain([surge]) {
            let material = shaders.material(&path, &mut loader).expect("the material");
            let composed = match shaders.compose(&material, template::RENDER, &mut loader) {
                Ok(c) => c,
                Err(e) => {
                    failed.push(format!("{part}: {e}"));
                    continue;
                }
            };
            if let Some(dir) = &out {
                std::fs::write(format!("{dir}/{part}.hlsl"), &composed.hlsl).unwrap();
            }
            for (stage, entry) in [(compile::Stage::Vertex, "vs_main"), (compile::Stage::Vertex, "vs_mesh"), (compile::Stage::Pixel, "ps_main")] {
                match compile::compile(&composed.hlsl, stage, entry) {
                    Ok(c) => {
                        println!("{part} {entry}: {} lines of WGSL, {} bindings {:?}", c.wgsl.lines().count(), c.bindings.len(), c.bindings.iter().map(|b| (&b.name, b.group, b.binding)).collect::<Vec<_>>());
                        if let Some(dir) = &out {
                            std::fs::write(format!("{dir}/{part}_{entry}.wgsl"), &c.wgsl).unwrap();
                        }
                    }
                    Err(e) => failed.push(format!("{part} {entry}: {}", e.lines().take(12).collect::<Vec<_>>().join("\n"))),
                }
            }
            println!("{part}: {} slots, {} textures {:?}, {} curves, {} handed over, blend {:?}, unlit {}", composed.slots.len(), composed.textures.len(), composed.textures.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), composed.luts.len(), composed.varyings, composed.blend, composed.unlit);
        }
        assert!(failed.is_empty(), "{}", failed.join("\n\n"));
    }

    #[test]
    fn the_engines_placing_graphs_follow_its_faces() {
        assert_eq!(placing_graphs("Along"), vec!["Metadata/EngineGraphs/GpuParticles/face_along.fxgraph", "Metadata/EngineGraphs/GpuParticles/render_transform.fxgraph"]);
        assert_eq!(placing_graphs("None"), vec!["Metadata/EngineGraphs/GpuParticles/render_transform.fxgraph"]);
        // A face whose own graph places the vertex is not transformed again.
        assert_eq!(placing_graphs("Camera_Velocity"), vec!["Metadata/EngineGraphs/GpuParticles/face_camera_velocity.fxgraph"]);
        assert!(takes_transform("Camera_Fixed") && takes_transform("Z_Along") && !takes_transform("Old_Velocity_Camera"));
    }

    /// The surge's cone, a model particle facing `Along`, compiled with the engine's graphs placing it. Writes the
    /// shader to `FX_OUT` when it is set.
    #[test]
    #[ignore]
    fn a_model_particle_is_placed_by_the_engines_graphs_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| {
            crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()))
        };
        let mut shaders = Shaders::load(&mut loader).expect("the game's shader library");
        let built = build_placed(&mut shaders, "Art/particles/spell_surges/MAT/surgeWaveFIRE_Render.mat", &placing_graphs("Along"), &mut loader).expect("compiled");
        let mesh = built.mesh.expect("a model vertex shader");
        if let Ok(dir) = std::env::var("FX_OUT") {
            std::fs::write(format!("{dir}/surge_placed_vs_mesh.wgsl"), &mesh).unwrap();
        }
        println!("{} lines; {} slots", mesh.lines().count(), built.slots.len());
    }

    /// Every GPU emitter's render material the game's `.pet` files name, compiled as the preview draws it: a model
    /// emitter's with the engine's placing graphs for its face. Writes `.cache/survey/materials.txt`, the failures
    /// grouped by their first line. `SURVEY` limits it to paths holding any of its comma words, `SURVEY_LIMIT` to that
    /// many materials. `cargo test --release --bin player-effects -- --ignored every_effect_material_compiles_real_data --nocapture`
    #[test]
    #[ignore]
    fn every_effect_material_compiles_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| {
            crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()))
        };
        let words: Vec<String> = std::env::var("SURVEY").map(|v| v.split(',').map(|w| w.trim().to_ascii_lowercase()).filter(|w| !w.is_empty()).collect()).unwrap_or_default();
        let limit: usize = std::env::var("SURVEY_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".cache/survey");
        std::fs::create_dir_all(&dir).unwrap();
        // What each .pet's GPU emitters draw, read once and kept: reading every effect file takes minutes.
        let listed = dir.join("pet_passes.json");
        let passes: Vec<(String, String, String, bool)> = match std::fs::read_to_string(&listed).ok().and_then(|t| serde_json::from_str(&t).ok()) {
            Some(known) => known,
            None => {
                let mut out = Vec::new();
                let mut pets: Vec<String> = index.files.values().map(|f| f.path.clone()).filter(|p| p.to_ascii_lowercase().ends_with(".pet")).collect();
                pets.sort();
                for pet in &pets {
                    let Some(bytes) = loader(pet) else { continue };
                    let text = crate::parsers::utils::decode_text_lossy(&bytes);
                    let Some(json) = text.find('{').and_then(|at| serde_json::from_str::<Value>(&text[at..]).ok()) else { continue };
                    for e in json.get("gpu_emitters").and_then(Value::as_array).into_iter().flatten() {
                        let model = e.get("particle_mesh").and_then(Value::as_str).is_some_and(|m| !m.is_empty());
                        for pass in e.get("render_passes").and_then(Value::as_array).into_iter().flatten() {
                            let Some(mat) = pass.get("render_material").and_then(Value::as_str).filter(|m| !m.is_empty()) else { continue };
                            let face = crate::ui::effects::spec::pass_face_lock(pass, e).unwrap_or("None");
                            out.push((pet.clone(), crate::ui::links::normalize(mat), face.to_string(), model));
                        }
                    }
                }
                std::fs::write(&listed, serde_json::to_string(&out).unwrap()).unwrap();
                out
            }
        };
        // (material, face, model) -> the effects that draw it so.
        let mut wanted: std::collections::BTreeMap<(String, String, bool), Vec<String>> = Default::default();
        for (pet, mat, face, model) in &passes {
            let key = (mat.clone(), if *model { face.clone() } else { String::new() }, *model);
            if words.is_empty() || words.iter().any(|w| key.0.to_ascii_lowercase().contains(w) || pet.to_ascii_lowercase().contains(w)) {
                wanted.entry(key).or_default().push(pet.clone());
            }
        }
        let pets: std::collections::BTreeSet<&String> = passes.iter().map(|p| &p.0).collect();
        println!("{} effect files, {} materials drawn ({} as models)", pets.len(), wanted.len(), wanted.keys().filter(|k| k.2).count());
        let mut shaders = Shaders::load(&mut loader).expect("the game's shader library");
        let mut failed: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        let (mut done, mut good) = (0, 0);
        let started = std::time::Instant::now();
        for ((mat, face, model), users) in wanted.iter().take(limit) {
            done += 1;
            let built = if *model { build_placed(&mut shaders, mat, &placing_graphs(face), &mut loader) } else { build_with(&mut shaders, mat, &mut loader) };
            match built {
                Ok(b) if *model && b.mesh.is_err() => failed.entry(format!("model shader: {}", b.mesh.err().unwrap().lines().next().unwrap_or(""))).or_default().push(format!("{mat} ({face}) in {}", users[0])),
                Ok(_) => good += 1,
                Err(why) => {
                    // Group by the message without its numbers and names in quotes.
                    let first = why.lines().find(|l| l.contains("error") || l.contains("ERROR")).unwrap_or_else(|| why.lines().next().unwrap_or("")).to_string();
                    let group: String = first.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
                    failed.entry(group).or_default().push(format!("{mat}{} in {}", if *model { format!(" ({face})") } else { String::new() }, users[0]));
                }
            }
            if done % 200 == 0 {
                println!("{done} tried, {good} compiled, {:.0} s", started.elapsed().as_secs_f64());
            }
        }
        let mut groups: Vec<(&String, &Vec<String>)> = failed.iter().collect();
        groups.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
        let mut report = format!("{done} materials tried, {good} compiled, {:.0} s\n\n", started.elapsed().as_secs_f64());
        for (why, who) in &groups {
            report += &format!("{} x {why}\n", who.len());
            for w in who.iter().take(5) {
                report += &format!("    {w}\n");
            }
        }
        std::fs::write(dir.join("materials.txt"), &report).unwrap();
        println!("{}", report.lines().take(60).collect::<Vec<_>>().join("\n"));
    }

    /// One material composed and compiled, its HLSL and the compiler's words written to `.cache/survey/<name>.hlsl`
    /// and `.txt`: `MAT` the material, `FACE` a model pass's face (none for cards), `GROUP` its group size.
    #[test]
    #[ignore]
    fn dump_material_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut loader = |p: &str| {
            crate::bundles::extract::find_file_info_by_path(&index, p).and_then(|f| crate::bundles::extract::extract_bundle_file_sync(f, &index, reader.as_ref(), steam.as_ref()))
        };
        let path = std::env::var("MAT").expect("MAT");
        let mut shaders = Shaders::load(&mut loader).expect("the game's shader library");
        let mut material = shaders.material(&path, &mut loader).expect("the material");
        let face = std::env::var("FACE").ok();
        for (k, i) in material.instances.iter().enumerate() {
            println!("graph {k}: {}", i.parent);
        }
        // `SKIP`: the material's graphs left out, by their numbers in the list above.
        if let Ok(skip) = std::env::var("SKIP") {
            let gone: Vec<usize> = skip.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            let mut k = 0;
            material.instances.retain(|_| {
                k += 1;
                !gone.contains(&(k - 1))
            });
        }
        let mut template = template::RENDER.to_string();
        if let Some(face) = &face {
            let mut placing = Vec::new();
            // `GROUP`: the emitter's group size, for a pass drawn a group at a time.
            let group = std::env::var("GROUP").ok().and_then(|g| g.parse().ok()).unwrap_or(1);
            for g in grouped_placing_graphs(face, group) {
                let graph = shaders.graph(&g, &mut loader).expect("engine graph");
                placing.push(graph::Instance { parent: g.clone(), graph, custom: HashMap::new() });
            }
            placing.append(&mut material.instances);
            material.instances = placing;
            template = format!("#define PE_ENGINE_PLACES\n{template}");
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".cache/survey");
        std::fs::create_dir_all(&dir).unwrap();
        let name = path.rsplit('/').next().unwrap().trim_end_matches(".mat").to_string();
        let mut said = String::new();
        match shaders.compose(&material, &template, &mut loader) {
            Err(e) => said += &format!("compose: {e}\n"),
            Ok(c) => {
                std::fs::write(dir.join(format!("{name}.hlsl")), &c.hlsl).unwrap();
                for (k, slot) in c.slots.iter().enumerate() {
                    said += &format!("slot {k}: {:?}\n", slot.map(f32::from_bits));
                }
                for (stage, entry) in [(compile::Stage::Vertex, "vs_main"), (compile::Stage::Vertex, "vs_mesh"), (compile::Stage::Pixel, "ps_main")] {
                    match compile::compile(&c.hlsl, stage, entry) {
                        Ok(out) => {
                            std::fs::write(dir.join(format!("{name}.{entry}.wgsl")), &out.wgsl).unwrap();
                            said += &format!("{entry}: compiled\n")
                        }
                        Err(e) => said += &format!("{entry}: {e}\n"),
                    }
                }
            }
        }
        std::fs::write(dir.join(format!("{name}.txt")), &said).unwrap();
        println!("{said}");
    }
}

