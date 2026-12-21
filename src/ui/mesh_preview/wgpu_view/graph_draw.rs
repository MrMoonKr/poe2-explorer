//! Kept particles drawn by their material's own shader, compiled from the game's graphs (`effects::graph`).
//!
//! Group 0 is the picture's frame, group 1 the particles as `advance` leaves them for drawing (`renders`), their
//! drawing order and the draw's settings, group 2 what the material binds, found by name: its constant slots, its
//! textures, the engine's samplers, its curve tables, and stand-ins for the engine's own buffers.

use super::*;
use crate::ui::effects::graph::compile::{Binding, BindingKind};
use crate::ui::effects::graph::{compose::MATERIAL_GROUP, Built};

/// Bytes between the settings of one draw and the next, as a dynamic offset must be.
pub(super) const DRAW_STRIDE: u64 = 256;
/// Bytes each particle takes in `renders`.
pub(super) const RENDER_BYTES: u64 = (crate::ui::effects::graph::template::RENDER_PARTICLE * 4) as u64;
/// Bytes of the stand-in for any buffer the material reads that nothing here fills.
const SPARE_BYTES: u64 = 65536;

/// What the compiled draws show in place of their colour, to look into them: `PE_GRAPH_DEBUG` 1 each card flat, 2 its
/// colour as it is, 3 its alpha; 0 their colour.
pub(super) fn debug() -> f32 {
    static DEBUG: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| std::env::var("PE_GRAPH_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0));
    *DEBUG
}

/// The faces a model particle leaves undrawn: the engine's back faces, or `PE_MESH_CULL` (none, front, back) to look into it.
fn mesh_cull() -> Option<wgpu::Face> {
    match std::env::var("PE_MESH_CULL").as_deref() {
        Ok("none") => None,
        Ok("front") => Some(wgpu::Face::Front),
        _ => Some(wgpu::Face::Back),
    }
}

/// `PE_GRAPH_ONLY`: when set, only the effects whose compiled material's path holds it are drawn.
pub fn only() -> Option<&'static str> {
    static ONLY: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| std::env::var("PE_GRAPH_ONLY").ok().filter(|v| !v.is_empty()));
    ONLY.as_deref()
}

/// A float as a half, rounded to the nearest.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let rounded = ((e as u32) << 10 | mant >> 13) + ((mant >> 12) & 1);
    sign | rounded as u16
}

