//! `.env` environment settings: the light, the environment cubes and the camera's exposure an area is drawn with.
//!
//! The file is JSON (sometimes behind a header line). Only what the renderer uses is read; every value has the
//! default the game's own blank environment would give when its key is left out.

use serde_json::Value;

/// What an area's `.env` says about how it is lit and shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub world: super::world_env::Environment,
    pub table: Option<std::sync::Arc<ColourTable>>,
    pub grade: f32,
    pub show_backdrop: bool,
    pub local_gain: f32,
    pub fog_enabled: bool,
    pub rain: [f32; 3],
    pub particle: Option<String>,
    pub dof: DepthOfField,
    /// The directional light's colour times its multiplier, in linear light.
    pub light: [f32; 3],
    /// The directional light's angles: `theta` around the up axis, `phi` from straight down (+z), so a light above the
    /// ground has `phi` past a quarter turn. Real files keep `phi` near 2 (25 to 48 degrees above the horizon) and turn
    /// `theta` all the way round, which is what tells the two apart.
    pub phi: f32,
    pub theta: f32,
    pub shadows: bool,
    /// The environment cubes the ambient and reflected light come from, and how bright they are.
    pub diffuse_cube: Option<String>,
    pub specular_cube: Option<String>,
    pub env_brightness: f32,
    /// How much of the directional light also comes back from the environment.
    pub direct_light_env_ratio: f32,
    /// The turn of the cubes around the up axis.
    pub cube_turn: f32,
    /// What the picture is multiplied by before it is shown.
    pub exposure: f32,
    /// The colour-grading table the area's picture is put through.
    pub grading: Option<String>,
    /// The power the ambient occlusion is raised to (`global_illumination.ambient_occlusion_power`; the game's shader
    /// raises it to 3 and so does every file that names it near that).
    pub occlusion_power: f32,
    /// The bloom's cutoff (`post_processing.hdr_bloom_cutoff`, BloomCutoff's cutoff): nought where the file names none,
    /// the engine's default as immo-poe read it from the engine's key table.
    pub bloom_cutoff: f32,
    /// BloomGather's weight_mult (`post_processing.hdr_bloom_radius`): how much each wider level weighs over the one
    /// before; one where the file names none (the engine's default, and measured in a hideout's gather).
    pub bloom_radius: f32,
    /// What the picture is multiplied by before the bloom is added.
    pub original_intensity: f32,
    /// The light the game carries with the player (`player_light`): its colour times its intensity.
    pub player_light: [f32; 3],
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            world: {
                let mut world = super::world_env::Environment::default();
                world.clouds.intensity = 0.;
                world
            },
            table: None,
            grade: 1.0,
            show_backdrop: true,
            local_gain: 1.0,
            fog_enabled: false,
            rain: [0., 1., 0.],
            particle: None,
            dof: DepthOfField::default(),
            light: [0.0; 3],
            phi: 0.0,
            theta: 0.0,
            shadows: false,
            diffuse_cube: None,
            specular_cube: None,
            env_brightness: 1.0,
            direct_light_env_ratio: 0.0,
            cube_turn: 0.0,
            exposure: 1.0,
            grading: None,
            occlusion_power: 3.0,
            bloom_cutoff: 0.0,
            bloom_radius: 1.0,
            original_intensity: 1.0,
            player_light: [0.0; 3],
        }
    }
}

fn float(v: Option<&Value>, default: f32) -> f32 {
    v.and_then(Value::as_f64).map_or(default, |f| f as f32)
}

fn colour(v: Option<&Value>) -> Option<[f32; 3]> {
    let a = v?.as_array()?;
    let c = |i: usize| a.get(i).and_then(Value::as_f64).map(|f| f as f32);
    Some([c(0)?, c(1)?, c(2)?])
}

fn path(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub struct DepthOfField {
    pub enabled: bool,
    pub focus: f32,
    pub range: f32,
    pub blur: [f32; 2],
    pub transition: [f32; 2],
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self { enabled: false, focus: 300., range: 50., blur: [4.; 2], transition: [300.; 2] }
    }
}

pub(super) fn document(text: &str) -> Result<Value, String> {
    let body = super::utils::split_json_body(text).map_or(text, |(_, body)| body);
    let doc: Value = serde_json::from_str(body).or_else(|_| serde_json::from_str(&super::utils::remove_trailing_commas(body))).map_err(|e| e.to_string())?;
    doc.is_object().then_some(doc).ok_or_else(|| "expected an ENV object".into())
}

