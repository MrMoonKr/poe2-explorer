use eframe::{
    egui,
    egui_wgpu::{self, wgpu},
};
use glam::{Mat4, Vec3};

use crate::gpu::{self, PaintTriangle, Uniform};

#[derive(Default)]
pub struct Controls {
    pub angle: f32,
    pub color: [f32; 3],
    pub offset: egui::Vec2,
}

impl Controls {
    pub fn new() -> Self {
        Self {
            color: [0.35, 0.8, 1.],
            ..Default::default()
        }
    }

    pub fn widgets(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Slider::new(&mut self.angle, -3.14..=3.14).text("Rotation"));
        ui.color_edit_button_rgb(&mut self.color);
    }

    pub fn canvas(&mut self, ui: &mut egui::Ui, interactive: bool) {
        let sense = if interactive {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size().max(egui::vec2(1., 1.)), sense);
        if response.dragged() {
            self.offset += response.drag_delta() * 2.0 / rect.size();
        }
        if interactive && response.hovered() {
            self.angle += ui.input(|i| i.smooth_scroll_delta.y) * 0.005;
        }
        let matrix = Mat4::from_translation(Vec3::new(self.offset.x, -self.offset.y, 0.))
            * Mat4::from_scale(Vec3::new(
                (rect.height() / rect.width()).min(1.),
                (rect.width() / rect.height()).min(1.),
                1.,
            ))
            * Mat4::from_rotation_z(self.angle);
        let uniform = Uniform::new(matrix, self.color, 0, Vec3::Z);
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            PaintTriangle(uniform),
        ));
    }
}

pub struct Lesson<F>(pub F);

impl<F: FnMut(&mut egui::Ui)> eframe::App for Lesson<F> {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        (self.0)(ui);
    }
}

pub fn install<'a>(context: &'a eframe::CreationContext<'_>) -> &'a egui_wgpu::RenderState {
    let state = context
        .wgpu_render_state
        .as_ref()
        .expect("tutorials use a wgpu backend");
    gpu::Triangle::install(state);
    state
}

pub struct Checker {
    state: egui_wgpu::RenderState,
    pub id: egui::TextureId,
}

impl Checker {
    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        let size = [32, 32];
        let mut pixels = Vec::new();
        for y in 0..size[1] {
            for x in 0..size[0] {
                pixels.extend(if ((x / 4) + (y / 4)) % 2 == 0 {
                    [55, 190, 240, 255]
                } else {
                    [20, 29, 47, 255]
                });
            }
        }
        Self::from_rgba(state, size, &pixels)
    }

    pub fn from_rgba(state: &egui_wgpu::RenderState, size: [u32; 2], pixels: &[u8]) -> Self {
        let premultiplied: Vec<_> = pixels
            .chunks_exact(4)
            .flat_map(|pixel| {
                egui::Color32::from_rgba_unmultiplied(pixel[0], pixel[1], pixel[2], pixel[3])
                    .to_array()
            })
            .collect();
        let texture = gpu::texture(
            &state.device,
            size,
            gpu::IMAGE_FORMAT,
            wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        state.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &premultiplied,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: Some(size[1]),
            },
            wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&Default::default());
        let id = state.renderer.write().register_native_texture(
            &state.device,
            &view,
            wgpu::FilterMode::Nearest,
        );
        Self {
            state: state.clone(),
            id,
        }
    }
}

impl Drop for Checker {
    fn drop(&mut self) {
        self.state.renderer.write().free_texture(&self.id);
    }
}
