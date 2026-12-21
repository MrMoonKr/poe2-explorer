//! The renderer on wgpu, apart from egui: each picture is drawn as passes into the renderer's own textures,
//! and only the finished picture is copied into egui's frame. Passes the game's own renderer has (G-buffer,
//! screen-space effects, post-processing, compute) are added between those two steps.
//!
//! The shaders are WGSL written for this explorer, after the game's HLSL; see `AGENTS_SHADER.md`.

pub mod shader;
pub mod targets;

pub use eframe::egui_wgpu::wgpu;

/// Linear colour, with room above 1 for light the later passes bring down.
pub const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Library shader `name` with the switches in `defines` on, as a module on `device`.
pub fn module(device: &wgpu::Device, name: &str, defines: &[&str]) -> Result<wgpu::ShaderModule, String> {
    let text = shader::compose(name, defines)?;
    checked(device, &format!("the {} shader", name), || {
        device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(text.into()) })
    })
}

/// Runs `make` and returns what it made, or the first validation error the device raised meanwhile.
/// wgpu otherwise reports such an error to a handler that ends the program.
pub fn checked<T>(device: &wgpu::Device, what: &str, make: impl FnOnce() -> T) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make();
    match pollster::block_on(scope.pop()) {
        None => Ok(made),
        Some(error) => Err(format!("{} could not be made: {}", what, error)),
    }
}

/// The largest sample count up to `wanted` that `format` can be drawn with on `adapter`.
pub fn samples(adapter: &wgpu::Adapter, formats: &[wgpu::TextureFormat], wanted: u32) -> u32 {
    let mut count = wanted.max(1);
    while count > 1 && !formats.iter().all(|f| adapter.get_texture_format_features(*f).flags.sample_count_supported(count)) {
        count /= 2;
    }
    count
}

/// Column-major matrix from OpenGL's clip space (depth -1 to 1) to wgpu's (depth 0 to 1).
/// What the device is asked for: egui's own limits, with buffers as large as the adapter allows. A hideout's ground runs
/// to millions of vertices, past the 256 MiB a buffer may otherwise hold.
/// The features the device is asked for when the adapter has them: timestamps between passes, for the preview's timings.
pub fn device_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
}

pub fn device_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let base = if adapter.get_info().backend == wgpu::Backend::Gl { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::default() };
    let offered = adapter.limits();
    wgpu::Limits {
        max_texture_dimension_2d: 8192.min(offered.max_texture_dimension_2d),
        max_buffer_size: offered.max_buffer_size.max(base.max_buffer_size),
        max_storage_buffer_binding_size: offered.max_storage_buffer_binding_size.max(base.max_storage_buffer_binding_size),
        // A material compiled from the game's graphs, lit by the engine's own lighting, reads more of the engine's
        // textures and buffers than the defaults let one stage have.
        max_sampled_textures_per_shader_stage: offered.max_sampled_textures_per_shader_stage.max(base.max_sampled_textures_per_shader_stage),
        max_samplers_per_shader_stage: offered.max_samplers_per_shader_stage.max(base.max_samplers_per_shader_stage),
        max_storage_buffers_per_shader_stage: offered.max_storage_buffers_per_shader_stage.max(base.max_storage_buffers_per_shader_stage),
        ..base
    }
}