impl Environment {
    pub fn parse(text: &str) -> Option<Self> {
        let doc = document(text).ok()?;
        let mut env = Self { world: super::world_env::from_document(&doc), ..Self::default() };
        env.fog_enabled = doc.get("screenspace_fog").is_some();
        if doc.get("clouds").is_none() {
            env.world.clouds.intensity = 0.0;
        }
        let rain = &doc["rain"];
        env.rain = [float(rain.get("rain_intensity"), 0.), float(rain.get("rain_amount"), 1.), float(rain.get("rain_hor_angle"), 0.)];
        env.particle = path(doc.pointer("/area/global_particle_effect"));
        let post = &doc["post_processing"];
        env.dof = DepthOfField {
            enabled: post["dof_enabled"].as_bool().unwrap_or(false),
            focus: float(post.get("dof_focus_distance"), 300.),
            range: float(post.get("dof_focus_range"), 50.),
            blur: ["dof_blur_foreground_scale", "dof_blur_scale"].map(|k| float(post.get(k), 4.)),
            transition: ["dof_transition_foreground", "dof_transition_background"].map(|k| float(post.get(k), 300.)),
        };
        if let Some(light) = doc.get("directional_light") {
            env.light = env.world.sun;
            env.phi = float(light.get("phi"), 0.0);
            env.theta = float(light.get("theta"), 0.0);
            env.shadows = light.get("shadows_enabled").and_then(Value::as_bool).unwrap_or(false);
        }
        env.diffuse_cube = env.world.diffuse_cube.clone();
        env.specular_cube = env.world.specular_cube.clone();
        env.env_brightness = env.world.sky;
        env.direct_light_env_ratio = env.world.sky_per_light;
        env.cube_turn = env.world.cube_angles[0];
        if let Some(player) = doc.get("player_light") {
            let intensity = float(player.get("intensity"), 1.0);
            env.player_light = colour(player.get("colour")).unwrap_or([1.0; 3]).map(|c| c * intensity);
        }
        env.exposure = float(doc.pointer("/camera/exposure"), 1.0);
        env.grading = env.world.colour_table.clone();
        env.occlusion_power = float(doc.pointer("/global_illumination/ambient_occlusion_power"), env.occlusion_power);
        if let Some(post) = doc.get("post_processing") {
            env.bloom_cutoff = float(post.get("hdr_bloom_cutoff"), env.bloom_cutoff);
            env.bloom_radius = float(post.get("hdr_bloom_radius"), env.bloom_radius);
            env.original_intensity = float(post.get("original_intensity"), env.original_intensity);
        }
        Some(env)
    }

    /// BloomCutoff's intensity. As immo-poe read it in the engine's code, the renderer sets it to `camera.exposure * 0.3`
    /// as the environment is handed over, and multiplies it by the player's bloom_strength option (1 by default) at the
    /// bloom pass. `post_processing.hdr_bloom_intensity` is never read.
    pub fn bloom_intensity(&self) -> f32 {
        self.exposure * 0.3
    }

    /// The direction toward the light, with up being -z as in every room.
    pub fn toward_light(&self) -> [f32; 3] {
        let (sp, cp) = self.phi.sin_cos();
        let (st, ct) = self.theta.sin_cos();
        [sp * ct, sp * st, cp]
    }
}

/// The `.env` an area is drawn with: through the game's tables when the schema is at hand (the hideout's hash is a
/// world area's `HASH16`, whose `Environment` names the file), else by the hideout folder's name.
pub fn environment_path(hash: Option<u16>, folder: &str, schema: Option<&crate::dat::schema::Schema>, one: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    if let (Some(hash), Some(schema)) = (hash, schema) {
        let source = |p: &str| one(p);
        let reader = crate::dat::relational::RelationalReader::new(&source, schema, true);
        if let Some(areas) = reader.table("WorldAreas") {
            let found = areas.rows().find(|row| row.opt_int("HASH16") == Some(hash as i64)).and_then(|row| reader.deref(row, "Environment"));
            if let Some(env) = found {
                let file = env.row().string("Base_ENVFile");
                if !file.trim().is_empty() {
                    return Some(file.trim().to_string());
                }
            }
        }
    }
    let folder = folder.to_ascii_lowercase();
    [format!("hideout{folder}.env"), format!("{folder}hideout.env"), format!("{folder}.env")]
        .into_iter()
        .map(|name| format!("metadata/environmentsettings/{name}"))
        .find(|p| one(p).is_some())
}

