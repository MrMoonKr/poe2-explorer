use crate::week16::Present;
use crate::week32::Swarm;
use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

pub const SHADER: &str = concat!(
    include_str!("10_scene.wgsl"),
    "\n",
    include_str!("12_grid.wgsl"),
    "\n",
    include_str!("14_lights.wgsl"),
    "\n",
    include_str!("15_material.wgsl"),
);
pub const SHADER_FILES: [&str; 4] = [
    "10_scene.wgsl",
    "12_grid.wgsl",
    "14_lights.wgsl",
    "15_material.wgsl",
];
pub const IMAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

impl Vertex {
    pub fn new(position: Vec3, normal: Vec3) -> Self {
        Self {
            position: position.to_array(),
            normal: normal.to_array(),
        }
    }
}

#[derive(Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn triangle() -> Self {
        Self {
            vertices: [[-0.7, -0.6, 0.0], [0.7, -0.6, 0.0], [0.0, 0.7, 0.0]]
                .map(|p| Vertex::new(p.into(), Vec3::Z))
                .to_vec(),
            indices: vec![0, 1, 2],
        }
    }

    pub fn cube() -> Self {
        let mut mesh = Self {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
        for normal in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
            let u = if normal.y.abs() > 0.5 {
                Vec3::Z
            } else {
                Vec3::Y
            };
            let v = normal.cross(u);
            let start = mesh.vertices.len() as u32;
            for (a, b) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                mesh.vertices
                    .push(Vertex::new((normal + a * u + b * v) * 0.5, normal));
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|i| start + i));
        }
        mesh
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Uniform {
    pub view_projection: [[f32; 4]; 4],
    pub color: [f32; 4],
    pub material: [f32; 4],
    pub eye: [f32; 4],
    pub surface: [f32; 4],
}

impl Uniform {
    pub fn new(camera: Mat4, color: [f32; 3], mode: u32, eye: Vec3) -> Self {
        Self {
            view_projection: camera.to_cols_array_2d(),
            color: [color[0], color[1], color[2], 1.0],
            material: [mode as f32, 0.2, 0.45, 1.0],
            eye: eye.extend(1.0).to_array(),
            surface: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub offset_scale: [f32; 4],
    pub tint: [f32; 4],
    pub rotation: [f32; 4],
}

impl Instance {
    pub fn new(position: Vec3, scale: f32, tint: [f32; 4]) -> Self {
        Self {
            offset_scale: position.extend(scale).to_array(),
            tint,
            rotation: glam::Quat::IDENTITY.to_array(),
        }
    }
}

pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl Pipeline {
    pub fn new(
        state: &egui_wgpu::RenderState,
        format: wgpu::TextureFormat,
        depth: bool,
        mesh: &Mesh,
        shader: &str,
    ) -> Self {
        let device = &state.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tutorial WGSL"),
            source: wgpu::ShaderSource::Wgsl(shader.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tutorial pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module, entry_point: Some("vs"), compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4],
                    }),
                ],
            },
            primitive: Default::default(),
            depth_stencil: depth.then_some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(), bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tutorial uniform"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        let material_view;
        let sampler;
        if depth {
            material_view = crate::week15::packed_map(device, &state.queue);
            sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&material_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ]);
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let vertices = buffer(device, &mesh.vertices, wgpu::BufferUsages::VERTEX);
        let indices = buffer(device, &mesh.indices, wgpu::BufferUsages::INDEX);
        Self {
            pipeline,
            uniform,
            group,
            vertices,
            indices,
            index_count: mesh.indices.len() as u32,
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, instances: &wgpu::Buffer, count: u32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_vertex_buffer(1, instances.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..count);
    }
}

fn buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(data),
        usage,
    })
}

pub struct Triangle {
    pipeline: Pipeline,
    instances: wgpu::Buffer,
}

impl Triangle {
    pub fn install(state: &egui_wgpu::RenderState) {
        let pipeline = Pipeline::new(
            state,
            state.target_format,
            false,
            &Mesh::triangle(),
            include_str!("04_triangle.wgsl"),
        );
        let instances = buffer(
            &state.device,
            &[Instance::new(Vec3::ZERO, 1.0, [1.; 4])],
            wgpu::BufferUsages::VERTEX,
        );
        state.renderer.write().callback_resources.insert(Self {
            pipeline,
            instances,
        });
    }
}

pub struct PaintTriangle(pub Uniform);

impl egui_wgpu::CallbackTrait for PaintTriangle {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let triangle = resources
            .get::<Triangle>()
            .expect("triangle installed at startup");
        queue.write_buffer(&triangle.pipeline.uniform, 0, bytemuck::bytes_of(&self.0));
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let triangle = resources
            .get::<Triangle>()
            .expect("triangle installed at startup");
        triangle.pipeline.draw(pass, &triangle.instances, 1);
    }
}

pub struct Target {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    display: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    pub id: egui::TextureId,
}

