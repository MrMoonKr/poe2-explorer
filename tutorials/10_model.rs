use eframe::egui;
use glam::{Mat4, Vec3};

use crate::{
    gpu::{Instance, Uniform},
    viewport::Viewport,
    week12::draw_axes,
    week13::import_mesh,
};

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Topic {
    Camera,
    Texture,
    Grid,
    Mesh,
    Lights,
    Material,
    Viewer,
}

pub struct Model {
    topic: Topic,
    view: Viewport,
    color: [f32; 3],
    metallic: f32,
    roughness: f32,
    point_light: f32,
    packed_strength: f32,
    flip_green: bool,
    normal_debug: bool,
    fresnel_fit: bool,
    status: String,
}

impl Model {
    pub fn new(context: &eframe::CreationContext<'_>, topic: Topic) -> Self {
        Self {
            topic,
            view: Viewport::new(
                context.wgpu_render_state.as_ref().expect("wgpu backend"),
                topic >= Topic::Viewer,
            ),
            color: [0.45, 0.79, 1.],
            metallic: 0.2,
            roughness: 0.45,
            point_light: 4.,
            packed_strength: 0.7,
            flip_green: false,
            normal_debug: false,
            fresnel_fit: true,
            status: String::new(),
        }
    }
}

impl eframe::App for Model {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("model_controls")
            .resizable(self.topic >= Topic::Texture)
            .show(ui, |ui| {
                ui.label("Right drag to orbit · wheel to zoom");
                match self.topic {
                    Topic::Camera => {
                        ui.label("Hold right button and use WASD to move");
                    }
                    Topic::Texture => {
                        ui.label("Drag this panel edge to resize the render target");
                    }
                    _ => {}
                }
                if self.topic >= Topic::Mesh && ui.button("Open glTF").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("glTF", &["gltf", "glb"])
                        .pick_file()
                    {
                        match import_mesh(&path) {
                            Ok(mesh) => {
                                self.view.replace_mesh(mesh);
                                self.status = path.display().to_string();
                            }
                            Err(error) => self.status = error,
                        }
                    }
                }
                if self.topic >= Topic::Lights {
                    ui.add(
                        egui::Slider::new(&mut self.point_light, 0.0..=12.0).text("Point light"),
                    );
                }
                if self.topic >= Topic::Material {
                    ui.color_edit_button_rgb(&mut self.color);
                    ui.add(egui::Slider::new(&mut self.metallic, 0.0..=1.0).text("Metallic"));
                    ui.add(egui::Slider::new(&mut self.roughness, 0.08..=1.0).text("Roughness"));
                    ui.add(
                        egui::Slider::new(&mut self.packed_strength, 0.0..=1.0).text("Packed map"),
                    );
                    ui.checkbox(&mut self.flip_green, "Flip normal G");
                    ui.checkbox(&mut self.normal_debug, "Show normals");
                    ui.checkbox(&mut self.fresnel_fit, "Fresnel exp2 fit");
                }
                if self.topic >= Topic::Viewer {
                    ui.add(
                        egui::Slider::new(&mut self.view.exposure, -3.0..=3.0)
                            .text("Exposure (EV)"),
                    );
                    ui.checkbox(&mut self.view.tonemap, "Tonemap");
                }
                ui.label(&self.status);
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let mode = if self.topic >= Topic::Material {
                3
            } else if self.topic >= Topic::Lights {
                2
            } else {
                1
            };
            let mut uniform = Uniform::new(Mat4::IDENTITY, self.color, mode, Vec3::ZERO);
            uniform.material = [mode as f32, self.metallic, self.roughness, self.point_light];
            uniform.surface = [
                self.packed_strength,
                self.flip_green as u8 as f32,
                self.normal_debug as u8 as f32,
                self.fresnel_fit as u8 as f32,
            ];
            let mut instances = vec![Instance::new(Vec3::ZERO, 1.0, [1.; 4])];
            if self.topic >= Topic::Grid {
                // The initial cube mesh also supplies the floor. The same mesh is used for
                // every instance, so remove the floor after importing a model.
                if self.status.is_empty() {
                    instances.push(Instance::new(
                        Vec3::new(0., -15.6, 0.),
                        30.0,
                        [1., 1., 1., -1.],
                    ));
                }
            }
            let (response, _) = self.view.show(ui, uniform, &instances, true);
            if self.topic >= Topic::Grid {
                draw_axes(ui, response.rect, &self.view.camera);
            }
        });
    }
}
