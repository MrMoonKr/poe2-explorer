use bytemuck::{Pod, Zeroable};
use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::Vec3;

use crate::gpu;

const DISPLAY_SHADER: &str = concat!(
    include_str!("33_room.wgsl"),
    "\n",
    include_str!("33_bounce.wgsl"),
    "\n",
    include_str!("34_probe_sample.wgsl"),
    "\n",
    include_str!("35_cascade_sample.wgsl"),
    "\n",
    include_str!("33_gi_display.wgsl"),
);
const BAKE_SHADER: &str = concat!(
    include_str!("33_room.wgsl"),
    "\n",
    include_str!("34_bake_probes.wgsl")
);
const COARSE: [u32; 3] = [7, 4, 10];
const FINE: [u32; 3] = [9, 6, 9];
const COARSE_COUNT: u32 = COARSE[0] * COARSE[1] * COARSE[2];
const FINE_COUNT: u32 = FINE[0] * FINE[1] * FINE[2];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Bounce,
    Probes,
    Cascades,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum View {
    Combined,
    Direct,
    Indirect,
    Coverage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Estimator {
    Bounce,
    Coarse,
    Cascades,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Grid {
    minimum: [f32; 4],
    step: [f32; 4],
    shape_offset: [u32; 4],
}

impl Grid {
    fn new(minimum: Vec3, maximum: Vec3, shape: [u32; 3], offset: u32) -> Self {
        let intervals = Vec3::from_array(shape.map(|n| (n - 1) as f32));
        let step = (maximum - minimum) / intervals;
        Self {
            minimum: minimum.extend(0.).to_array(),
            step: step.extend(0.).to_array(),
            shape_offset: [shape[0], shape[1], shape[2], offset],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    camera: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    light: [f32; 4],
    display: [f32; 4],
    settings: [u32; 4],
    options: [u32; 4],
    coarse: Grid,
    fine: Grid,
}

#[derive(Clone, Copy, PartialEq)]
struct BakeKey {
    light: [f32; 4],
    samples: u32,
    partition: bool,
    focus_z: f32,
    fine: bool,
}

struct Target {
    extent: [u32; 2],
    #[cfg(test)]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    id: egui::TextureId,
}

struct Baker {
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
}

struct Renderer {
    state: egui_wgpu::RenderState,
    frame: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    baker: Option<Baker>,
    target: Option<Target>,
    cached_coarse: Option<BakeKey>,
    cached_fine: Option<BakeKey>,
    coarse_updates: u32,
    fine_updates: u32,
}

impl Renderer {
    fn new(state: &egui_wgpu::RenderState, stage: Stage) -> Self {
        let device = &state.device;
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GI frame"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cells = match stage {
            Stage::Bounce => 1,
            Stage::Probes => COARSE_COUNT,
            Stage::Cascades => COARSE_COUNT + FINE_COUNT,
        };
        let probes = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GI probe volumes"),
            size: 64 * u64::from(cells),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("GI ray traced display"),
            source: wgpu::ShaderSource::Wgsl(DISPLAY_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("GI ray traced display"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(gpu::IMAGE_FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let make_bindings = |layout: &wgpu::BindGroupLayout| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("GI frame and probes"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: probes.as_entire_binding(),
                    },
                ],
            })
        };
        let bindings = make_bindings(&pipeline.get_bind_group_layout(0));
        let baker = (stage != Stage::Bounce).then(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("GI probe bake"),
                source: wgpu::ShaderSource::Wgsl(BAKE_SHADER.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("GI probe bake"),
                layout: None,
                module: &module,
                entry_point: Some("bake"),
                compilation_options: Default::default(),
                cache: None,
            });
            let bindings = make_bindings(&pipeline.get_bind_group_layout(0));
            Baker { pipeline, bindings }
        });
        Self {
            state: state.clone(),
            frame,
            pipeline,
            bindings,
            baker,
            target: None,
            cached_coarse: None,
            cached_fine: None,
            coarse_updates: 0,
            fine_updates: 0,
        }
    }

    fn resize(&mut self, extent: [u32; 2]) {
        if self
            .target
            .as_ref()
            .is_some_and(|target| target.extent == extent)
        {
            return;
        }
        let texture = gpu::texture(
            &self.state.device,
            extent,
            gpu::IMAGE_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let view = texture.create_view(&Default::default());
        let mut renderer = self.state.renderer.write();
        let device = &self.state.device;
        let id = if let Some(target) = self.target.as_ref() {
            renderer.update_egui_texture_from_wgpu_texture(
                device,
                &view,
                wgpu::FilterMode::Linear,
                target.id,
            );
            target.id
        } else {
            renderer.register_native_texture(device, &view, wgpu::FilterMode::Linear)
        };
        self.target = Some(Target {
            extent,
            #[cfg(test)]
            texture,
            view,
            id,
        });
    }

    fn render(
        &mut self,
        extent: [u32; 2],
        mut frame: Frame,
        bake: Option<BakeKey>,
    ) -> egui::TextureId {
        self.resize(extent);
        let target = self.target.as_ref().unwrap();
        let mut dispatch = 0;
        if let Some(key) = bake {
            let coarse = BakeKey {
                focus_z: 0.,
                fine: false,
                ..key
            };
            if self.cached_coarse != Some(coarse) {
                frame.options[2] = 1;
                self.cached_coarse = Some(coarse);
                self.coarse_updates += 1;
                dispatch = COARSE_COUNT;
            }
            if key.fine && self.cached_fine != Some(key) {
                frame.options[3] = 1;
                self.cached_fine = Some(key);
                self.fine_updates += 1;
                dispatch = COARSE_COUNT + FINE_COUNT;
            }
        }
        self.state
            .queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let mut encoder = self
            .state
            .device
            .create_command_encoder(&Default::default());
        if let Some(baker) = self.baker.as_ref().filter(|_| dispatch > 0) {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("trace incoming light at probes"),
                ..Default::default()
            });
            pass.set_pipeline(&baker.pipeline);
            pass.set_bind_group(0, &baker.bindings, &[]);
            pass.dispatch_workgroups(dispatch.div_ceil(64), 1, 1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shade room and composite GI"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        self.state.queue.submit([encoder.finish()]);
        target.id
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if let Some(target) = &self.target {
            self.state.renderer.write().free_texture(&target.id);
        }
    }
}

pub struct GiLab {
    stage: Stage,
    renderer: Renderer,
    display: View,
    estimator: Estimator,
    samples: u32,
    light_x: f32,
    light_z: f32,
    power: f32,
    exposure: f32,
    gain: f32,
    yaw: f32,
    dolly: f32,
    partition: bool,
    visibility: bool,
    focus_z: f32,
    transition: f32,
    blend: bool,
}

impl GiLab {
    pub fn new(context: &eframe::CreationContext<'_>, stage: Stage) -> Self {
        Self::with_state(
            context.wgpu_render_state.as_ref().expect("wgpu backend"),
            stage,
        )
    }

    fn with_state(state: &egui_wgpu::RenderState, stage: Stage) -> Self {
        Self {
            stage,
            renderer: Renderer::new(state, stage),
            display: View::Combined,
            estimator: match stage {
                Stage::Bounce => Estimator::Bounce,
                Stage::Probes => Estimator::Coarse,
                Stage::Cascades => Estimator::Cascades,
            },
            samples: if stage == Stage::Bounce { 24 } else { 96 },
            light_x: -0.65,
            light_z: -2.5,
            power: 32.,
            exposure: 0.,
            gain: 1.,
            yaw: 0.,
            dolly: 3.6,
            partition: false,
            visibility: false,
            focus_z: -2.0,
            transition: 0.55,
            blend: true,
        }
    }

    fn frame(&self, extent: [u32; 2]) -> (Frame, Option<BakeKey>) {
        let camera = Vec3::new(0., 1.60, self.dolly);
        let forward = Vec3::new(self.yaw.sin(), -0.12, -self.yaw.cos()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        let light = [self.light_x, 2.75, self.light_z, self.power];
        let fine_enabled = self.estimator == Estimator::Cascades;
        let coarse = Grid::new(
            Vec3::new(-2.4, 0.23, -5.8),
            Vec3::new(2.4, 2.87, 3.8),
            COARSE,
            0,
        );
        let fine = Grid::new(
            Vec3::new(-1.9, 0.23, self.focus_z - 1.65),
            Vec3::new(1.9, 2.87, self.focus_z + 1.65),
            FINE,
            COARSE_COUNT,
        );
        let bake = (self.estimator != Estimator::Bounce).then_some(BakeKey {
            light,
            samples: self.samples,
            partition: self.partition,
            focus_z: if fine_enabled { self.focus_z } else { 0. },
            fine: fine_enabled,
        });
        let frame = Frame {
            camera: camera.extend(0.).to_array(),
            forward: forward.extend(0.).to_array(),
            right: right.extend(0.).to_array(),
            up: up.extend(0.).to_array(),
            light,
            display: [
                extent[0] as f32 / extent[1] as f32,
                self.exposure,
                self.gain,
                self.transition,
            ],
            settings: [
                self.display as u32,
                self.estimator as u32,
                self.samples,
                u32::from(self.partition),
            ],
            options: [u32::from(self.visibility), u32::from(self.blend), 0, 0],
            coarse,
            fine,
        };
        (frame, bake)
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.heading(match self.stage {
            Stage::Bounce => "One diffuse bounce",
            Stage::Probes => "Irradiance probes",
            Stage::Cascades => "Two GI cascades",
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.display, View::Combined, "Combined");
            ui.selectable_value(&mut self.display, View::Direct, "Direct");
            ui.selectable_value(&mut self.display, View::Indirect, "Indirect");
            if self.stage == Stage::Cascades {
                ui.selectable_value(&mut self.display, View::Coverage, "Coverage");
            }
        });
        if self.stage != Stage::Bounce {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.estimator, Estimator::Bounce, "Ray reference");
                ui.selectable_value(&mut self.estimator, Estimator::Coarse, "Coarse grid");
                if self.stage == Stage::Cascades {
                    ui.selectable_value(&mut self.estimator, Estimator::Cascades, "Cascades");
                }
            });
            ui.checkbox(&mut self.visibility, "Test probe visibility");
        }
        if self.stage == Stage::Cascades {
            ui.add(egui::Slider::new(&mut self.focus_z, -4.0..=2.0).text("Fine volume Z"));
            ui.checkbox(&mut self.blend, "Blend cascade edge");
            if self.blend {
                ui.add(egui::Slider::new(&mut self.transition, 0.05..=1.4).text("Blend width"));
            }
            if self.display == View::Coverage {
                ui.label("Purple: coarse · green: fine · mixed: transition");
            }
        }
        ui.separator();
        let max_samples = if self.estimator == Estimator::Bounce {
            96
        } else {
            256
        };
        ui.add(egui::Slider::new(&mut self.samples, 4..=max_samples).text("Rays per estimate"));
        ui.add(egui::Slider::new(&mut self.light_x, -2.0..=2.0).text("Light X"));
        ui.add(egui::Slider::new(&mut self.light_z, -5.2..=3.0).text("Light Z"));
        ui.add(egui::Slider::new(&mut self.power, 0.0..=65.0).text("Light power"));
        ui.checkbox(&mut self.partition, "Thin occluder");
        ui.add(egui::Slider::new(&mut self.exposure, -3.0..=4.0).text("Exposure (EV)"));
        ui.add(egui::Slider::new(&mut self.gain, 0.0..=4.0).text("Indirect gain"));
        ui.separator();
        ui.add(egui::Slider::new(&mut self.yaw, -0.65..=0.65).text("Camera yaw"));
        ui.add(egui::Slider::new(&mut self.dolly, -0.3..=6.0).text("Camera Z"));
        if self.stage != Stage::Bounce {
            ui.label(format!(
                "Coarse: {COARSE_COUNT} probes · {} bakes",
                self.renderer.coarse_updates
            ));
            if self.stage == Stage::Cascades {
                ui.label(format!(
                    "Fine: {FINE_COUNT} probes · {} bakes",
                    self.renderer.fine_updates
                ));
            }
        }
    }
}

