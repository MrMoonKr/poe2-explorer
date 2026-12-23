//! An area's light as its `.env` gives it, with its environment cubes decoded for the card.

use crate::parsers::env::Environment;
use crate::ui::effects::{Anchor, Effects};
use egui::Ui;
use std::sync::Arc;

/// A cube texture's six faces at every mip, in linear light as half floats (RGBA), faces in D3D's order
/// (+x, −x, +y, −y, +z, −z) and +y up.
#[derive(Clone)]
pub struct Cube {
    pub size: u32,
    /// Each mip's six faces one after another.
    pub levels: std::sync::Arc<[Vec<u16>]>,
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
                level.extend(texels.iter().map(|&v| {
                    half::f16::from_f32(if v.is_finite() { v.max(0.0) } else { 0.0 }).to_bits()
                }));
            }
            levels.push(level);
        }
        Some(Self {
            size: surface.width,
            levels: levels.into(),
        })
    }
}

/// What a room is lit by: its `.env`, and the diffuse and specular cubes it names, where they decode.
#[derive(Clone)]
pub struct Lighting {
    pub lamps: Arc<[crate::ui::world::mesh_preview::PointLight]>,
    pub backdrop: Option<Arc<super::MeshData>>,
    pub weather: Option<Arc<Effects>>,
    pub noise: Option<Arc<super::MeshTexture>>,
    pub path: String,
    pub env: Environment,
    pub diffuse: Option<Cube>,
    pub specular: Option<Cube>,
}

impl Lighting {
    /// Reads the `.env` at `path` and the cubes it names through `one`.
    pub fn load(path: &str, one: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let mut env = Environment::parse(&crate::parsers::utils::decode_text_lossy(&one(path)?))?;
        env.table = env
            .grading
            .as_deref()
            .and_then(|p| one(&crate::ui::links::normalize(p)))
            .and_then(|b| crate::parsers::env::ColourTable::from_dds(&b).ok())
            .map(std::sync::Arc::new);
        let cube = |p: &Option<String>| {
            p.as_deref()
                .and_then(|p| one(&crate::ui::links::normalize(p)))
                .and_then(|b| Cube::decode(&b))
        };
        let (diffuse, specular) = (cube(&env.diffuse_cube), cube(&env.specular_cube));
        let weather = env
            .particle
            .as_deref()
            .map(|p| {
                Effects::of_file(
                    p,
                    Anchor {
                        bones: vec![(0, [0.; 3])],
                    },
                    &mut |p| one(p),
                )
            })
            .filter(|fx| !fx.is_empty())
            .map(Arc::new);
        let noise = one(crate::parsers::world_env::NOISE_TEXTURE)
            .and_then(|data| {
                crate::ui::content_view::decode_dds_rgba_sized(
                    crate::ui::content_view::dds_payload(&data),
                    512,
                )
            })
            .map(|(image, _)| Arc::new(super::MeshTexture::new(&image)));
        Some(Self {
            lamps: Arc::default(),
            noise,
            path: path.to_string(),
            env,
            diffuse,
            specular,
            backdrop: None,
            weather,
        })
    }

    pub fn load_backdrop(
        &mut self,
        schema: &crate::dat::schema::Schema,
        one: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) {
        let source = |p: &str| one(p);
        let reader = crate::dat::relational::RelationalReader::new(&source, schema, true);
        let Some(table) = reader.table("EquipmentPreviewScene") else {
            return;
        };
        let file = table.rows().find_map(|row| {
            let path = reader
                .deref(row, "Environment")?
                .row()
                .string("Base_ENVFile");
            crate::ui::links::normalize(&path)
                .eq_ignore_ascii_case(&self.path)
                .then(|| row.string("AOFile"))
        });
        self.backdrop = file
            .and_then(|p| {
                crate::ui::animated_object_viewer::AnimatedObject::load_carrying(
                    &p,
                    None,
                    &mut |p| one(p),
                )
            })
            .and_then(|object| object.mesh)
            .map(Arc::new);
    }
}

#[derive(Default)]
pub(crate) struct Inspector {
    edit: Option<(Arc<Lighting>, Arc<Lighting>)>,
}

impl Inspector {
    pub(crate) fn inspect(&mut self, ui: &mut Ui, base: Arc<Lighting>) -> Arc<Lighting> {
        if self
            .edit
            .as_ref()
            .is_none_or(|(original, _)| !Arc::ptr_eq(original, &base))
        {
            self.edit = Some((base.clone(), base.clone()));
        }
        let (_, current) = self.edit.as_mut().unwrap();
        egui::Panel::top("env_inspector").show(ui, |ui| {
            ui.collapsing("Environment Inspector", |ui| {
                let mut e = current.env.clone();
                if ui.button("Reset to file").clicked() {
                    e = base.env.clone();
                }
                let slider = |ui: &mut Ui, name: &str, value: &mut f32, max: f32| {
                    ui.add(
                        egui::Slider::new(value, 0.0..=max)
                            .clamping(egui::SliderClamping::Edits)
                            .text(name),
                    );
                };
                ui.horizontal_wrapped(|ui| {
                    slider(ui, "Exposure", &mut e.exposure, 8.);
                    slider(ui, "Sky", &mut e.env_brightness, 5.);
                    slider(ui, "Bounce", &mut e.direct_light_env_ratio, 2.);
                    slider(ui, "AO", &mut e.occlusion_power, 8.);
                    slider(ui, "Bloom cutoff", &mut e.bloom_cutoff, 8.);
                    slider(ui, "Radius", &mut e.bloom_radius, 8.);
                    if e.table.is_some() {
                        slider(ui, "LUT", &mut e.grade, 1.);
                    } else if e.grading.is_some() {
                        ui.label("LUT unavailable");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut e.shadows, "Sun shadows");
                    for (name, v) in [
                        ("Sun polar angle", &mut e.phi),
                        ("Sun azimuth", &mut e.theta),
                        ("Sky yaw", &mut e.cube_turn),
                        ("Sky pitch", &mut e.world.cube_angles[1]),
                    ] {
                        ui.label(name);
                        ui.drag_angle(v);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    slider(ui, "Clouds", &mut e.world.clouds.intensity, 1.);
                    ui.checkbox(&mut e.fog_enabled, "Fog");
                    slider(ui, "Thickness", &mut e.world.fog.thickness, 200.);
                    slider(ui, "Rain", &mut e.rain[0], 2.);
                    slider(ui, "Wind", &mut e.world.wind[3], 2000.);
                    ui.checkbox(&mut e.dof.enabled, "DOF");
                    slider(ui, "Focus", &mut e.dof.focus, 4000.);
                    slider(ui, "Range", &mut e.dof.range, 1500.);
                });
                ui.horizontal_wrapped(|ui| {
                    slider(ui, "Local lights", &mut e.local_gain, 4.);
                    ui.label("Sun");
                    ui.color_edit_button_rgb(&mut e.light);
                    ui.label("Player");
                    ui.color_edit_button_rgb(&mut e.player_light);
                    ui.label("Fog");
                    ui.color_edit_button_rgba_unmultiplied(&mut e.world.fog.colour);
                    if base.backdrop.is_some() {
                        ui.checkbox(&mut e.show_backdrop, "Equipment backdrop");
                    }
                    if let Some(path) = &e.particle {
                        ui.label(if current.weather.is_some() {
                            "Weather loaded"
                        } else {
                            "No active emitter"
                        })
                        .on_hover_text(path);
                    }
                });
                if e != current.env {
                    Arc::make_mut(current).env = e;
                }
            });
        });
        current.clone()
    }
}
