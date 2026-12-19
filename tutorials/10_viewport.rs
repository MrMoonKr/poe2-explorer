use std::{collections::BTreeMap, path::PathBuf};

use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::{Mat4, Vec3};

use crate::gpu::{self, Instance, Mesh, Pipeline, Target, Uniform};
use crate::week16::Present;
use crate::week32::Swarm;

pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub center: Vec3,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.4,
            distance: 5.0,
            center: Vec3::ZERO,
        }
    }
}

impl Camera {
    pub fn matrices(&self, aspect: f32) -> (Mat4, Vec3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let eye = self.center + self.distance * Vec3::new(sy * cp, sp, cy * cp);
        let view = Mat4::look_at_rh(eye, self.center, Vec3::Y);
        (
            Mat4::perspective_rh(50_f32.to_radians(), aspect, 0.05, 100.0) * view,
            eye,
        )
    }

    pub fn interact(&mut self, response: &egui::Response) {
        if response.dragged_by(egui::PointerButton::Secondary) {
            let delta = response.drag_delta();
            self.yaw -= delta.x * 0.01;
            self.pitch = (self.pitch + delta.y * 0.01).clamp(-1.5, 1.5);
        }
        if response.hovered() {
            let scroll = response.ctx.input(|i| i.smooth_scroll_delta.y);
            self.distance = (self.distance * (-scroll * 0.004).exp()).clamp(0.5, 35.0);
        }
        if response.dragged_by(egui::PointerButton::Secondary) {
            let movement = response.ctx.input(|i| {
                let axis = |a, b| i.key_down(a) as u8 as f32 - i.key_down(b) as u8 as f32;
                Vec3::new(
                    axis(egui::Key::D, egui::Key::A),
                    0.,
                    axis(egui::Key::S, egui::Key::W),
                ) * i.stable_dt.min(0.05)
                    * 4.
            });
            self.center += glam::Quat::from_rotation_y(self.yaw) * movement;
        }
    }
}

pub fn ray(rect: egui::Rect, pointer: egui::Pos2, view_projection: Mat4) -> (Vec3, Vec3) {
    let x = 2.0 * (pointer.x - rect.left()) / rect.width() - 1.0;
    let y = 1.0 - 2.0 * (pointer.y - rect.top()) / rect.height();
    let inverse = view_projection.inverse();
    let near = inverse.project_point3(Vec3::new(x, y, 0.));
    let far = inverse.project_point3(Vec3::new(x, y, 1.));
    (near, (far - near).normalize())
}

pub fn project(rect: egui::Rect, matrix: Mat4, world: Vec3) -> Option<egui::Pos2> {
    let clip = matrix * world.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(egui::pos2(
        rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(),
        rect.top() + (1.0 - ndc.y) * 0.5 * rect.height(),
    ))
}

pub struct Viewport {
    pub state: egui_wgpu::RenderState,
    pipeline: Pipeline,
    target: Option<Target>,
    pub camera: Camera,
    mesh: Mesh,
    shader: String,
    assets: BTreeMap<PathBuf, (Mesh, Pipeline)>,
    present: Option<Present>,
    pub exposure: f32,
    pub tonemap: bool,
}

impl Viewport {
    pub fn new(state: &egui_wgpu::RenderState, hdr: bool) -> Self {
        let mesh = Mesh::cube();
        let format = if hdr {
            gpu::HDR_FORMAT
        } else {
            gpu::IMAGE_FORMAT
        };
        let pipeline = Pipeline::new(state, format, true, &mesh, gpu::SHADER);
        Self {
            state: state.clone(),
            pipeline,
            target: None,
            camera: Camera::default(),
            mesh,
            shader: gpu::SHADER.to_owned(),
            assets: BTreeMap::new(),
            present: hdr.then(|| Present::new(&state.device)),
            exposure: 0.0,
            tonemap: true,
        }
    }

    fn format(&self) -> wgpu::TextureFormat {
        if self.present.is_some() {
            gpu::HDR_FORMAT
        } else {
            gpu::IMAGE_FORMAT
        }
    }

    pub fn replace_mesh(&mut self, mesh: Mesh) {
        self.pipeline = Pipeline::new(&self.state, self.format(), true, &mesh, &self.shader);
        self.mesh = mesh;
    }

    pub fn load_asset(&mut self, path: PathBuf, mesh: Mesh) {
        let pipeline = Pipeline::new(&self.state, self.format(), true, &mesh, &self.shader);
        self.assets.insert(path, (mesh, pipeline));
    }

    pub fn has_asset(&self, path: &std::path::Path) -> bool {
        self.assets.contains_key(path)
    }

    pub fn reload_shader(&mut self, shader: String) -> Result<(), String> {
        let scope = self
            .state
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = Pipeline::new(&self.state, self.format(), true, &self.mesh, &shader);
        let replacements: Vec<_> = self
            .assets
            .values()
            .map(|(mesh, _)| Pipeline::new(&self.state, self.format(), true, mesh, &shader))
            .collect();
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(error.to_string());
        }
        self.pipeline = pipeline;
        for ((_, existing), replacement) in self.assets.values_mut().zip(replacements) {
            *existing = replacement;
        }
        self.shader = shader;
        Ok(())
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        uniform: Uniform,
        instances: &[Instance],
        movable: bool,
    ) -> (egui::Response, Mat4) {
        self.show_batches(ui, uniform, instances, &BTreeMap::new(), movable, None)
    }

    pub fn show_batches(
        &mut self,
        ui: &mut egui::Ui,
        mut uniform: Uniform,
        instances: &[Instance],
        assets: &BTreeMap<PathBuf, Vec<Instance>>,
        movable: bool,
        swarm: Option<&Swarm>,
    ) -> (egui::Response, Mat4) {
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(egui::vec2(1., 1.)),
            egui::Sense::click_and_drag(),
        );
        if movable {
            self.camera.interact(&response);
        }
        let (matrix, eye) = self.camera.matrices(rect.width() / rect.height());
        if ui.is_rect_visible(rect) {
            uniform.view_projection = matrix.to_cols_array_2d();
            uniform.eye = eye.extend(1.).to_array();
            gpu::sync_target(
                &mut self.target,
                &self.state,
                rect,
                ui.ctx().pixels_per_point(),
                self.present.as_ref(),
            );
            let target = self.target.as_ref().unwrap();
            let batches = std::iter::once((&self.pipeline, instances)).chain(
                assets.iter().filter_map(|(path, instances)| {
                    self.assets
                        .get(path)
                        .map(|(_, pipeline)| (pipeline, instances.as_slice()))
                }),
            );
            let display = self
                .present
                .as_ref()
                .map(|present| (present, self.exposure, self.tonemap));
            gpu::render(
                &self.state,
                target,
                uniform,
                batches,
                display,
                swarm.map(|swarm| (&self.pipeline, swarm)),
            );
            egui::Image::new((target.id, rect.size())).paint_at(ui, rect);
        }
        (response, matrix)
    }
}

impl Drop for Viewport {
    fn drop(&mut self) {
        if let Some(target) = &self.target {
            self.state.renderer.write().free_texture(&target.id);
        }
    }
}