impl eframe::App for GiLab {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("gi controls")
            .default_size(285.)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.controls(ui));
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(
                ui.available_size().max(egui::vec2(1., 1.)),
                egui::Sense::drag(),
            );
            if response.dragged() {
                self.yaw = (self.yaw + response.drag_delta().x * 0.004).clamp(-0.65, 0.65);
            }
            if !ui.is_rect_visible(rect) {
                return;
            }
            let pixels = rect.size() * ui.ctx().pixels_per_point();
            let scale = (640. / pixels.max_elem()).min(1.);
            let extent = [
                (pixels.x * scale).round().max(1.) as u32,
                (pixels.y * scale).round().max(1.) as u32,
            ];
            let (frame, bake) = self.frame(extent);
            let id = self.renderer.render(extent, frame, bake);
            egui::Image::new((id, rect.size())).paint_at(ui, rect);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};

    const SIZE: [u32; 2] = [64, 64];

    fn read_pixels(renderer: &Renderer) -> Vec<u8> {
        let device = &renderer.state.device;
        let target = renderer.target.as_ref().unwrap();
        let stride = SIZE[0] * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("GI image verification"),
            size: u64::from(stride * SIZE[1]),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(SIZE[1]),
                },
            },
            wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
        );
        renderer.state.queue.submit([encoder.finish()]);
        let (send, receive) = mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        receive.recv().unwrap().unwrap();
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    }

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn all_three_gi_stages_render_and_cache() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let renderer = egui_wgpu::Renderer::new(&device, gpu::IMAGE_FORMAT, Default::default());
        let state = egui_wgpu::RenderState {
            instance,
            adapter,
            available_adapters: Vec::new(),
            device,
            queue,
            target_format: gpu::IMAGE_FORMAT,
            renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
        };
        for stage in [Stage::Bounce, Stage::Probes, Stage::Cascades] {
            let scope = state.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut lab = GiLab::with_state(&state, stage);
            if let Some(error) = pollster::block_on(scope.pop()) {
                panic!("GI pipeline validation failed: {error}");
            }
            let scope = state.device.push_error_scope(wgpu::ErrorFilter::Validation);
            lab.samples = 32;
            lab.display = View::Direct;
            let (frame, key) = lab.frame(SIZE);
            let id = lab.renderer.render(SIZE, frame, key);
            let direct = read_pixels(&lab.renderer);
            lab.display = View::Indirect;
            let (frame, key) = lab.frame(SIZE);
            assert_eq!(id, lab.renderer.render(SIZE, frame, key));
            let indirect = read_pixels(&lab.renderer);
            if let Some(error) = pollster::block_on(scope.pop()) {
                panic!("GI draw validation failed: {error}");
            }
            assert!(direct != indirect, "direct and indirect images match");
            // The lower center of the image is the neutral floor. Color there must come
            // from the lit walls, not from the floor material itself.
            let warm_floor_pixels = (46..60)
                .flat_map(|row| (13..29).map(move |col| (row * 64 + col) * 4))
                .filter(|&i| indirect[i] > 15 && indirect[i].saturating_sub(indirect[i + 1]) >= 6)
                .count();
            assert!(
                warm_floor_pixels >= 10,
                "neutral floor did not pick up reflected red light"
            );
            let coarse = lab.renderer.coarse_updates;
            let fine = lab.renderer.fine_updates;
            lab.yaw = 0.05;
            let (frame, key) = lab.frame(SIZE);
            lab.renderer.render(SIZE, frame, key);
            assert_eq!(
                (lab.renderer.coarse_updates, lab.renderer.fine_updates),
                (coarse, fine)
            );
            if stage == Stage::Cascades {
                lab.focus_z += 0.65;
                let (frame, key) = lab.frame(SIZE);
                lab.renderer.render(SIZE, frame, key);
                assert_eq!(
                    (lab.renderer.coarse_updates, lab.renderer.fine_updates),
                    (coarse, fine + 1)
                );
                lab.display = View::Coverage;
                let (frame, key) = lab.frame(SIZE);
                lab.renderer.render(SIZE, frame, key);
                let coverage = read_pixels(&lab.renderer);
                assert!(coverage.chunks_exact(4).any(|p| p[1] > p[2] && p[1] > 100));
                assert!(coverage.chunks_exact(4).any(|p| p[2] > p[1] && p[2] > 120));
            }
            lab.display = View::Indirect;
            lab.power = 0.;
            let (frame, key) = lab.frame(SIZE);
            lab.renderer.render(SIZE, frame, key);
            let unlit = read_pixels(&lab.renderer);
            assert!(unlit
                .chunks_exact(4)
                .all(|p| p[0] <= 14 && p[1] <= 14 && p[2] <= 14));
        }
    }
}
