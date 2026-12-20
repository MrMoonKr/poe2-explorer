//! Effect materials compiled from the game's own shader graphs: each material's `.fxgraph` nodes put together with the
//! node library the game ships (`shaders/renderer/**/*.ffx`) into one HLSL shader, as the game's shader builder does,
//! then made into WGSL. The game's code is read from the installed game each time and never kept in this program.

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
}

impl Shaders {
    /// The library from the installed game, or `None` when it does not ship one.
    pub fn load(loader: &mut Loader<'_>) -> Option<Self> {
        let files: Vec<(String, String)> = LIBRARY.iter().filter_map(|p| Some((p.to_string(), text(p, loader)?))).collect();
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

    /// A material put together around `template`.
    pub fn compose(&mut self, material: &Material, template: &str, loader: &mut Loader<'_>) -> Result<Composed, Problem> {
        let includes = &mut self.includes;
        let mut include = |p: &str| includes.entry(p.to_ascii_lowercase()).or_insert_with(|| text(p, loader)).clone();
        compose::compose(material, Sources { library: &self.library, common: &self.common, samplers: &self.samplers, include: &mut include }, template)
    }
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
        for part in ["head", "ember", "flames", "distortion"] {
            let path = format!("Art/particles/fire_fireball/tex/projectile/{part}_render.mat");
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
            for (stage, entry) in [(compile::Stage::Vertex, "vs_main"), (compile::Stage::Pixel, "ps_main")] {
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
}