/// The curve tables as the engine's `LUTData`: each track's samples two halves to a word.
fn lut_bytes(luts: &[[f32; crate::ui::effects::graph::compose::LUT]]) -> Vec<u8> {
    let mut out = Vec::new();
    for track in luts {
        for pair in track.chunks(2) {
            let word = half(pair[0]) as u32 | (half(pair.get(1).copied().unwrap_or(0.0)) as u32) << 16;
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    if out.is_empty() {
        out.resize(crate::ui::effects::graph::compose::LUT * 2, 0);
    }
    out
}

/// One emitter as the engine's `ParticleEmitterData` has it: no scale or turn of its own, at its start.
/// Bytes each particle takes as the engine's `ParticleData`, which `advance` writes beside `renders` for graphs that
/// read other particles than their own (`ReadParticleGroupAtOffset`).
pub(super) const ENGINE_PARTICLE_BYTES: u64 = 112;

/// The engine's `PARTICLE_DYN_CULL_TAG_BITS`: the group size, less one, sits above this many bits of `culling_tag`.
const CULL_TAG_BITS: u32 = 5;

/// One emitter as the engine's `ParticleEmitterData`: nothing moved or scaled, its particles from the first slot on
/// (`particles_start` 0, as the pool lays each group from a multiple of its size), groups of `group`.
fn emitter_bytes(group: u32) -> Vec<u8> {
    let mut f = [0f32; 40];
    f[0..3].copy_from_slice(&[1.0; 3]);
    f[3] = 1.0; // emitter_duration
    f[4..7].copy_from_slice(&[1.0; 3]);
    f[8..11].copy_from_slice(&[1.0; 3]);
    f[12..15].copy_from_slice(&[1.0; 3]);
    let speed = half(1.0) as u32 | (half(1.0) as u32) << 16;
    let mut words: Vec<u32> = f.iter().map(|x| x.to_bits()).collect();
    words[15] = speed;
    words[19] = 1.0f32.to_bits(); // rotation w
    words[23] = 1.0f32.to_bits(); // last_rotation w
    words[34] = (group.max(1) - 1) << CULL_TAG_BITS; // culling_tag
    words[35] = 0; // particles_start
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// One sub-scene as the engine's `SceneInfo`: nothing moved.
fn scene_bytes() -> Vec<u8> {
    let identity = [1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let mut f: Vec<f32> = Vec::new();
    f.extend_from_slice(&identity);
    f.extend_from_slice(&identity);
    f.extend_from_slice(&[0.0; 12]);
    bytemuck::cast_slice(&f).to_vec()
}

/// The sampler the engine's `samplerdeclarations.inc` declares by this name.
fn sampler_named(device: &wgpu::Device, name: &str, comparison: bool) -> wgpu::Sampler {
    let n = name.to_ascii_lowercase();
    let filter = if n.contains("point") { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
    let mode = |word: &str| match word {
        "clamp" => wgpu::AddressMode::ClampToEdge,
        "border" => wgpu::AddressMode::ClampToBorder,
        _ => wgpu::AddressMode::Repeat,
    };
    // `LinearWrapClampWrap`: one mode per axis; `LinearClamp`: one for all.
    let words: Vec<&str> = ["wrap", "clamp", "border"].iter().flat_map(|w| n.match_indices(w).map(|(i, m)| (i, m))).collect::<std::collections::BTreeMap<_, _>>().into_values().collect();
    let (u, v, w) = match words.as_slice() {
        [a, b, c, ..] => (mode(a), mode(b), mode(c)),
        [a, ..] => (mode(a), mode(a), mode(a)),
        [] => (wgpu::AddressMode::Repeat, wgpu::AddressMode::Repeat, wgpu::AddressMode::Repeat),
    };
    let (u, v, w) = if words.iter().any(|w| *w == "border") && !device.features().contains(wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER) {
        let fix = |m| if m == wgpu::AddressMode::ClampToBorder { wgpu::AddressMode::ClampToEdge } else { m };
        (fix(u), fix(v), fix(w))
    } else {
        (u, v, w)
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(name),
        address_mode_u: u,
        address_mode_v: v,
        address_mode_w: w,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: if filter == wgpu::FilterMode::Linear { wgpu::MipmapFilterMode::Linear } else { wgpu::MipmapFilterMode::Nearest },
        compare: comparison.then_some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    })
}

fn entry(b: &Binding) -> Result<wgpu::BindGroupLayoutEntry, String> {
    let visibility = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
    let ty = match &b.kind {
        BindingKind::Uniform => wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        BindingKind::Storage { .. } => wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
        BindingKind::Texture { cube, depth, uint } => wgpu::BindingType::Texture {
            sample_type: if *depth {
                wgpu::TextureSampleType::Depth
            } else if *uint {
                wgpu::TextureSampleType::Uint
            } else {
                wgpu::TextureSampleType::Float { filterable: true }
            },
            view_dimension: if *cube { wgpu::TextureViewDimension::Cube } else { wgpu::TextureViewDimension::D2 },
            multisampled: false,
        },
        BindingKind::Sampler { comparison } => wgpu::BindingType::Sampler(if *comparison { wgpu::SamplerBindingType::Comparison } else { wgpu::SamplerBindingType::Filtering }),
        BindingKind::Other => return Err(format!("{} is bound as something this view cannot bind", b.name)),
    };
    Ok(wgpu::BindGroupLayoutEntry { binding: b.binding, visibility, ty, count: None })
}

/// One compiled material made ready to draw: its pipelines by blend, and what group 2 binds that does not change.
pub(super) struct Material {
    pipelines: [wgpu::RenderPipeline; 3],
    /// The same for model particles, when its model vertex shader could be made.
    meshes: Option<[wgpu::RenderPipeline; 3]>,
    layout: wgpu::BindGroupLayout,
    buffers: HashMap<u32, wgpu::Buffer>,
    samplers: HashMap<u32, wgpu::Sampler>,
}

/// What every compiled material shares, and the materials made so far.
pub(super) struct Graphs {
    pub particles_layout: wgpu::BindGroupLayout,
    white: wgpu::TextureView,
    uint: wgpu::TextureView,
    /// The engine's environment cubes where the scene gives none (the pass's `*_cube_enabled` are false then).
    black_cube: wgpu::TextureView,
    materials: Vec<(Arc<Built>, Result<Material, String>)>,
    textures: Vec<((usize, bool), Arc<crate::ui::mesh_preview::Material>, wgpu::TextureView)>,
    samples: u32,
}

impl Graphs {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, samples: u32) -> Self {
        let vertex = wgpu::ShaderStages::VERTEX;
        let particles_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("preview compiled particles"),
            entries: &[storage_entry(0, vertex, true), storage_entry(1, vertex, true), uniform_entry(2, vertex | wgpu::ShaderStages::FRAGMENT, true)],
        });
        let plain = |format: wgpu::TextureFormat, texel: &[u8]| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("preview compiled stand-in"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(t.as_image_copy(), texel, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(texel.len() as u32), rows_per_image: None }, wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 });
            t.create_view(&Default::default())
        };
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview compiled stand-in cube"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(cube.as_image_copy(), &[0u8; 24], wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) }, wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 });
        let black_cube = cube.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
        Graphs {
            particles_layout,
            black_cube,
            white: plain(wgpu::TextureFormat::Rgba8Unorm, &[255; 4]),
            uint: plain(wgpu::TextureFormat::Rgba32Uint, &[0; 16]),
            materials: Vec::new(),
            textures: Vec::new(),
            samples,
        }
    }

    /// The material made ready, once per compiled material; why it cannot be drawn otherwise.
    pub fn material(&mut self, device: &wgpu::Device, frame_layout: &wgpu::BindGroupLayout, built: &Arc<Built>) -> Result<&Material, String> {
        if let Some(at) = self.materials.iter().position(|(b, _)| Arc::ptr_eq(b, built)) {
            return self.materials[at].1.as_ref().map_err(Clone::clone);
        }
        let made = self.make(device, frame_layout, built);
        if let Err(why) = &made {
            eprintln!("{}: drawn as cards, as its compiled shader cannot be: {why}", built.path);
        }
        if self.materials.len() > KEEP_MATERIALS {
            let _ = self.materials.remove(0);
        }
        self.materials.push((built.clone(), made));
        self.materials.last().unwrap().1.as_ref().map_err(Clone::clone)
    }

    fn make(&self, device: &wgpu::Device, frame_layout: &wgpu::BindGroupLayout, built: &Built) -> Result<Material, String> {
        for b in &built.bindings {
            let ok = match b.group {
                // The frame, and the area's diffuse and specular cubes the engine's environment light reads.
                0 => matches!(b.binding, 0 | 3 | 4),
                1 => b.binding <= 2,
                g => g == MATERIAL_GROUP,
            };
            if !ok {
                return Err(format!("{} is bound at group {} binding {}, which this view does not fill", b.name, b.group, b.binding));
            }
        }
        let own: Vec<&Binding> = built.bindings.iter().filter(|b| b.group == MATERIAL_GROUP).collect();
        let entries = own.iter().map(|b| entry(b)).collect::<Result<Vec<_>, _>>()?;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("preview compiled material"), entries: &entries });
        let mut buffers = HashMap::new();
        let mut samplers = HashMap::new();
        for b in &own {
            match &b.kind {
                BindingKind::Uniform | BindingKind::Storage { .. } => {
                    let usage = if b.kind == BindingKind::Uniform { wgpu::BufferUsages::UNIFORM } else { wgpu::BufferUsages::STORAGE };
                    let bytes: Vec<u8> = match b.name.as_str() {
                        "MaterialSlots" => {
                            let mut v: Vec<u8> = built.slots.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
                            v.resize(v.len().max(16), 0);
                            v
                        }
                        "spline_lut" => lut_bytes(&built.luts),
                        "particles_emitter_data" => emitter_bytes(built.group),
                        "scene_infos" => scene_bytes(),
                        _ => vec![0; SPARE_BYTES as usize],
                    };
                    buffers.insert(b.binding, data_buffer(device, &b.name, &bytes, usage));
                }
                BindingKind::Sampler { comparison } => {
                    samplers.insert(b.binding, sampler_named(device, &b.name, *comparison));
                }
                _ => {}
            }
        }
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("preview compiled material"),
            bind_group_layouts: &[Some(frame_layout), Some(&self.particles_layout), Some(&layout)],
            immediate_size: 0,
        });
        let module = |label: &str, text: &str| render::checked(device, label, || device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(text.into()) }));
        let vertex = module(&format!("{} vertex", built.path), &built.vertex)?;
        let pixel = module(&format!("{} pixel", built.path), &built.pixel)?;
        let keep = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let colour = |src, dst| wgpu::BlendState { color: wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation: wgpu::BlendOperation::Add }, alpha: keep };
        use wgpu::BlendFactor::{One, OneMinusSrcAlpha, SrcAlpha};
        let blends = [colour(SrcAlpha, OneMinusSrcAlpha), colour(One, One), colour(One, OneMinusSrcAlpha)];
        let corner_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 8 => Float32x3];
        let instance_attributes = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x3, 4 => Float32x3, 5 => Float32x3, 6 => Float32x3, 7 => Float32x3];
        let model_buffers = [
            Some(wgpu::VertexBufferLayout { array_stride: (CORNER * 4) as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &corner_attributes }),
            Some(wgpu::VertexBufferLayout { array_stride: (INSTANCE * 4) as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance_attributes }),
        ];
        // Which faces go undrawn. A material pass starts from the engine's ccw, turning away the faces that are not clockwise on the
        // screen (immo-poe's FaceCull, from the Vulkan backend); the cards' render_default says none, the models' render_mesh nothing.
        let make = |vertex: &wgpu::ShaderModule, buffers: &[Option<wgpu::VertexBufferLayout>], cull: Option<wgpu::Face>| -> Result<[wgpu::RenderPipeline; 3], String> {
            let made: Result<Vec<wgpu::RenderPipeline>, String> = blends
                .iter()
                .map(|blend| {
                    let targets = [Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: Some(*blend), write_mask: wgpu::ColorWrites::ALL })];
                    render::checked(device, &format!("the {} pipeline", built.path), || {
                        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some("preview compiled material"),
                            layout: Some(&pipeline_layout),
                            vertex: wgpu::VertexState { module: vertex, entry_point: Some("main"), compilation_options: Default::default(), buffers },
                            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, front_face: wgpu::FrontFace::Cw, cull_mode: cull, ..Default::default() },
                            depth_stencil: Some(render::depth(wgpu::CompareFunction::Less, false)),
                            multisample: wgpu::MultisampleState { count: self.samples, ..Default::default() },
                            fragment: Some(wgpu::FragmentState { module: &pixel, entry_point: Some("main"), compilation_options: Default::default(), targets: &targets }),
                            multiview_mask: None,
                            cache: None,
                        })
                    })
                })
                .collect();
            made?.try_into().map_err(|_| "three blends make three pipelines".to_string())
        };
        let pipelines = make(&vertex, &[], None)?;
        let meshes = match built.mesh.as_ref().map_err(Clone::clone).and_then(|text| module(&format!("{} model vertex", built.path), text)).and_then(|m| make(&m, &model_buffers, mesh_cull())) {
            Ok(m) => Some(m),
            Err(why) => {
                eprintln!("{}: model particles drawn by their look, as its compiled shader cannot draw them: {why}", built.path);
                None
            }
        };
        Ok(Material { pipelines, meshes, layout, buffers, samplers })
    }

    /// A texture the material samples, uploaded once.
    fn texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, material: &Arc<crate::ui::mesh_preview::Material>, srgb: bool) -> Option<wgpu::TextureView> {
        let key = (Arc::as_ptr(material) as usize, srgb);
        if let Some((_, _, view)) = self.textures.iter().find(|(k, m, _)| *k == key && Arc::ptr_eq(m, material)) {
            return Some(view.clone());
        }
        let view = upload(device, queue, material.colour.as_ref()?, srgb);
        self.textures.push((key, material.clone(), view.clone()));
        while self.textures.len() > KEEP_MATERIALS {
            self.textures.remove(0);
        }
        Some(view)
    }

    /// Group 2 of one draw of `built`, with the textures its draw has loaded so far; `particles` the pool's particles
    /// as the engine's `ParticleData`, `ENGINE_PARTICLE_BYTES` each, for its `particles_data`.
    pub fn group(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, built: &Arc<Built>, loaded: &[Option<Arc<crate::ui::mesh_preview::Material>>], particles: Option<wgpu::BufferBinding<'_>>) -> Option<wgpu::BindGroup> {
        let views: Vec<Option<wgpu::TextureView>> = built
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| loaded.get(i).cloned().flatten().and_then(|m| self.texture(device, queue, &m, t.srgb)))
            .collect();
        let at = self.materials.iter().position(|(b, _)| Arc::ptr_eq(b, built))?;
        let material = self.materials[at].1.as_ref().ok()?;
        let mut entries = Vec::new();
        for b in built.bindings.iter().filter(|b| b.group == MATERIAL_GROUP) {
            let resource = match &b.kind {
                BindingKind::Storage { .. } if matches!(b.name.as_str(), "particles_data" | "particles_data_read") && particles.is_some() => wgpu::BindingResource::Buffer(particles.clone()?),
                BindingKind::Uniform | BindingKind::Storage { .. } => material.buffers.get(&b.binding)?.as_entire_binding(),
                BindingKind::Sampler { .. } => wgpu::BindingResource::Sampler(material.samplers.get(&b.binding)?),
                BindingKind::Texture { uint: true, .. } => wgpu::BindingResource::TextureView(&self.uint),
                BindingKind::Texture { cube: true, depth: false, .. } => wgpu::BindingResource::TextureView(&self.black_cube),
                BindingKind::Texture { cube: false, depth: false, .. } => {
                    let own = b.name.strip_prefix("material_texture_").and_then(|n| n.parse::<usize>().ok()).and_then(|i| views.get(i)).and_then(Option::as_ref);
                    wgpu::BindingResource::TextureView(own.unwrap_or(&self.white))
                }
                _ => return None,
            };
            entries.push(wgpu::BindGroupEntry { binding: b.binding, resource });
        }
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("preview compiled material"), layout: &material.layout, entries: &entries }))
    }

    /// The pipeline drawing `built`'s cards, or its model particles, in a blend.
    pub fn pipeline(&self, built: &Arc<Built>, blend: usize, model: bool) -> Option<&wgpu::RenderPipeline> {
        let at = self.materials.iter().position(|(b, _)| Arc::ptr_eq(b, built))?;
        let material = self.materials[at].1.as_ref().ok()?;
        if model {
            material.meshes.as_ref().map(|m| &m[blend])
        } else {
            Some(&material.pipelines[blend])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_as_the_engine_reads_them() {
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(0.0), 0);
        assert_eq!(half(-2.0), 0xc000);
        assert_eq!(half(0.5), 0x3800);
        assert_eq!(half(65504.0), 0x7bff);
        assert_eq!(half(1e6), 0x7c00);
    }

    #[test]
    fn the_engines_samplers_are_made_by_name() {
        let words = |n: &str| {
            let n = n.to_ascii_lowercase();
            let w: Vec<&str> = ["wrap", "clamp", "border"].iter().flat_map(|w| n.match_indices(w).map(|(i, m)| (i, m))).collect::<std::collections::BTreeMap<_, _>>().into_values().collect::<Vec<_>>().into_iter().map(|s| if s == "wrap" { "wrap" } else if s == "clamp" { "clamp" } else { "border" }).collect();
            w
        };
        assert_eq!(words("SamplerLinearWrapClampWrap"), vec!["wrap", "clamp", "wrap"]);
        assert_eq!(words("SamplerPointClamp"), vec!["clamp"]);
    }
}