/// The inverse of a 4×4 matrix, or `None` where it has none.
pub fn invert(m: [f32; 16]) -> Option<[f32; 16]> {
    let a: [f64; 16] = m.map(f64::from);
    let mut inv = [0f64; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15] + a[9] * a[7] * a[14] + a[13] * a[6] * a[11] - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15] - a[8] * a[7] * a[14] - a[12] * a[6] * a[11] + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15] + a[8] * a[7] * a[13] + a[12] * a[5] * a[11] - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14] - a[8] * a[6] * a[13] - a[12] * a[5] * a[10] + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15] - a[9] * a[3] * a[14] - a[13] * a[2] * a[11] + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15] + a[8] * a[3] * a[14] + a[12] * a[2] * a[11] - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15] - a[8] * a[3] * a[13] - a[12] * a[1] * a[11] + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14] + a[8] * a[2] * a[13] + a[12] * a[1] * a[10] - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15] + a[5] * a[3] * a[14] + a[13] * a[2] * a[7] - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15] - a[4] * a[3] * a[14] - a[12] * a[2] * a[7] + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15] + a[4] * a[3] * a[13] + a[12] * a[1] * a[7] - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14] - a[4] * a[2] * a[13] - a[12] * a[1] * a[6] + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11] - a[5] * a[3] * a[10] - a[9] * a[2] * a[7] + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11] + a[4] * a[3] * a[10] + a[8] * a[2] * a[7] - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11] - a[4] * a[3] * a[9] - a[8] * a[1] * a[7] + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10] + a[4] * a[2] * a[9] + a[8] * a[1] * a[6] - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-300 || !det.is_finite() {
        return None;
    }
    Some(inv.map(|v| (v / det) as f32))
}

pub fn depth_zero_to_one(m: [f32; 16]) -> [f32; 16] {
    let mut out = m;
    for column in 0..4 {
        out[column * 4 + 2] = 0.5 * m[column * 4 + 2] + 0.5 * m[column * 4 + 3];
    }
    out
}

/// A pipeline with the settings every pass here shares; `blend` and `depth` are what set passes apart.
pub struct PipelineParts<'a> {
    pub label: &'a str,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub vertex_entry: &'a str,
    pub fragment_entry: &'a str,
    pub topology: wgpu::PrimitiveTopology,
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    /// The colour target, or `None` for a pass that writes only depth.
    pub target: Option<(wgpu::TextureFormat, Option<wgpu::BlendState>)>,
    pub depth: Option<wgpu::DepthStencilState>,
    pub cull: Option<wgpu::Face>,
    pub samples: u32,
}

pub fn pipeline(device: &wgpu::Device, parts: PipelineParts) -> Result<wgpu::RenderPipeline, String> {
    let targets = [parts.target.map(|(format, blend)| wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })];
    checked(device, &format!("the {} pipeline", parts.label), || {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(parts.label),
            layout: Some(parts.layout),
            vertex: wgpu::VertexState { module: parts.module, entry_point: Some(parts.vertex_entry), compilation_options: Default::default(), buffers: parts.buffers },
            primitive: wgpu::PrimitiveState { topology: parts.topology, cull_mode: parts.cull, front_face: wgpu::FrontFace::Ccw, ..Default::default() },
            depth_stencil: parts.depth,
            multisample: wgpu::MultisampleState { count: parts.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: parts.module,
                entry_point: Some(parts.fragment_entry),
                compilation_options: Default::default(),
                targets: if parts.target.is_some() { &targets } else { &[] },
            }),
            multiview_mask: None,
            cache: None,
        })
    })
}

/// Depth state for a pass that tests against what is drawn with `compare` and writes its own depth if `write`.
pub fn depth(compare: wgpu::CompareFunction, write: bool) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(write), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matrix_times_its_inverse_is_the_identity() {
        let m = [2.0, 0.5, 0.0, 0.0, -0.3, 1.5, 0.2, 0.0, 0.0, 0.1, 3.0, 0.4, 5.0, -2.0, 1.0, 1.0];
        let inv = invert(m).unwrap();
        for row in 0..4 {
            for col in 0..4 {
                let v: f32 = (0..4).map(|k| m[k * 4 + row] * inv[col * 4 + k]).sum();
                assert!((v - (row == col) as u8 as f32).abs() < 1e-5, "({row}, {col}) is {v}");
            }
        }
        assert!(invert([0.0; 16]).is_none());
    }

    #[test]
    fn opengl_depth_maps_to_zero_to_one() {
        // A matrix that passes points through: z -1 becomes 0 and z 1 becomes 1, at w 1.
        let identity: [f32; 16] = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
        let m = depth_zero_to_one(identity);
        let z = |z: f32| m[2] * 0.0 + m[6] * 0.0 + m[10] * z + m[14];
        assert_eq!((z(-1.0), z(1.0)), (0.0, 1.0));
    }
}
