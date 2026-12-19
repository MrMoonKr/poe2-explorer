//! An area's light as its `.env` gives it, with its environment cubes decoded for the card.

use crate::parsers::env::Environment;

/// A cube texture's six faces at every mip, in linear light as half floats (RGBA), faces in D3D's order
/// (+x, −x, +y, −y, +z, −z) and +y up.
#[derive(Clone)]
pub struct Cube {
    pub size: u32,
    /// Each mip's six faces one after another.
    pub levels: Vec<Vec<u16>>,
}

impl Cube {
    /// Decodes a `.dds` cube (the game's are BC6H), or `None` for anything else.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let dds = ddsfile::Dds::read(&mut std::io::Cursor::new(bytes)).ok()?;
        let surface = image_dds::SurfaceRgba32Float::decode_dds(&dds).ok()?;
        if surface.layers != 6 || surface.width != surface.height || surface.width == 0 {
            return None;
        }
        let mut levels = Vec::new();
        for mip in 0..surface.mipmaps {
            let side = (surface.width >> mip).max(1) as usize;
            let mut level = Vec::with_capacity(side * side * 4 * 6);
            for face in 0..6 {
                let texels = surface.get(face, 0, mip)?;
                if texels.len() != side * side * 4 {
                    return None;
                }
                level.extend(texels.iter().map(|&v| half::f16::from_f32(if v.is_finite() { v.max(0.0) } else { 0.0 }).to_bits()));
            }
            levels.push(level);
        }
        Some(Self { size: surface.width, levels })
    }
}

/// What a room is lit by: its `.env`, and the diffuse and specular cubes it names, where they decode.
#[derive(Clone)]
pub struct Lighting {
    pub path: String,
    pub env: Environment,
    pub diffuse: Option<Cube>,
    pub specular: Option<Cube>,
}

impl Lighting {
    /// Reads the `.env` at `path` and the cubes it names through `one`.
    pub fn load(path: &str, one: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let env = Environment::parse(&crate::parsers::utils::decode_text_lossy(&one(path)?))?;
        let cube = |p: &Option<String>| p.as_deref().and_then(|p| one(&crate::ui::links::normalize(p))).and_then(|b| Cube::decode(&b));
        let (diffuse, specular) = (cube(&env.diffuse_cube), cube(&env.specular_cube));
        Some(Self { path: path.to_string(), env, diffuse, specular })
    }
}