pub fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub fn sync_target(
    target: &mut Option<Target>,
    state: &egui_wgpu::RenderState,
    rect: egui::Rect,
    pixels_per_point: f32,
    present: Option<&Present>,
) {
    let max = state.device.limits().max_texture_dimension_2d;
    let pixels = |points: f32| (points * pixels_per_point).round().clamp(1., max as f32) as u32;
    let size = [pixels(rect.width()), pixels(rect.height())];
    if target.as_ref().is_some_and(|target| target.size == size) {
        return;
    }
    let output = texture(
        &state.device,
        size,
        IMAGE_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    )
    .create_view(&Default::default());
    let (color, display) = if let Some(present) = present {
        let hdr = texture(
            &state.device,
            size,
            HDR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let group = present.bind(&state.device, &hdr);
        (hdr, Some((output.clone(), group)))
    } else {
        (output.clone(), None)
    };
    let depth = texture(
        &state.device,
        size,
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    )
    .create_view(&Default::default());
    let mut renderer = state.renderer.write();
    let id = if let Some(old) = target.as_ref() {
        renderer.update_egui_texture_from_wgpu_texture(
            &state.device,
            &output,
            wgpu::FilterMode::Linear,
            old.id,
        );
        old.id
    } else {
        renderer.register_native_texture(&state.device, &output, wgpu::FilterMode::Linear)
    };
    *target = Some(Target {
        size,
        color,
        depth,
        display,
        id,
    });
}

pub fn render<'a>(
    state: &egui_wgpu::RenderState,
    target: &Target,
    uniform: Uniform,
    batches: impl Iterator<Item = (&'a Pipeline, &'a [Instance])>,
    present: Option<(&Present, f32, bool)>,
    swarm: Option<(&Pipeline, &Swarm)>,
) {
    let batches: Vec<_> = batches
        .filter(|(_, instances)| !instances.is_empty())
        .map(|(pipeline, instances)| {
            state
                .queue
                .write_buffer(&pipeline.uniform, 0, bytemuck::bytes_of(&uniform));
            (
                pipeline,
                buffer(&state.device, instances, wgpu::BufferUsages::VERTEX),
                instances.len() as u32,
            )
        })
        .collect();
    if let Some((pipeline, _)) = swarm {
        state
            .queue
            .write_buffer(&pipeline.uniform, 0, bytemuck::bytes_of(&uniform));
    }
    let mut encoder = state.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.07,
                        g: 0.08,
                        b: 0.10,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        for (pipeline, buffer, count) in &batches {
            pipeline.draw(&mut pass, buffer, *count);
        }
        if let Some((pipeline, swarm)) = swarm {
            pipeline.draw(&mut pass, &swarm.instances, Swarm::COUNT);
        }
    }
    if let (Some((present, exposure, tonemap)), Some((output, group))) = (present, &target.display)
    {
        present.draw(&state.queue, &mut encoder, output, group, exposure, tonemap);
    }
    state.queue.submit([encoder.finish()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn draw_and_resize_offscreen() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("native wgpu adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).expect("wgpu device");
        let renderer = egui_wgpu::Renderer::new(&device, IMAGE_FORMAT, Default::default());
        let state = egui_wgpu::RenderState {
            instance,
            adapter,
            available_adapters: Vec::new(),
            device,
            queue,
            target_format: IMAGE_FORMAT,
            renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
        };
        let scope = state.device.push_error_scope(wgpu::ErrorFilter::Validation);
        Triangle::install(&state);
        let present = Present::new(&state.device);
        let pipeline = Pipeline::new(&state, HDR_FORMAT, true, &Mesh::cube(), SHADER);
        let mut target = None;
        let rect = |side| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(side));
        sync_target(&mut target, &state, rect(64.0), 1.0, Some(&present));
        let id = target.as_ref().unwrap().id;
        sync_target(&mut target, &state, rect(64.0), 2.0, Some(&present));
        let target = target.as_ref().unwrap();
        assert_eq!(target.size, [128, 128]);
        assert_eq!(target.id, id);
        let instances = [Instance::new(Vec3::ZERO, 1.0, [1.; 4])];
        let uniform = Uniform::new(Mat4::IDENTITY, [1.; 3], 3, Vec3::Z);
        let swarm = Swarm::new(&state);
        swarm.update(&state, 0.5);
        render(
            &state,
            target,
            uniform,
            std::iter::once((&pipeline, instances.as_slice())),
            Some((&present, 0., true)),
            Some((&pipeline, &swarm)),
        );
        state
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert!(
            pollster::block_on(scope.pop()).is_none(),
            "wgpu validation failed"
        );
        let mut viewport = crate::viewport::Viewport::new(&state, true);
        assert!(viewport.reload_shader("invalid WGSL".into()).is_err());
        assert!(viewport.reload_shader(SHADER.to_owned()).is_ok());
    }
}
