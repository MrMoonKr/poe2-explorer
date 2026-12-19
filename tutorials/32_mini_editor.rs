use crate::editor::{Editor, Topic};
use crate::gpu::Instance;
use eframe::egui_wgpu::{self, wgpu};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Final))
}

pub(crate) struct Swarm {
    pub instances: wgpu::Buffer,
    settings: wgpu::Buffer,
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
}

impl Swarm {
    pub const COUNT: u32 = 100;
    const THREADS: u32 = 64;

    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        let device = &state.device;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compute instances"),
            size: size_of::<Instance>() as u64 * u64::from(Self::COUNT),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let settings = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instance clock"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("instance compute"),
            source: wgpu::ShaderSource::Wgsl(include_str!("32_instances.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("update"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: instances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: settings.as_entire_binding(),
                },
            ],
        });
        Self {
            instances,
            settings,
            pipeline,
            group,
        }
    }

    pub fn update(&self, state: &egui_wgpu::RenderState, seconds: f32) {
        state.queue.write_buffer(
            &self.settings,
            0,
            bytemuck::cast_slice(&[seconds, 0., 0., 0.]),
        );
        let mut encoder = state.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(Self::COUNT.div_ceil(Self::THREADS), 1, 1);
        }
        state.queue.submit([encoder.finish()]);
    }
}