/// The `.env` a level is drawn with: the first world area whose `Topologies` hold a topology drawn from the `.dgr` at `graph`.
pub fn level_environment_path(graph: &str, schema: &crate::dat::schema::Schema, one: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    let source = |p: &str| one(p);
    let reader = crate::dat::relational::RelationalReader::new(&source, schema, true);
    let topologies = reader.table("Topologies")?;
    let drawn: Vec<usize> =
        topologies.rows().enumerate().filter(|(_, row)| row.str("DGRFile").trim().eq_ignore_ascii_case(graph.trim())).map(|(i, _)| i).collect();
    if drawn.is_empty() {
        return None;
    }
    let areas = reader.table("WorldAreas")?;
    let col = areas.pick(&["Topologies", "TopologiesKeys"])?;
    let found = areas.rows().filter(|row| row.list_keys(col).iter().any(|k| drawn.contains(k))).find_map(|row| {
        let file = reader.deref(row, "Environment")?.row().string("Base_ENVFile");
        Some(file.trim().to_string()).filter(|f| !f.is_empty())
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_document_preserves_renderer_defaults_and_optional_effects() {
        let text = r#"version 3
        {"environment_mapping":{"vert_angle":1.25,},"rain":{"rain_intensity":1.5},
         "post_processing":{"dof_enabled":true,"dof_focus_distance":175.5},}"#;
        let e = Environment::parse(text).unwrap();
        let world = super::super::world_env::parse(text).unwrap();
        assert_eq!(e.world.cube_angles, world.cube_angles);
        assert_eq!(e.world.cube_angles[1], 1.25);
        assert!(e.dof.enabled && e.dof.focus == 175.5);
        assert_eq!(e.rain[0], 1.5);
        assert!(!e.shadows && world.shadows);
        assert!(!e.fog_enabled);
        assert!(Environment::parse("[]").is_none());
    }

    #[test]
    fn environment_accepts_trailing_commas_in_nested_objects() {
        let env = Environment::parse(r#"{"directional_light":{"multiplier":2.0,},"camera":{"exposure":1.4,}}"#).unwrap();
        assert_eq!(env.light, [2.0; 3]);
        assert_eq!(env.exposure, 1.4);
    }

    #[test]
    fn an_environment_reads_its_light_cubes_and_exposure() {
        let text = r#"{
          "directional_light": { "shadows_enabled": true, "colour": [0.5, 0.25, 0.125], "multiplier": 4.0, "phi": 2.0, "theta": 0.5 },
          "environment_mapping": { "diffuse_cube": "Art/a_diffuse.dds", "specular_cube": "", "env_brightness": 0.3, "hor_angle": 1.57 },
          "camera": { "exposure": 1.25 },
          "post_transform": { "texture": "Metadata/x.env.post.dds" },
          "post_processing": { "hdr_bloom_cutoff": 0.2, "hdr_bloom_radius": 1.5 },
          "player_light": { "colour": [1.0, 0.5, 0.25], "intensity": 2.0 }
        }"#;
        let env = Environment::parse(text).unwrap();
        assert_eq!(env.light, [2.0, 1.0, 0.5]);
        assert!(env.shadows);
        assert_eq!(env.diffuse_cube.as_deref(), Some("Art/a_diffuse.dds"));
        assert_eq!(env.specular_cube, None);
        assert_eq!((env.env_brightness, env.exposure, env.cube_turn), (0.3, 1.25, 1.57));
        assert_eq!(env.grading.as_deref(), Some("Metadata/x.env.post.dds"));
        assert_eq!((env.bloom_cutoff, env.bloom_radius, env.occlusion_power), (0.2, 1.5, 3.0));
        assert!((env.bloom_intensity() - 1.25 * 0.3).abs() < 1e-6);
        assert_eq!(env.player_light, [2.0, 1.0, 0.5]);
        let up = env.toward_light();
        assert!(up[2] < 0.0 && (up.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(Environment::parse("{}").unwrap(), Environment::default());
    }

    /// Every `.env` of the install reads, and its values are told in sums, so the angle and brightness ranges show.
    #[test]
    #[ignore = "needs the game files"]
    fn environments_real_data() {
        let (reader, steam, index) = crate::parsers::real_install();
        let mut paths: Vec<String> =
            index.files.values().map(|f| f.path.clone()).filter(|p| p.starts_with("metadata/environmentsettings/") && p.ends_with(".env")).collect();
        paths.sort();
        let files = crate::bundles::extract::extract_many(&paths, &index, reader.as_ref(), steam.as_ref());
        let mut envs = Vec::new();
        for (path, bytes) in paths.iter().zip(files) {
            let Some(bytes) = bytes else { continue };
            match Environment::parse(&crate::parsers::utils::decode_text_lossy(&bytes)) {
                Some(env) => envs.push((path.clone(), env)),
                None => println!("unread: {path}"),
            }
        }
        let spread = |mut values: Vec<f32>| {
            values.sort_by(f32::total_cmp);
            let at = |q: f32| values.get(((values.len() as f32 - 1.0) * q) as usize).copied().unwrap_or(f32::NAN);
            format!("least {:.3}, quartiles {:.3} {:.3} {:.3}, most {:.3}", at(0.0), at(0.25), at(0.5), at(0.75), at(1.0))
        };
        println!("{} of {} read", envs.len(), paths.len());
        println!("theta: {}", spread(envs.iter().map(|(_, e)| e.theta).collect()));
        println!("phi: {}", spread(envs.iter().map(|(_, e)| e.phi).collect()));
        println!("light brightness: {}", spread(envs.iter().map(|(_, e)| e.light.iter().sum::<f32>() / 3.0).collect()));
        println!("env brightness: {}", spread(envs.iter().map(|(_, e)| e.env_brightness).collect()));
        println!("exposure: {}", spread(envs.iter().map(|(_, e)| e.exposure).collect()));
        println!(
            "with a diffuse cube {}, a specular cube {}, grading {}",
            envs.iter().filter(|(_, e)| e.diffuse_cube.is_some()).count(),
            envs.iter().filter(|(_, e)| e.specular_cube.is_some()).count(),
            envs.iter().filter(|(_, e)| e.grading.is_some()).count()
        );
        for (path, env) in envs.iter().filter(|(p, _)| p.contains("hideout")).take(12) {
            println!(
                "{path}: theta {:.2} phi {:.2} light {:?} env {:.2} exposure {:.2} {:?}",
                env.theta, env.phi, env.light, env.env_brightness, env.exposure, env.diffuse_cube
            );
        }
        assert!(envs.len() * 10 >= paths.len() * 9);
    }
}

/// An area's colour table: a cube of colours the finished picture is looked up in, red across, green down and blue deep.
#[derive(Debug, Clone, PartialEq)]
pub struct ColourTable {
    pub side: usize,
    /// Red, green, blue and alpha bytes, sRGB-encoded, red changing fastest.
    pub texels: Vec<u8>,
}

impl ColourTable {
    /// The table in a `.post.dds`: a volume of four-byte texels, red or blue in the low byte.
    pub fn from_dds(bytes: &[u8]) -> Result<Self, String> {
        let at = bytes.windows(4).take(64).position(|w| w == b"DDS ").ok_or("not a DDS file")?;
        let dds = &bytes[at..];
        let word = |offset: usize| dds.get(offset..offset + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or("the DDS header is cut short");
        let (height, width, depth) = (word(12)? as usize, word(16)? as usize, word(24)? as usize);
        let masks = [word(92)?, word(96)?, word(100)?];
        let blue_first = match masks {
            [0xff, 0xff00, 0xff_0000] => false,
            [0xff_0000, 0xff00, 0xff] => true,
            _ => return Err(format!("not a table of four-byte colours: masks {masks:x?}")),
        };
        if word(88)? != 32 {
            return Err(format!("not a table of four-byte colours: {} bits", word(88)?));
        }
        if width == 0 || width > 256 || width != height || width != depth {
            return Err(format!("not a cube of colours: {width}×{height}×{depth}"));
        }
        let mut texels = dds.get(128..128 + width * width * width * 4).ok_or("the table holds fewer colours than its size says")?.to_vec();
        if blue_first {
            texels.as_chunks_mut::<4>().0.iter_mut().for_each(|texel| texel.swap(0, 2));
        }
        Ok(ColourTable { side: width, texels })
    }
}
