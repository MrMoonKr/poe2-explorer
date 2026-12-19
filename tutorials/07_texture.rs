use crate::basics::{Checker, Lesson};
use eframe::egui;

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    let state = context
        .wgpu_render_state
        .as_ref()
        .expect("wgpu backend")
        .clone();
    let mut texture = Checker::new(&state);
    let mut dimensions = [32, 32];
    let mut status = String::new();

    Box::new(Lesson(move |ui: &mut egui::Ui| {
        ui.heading("GPU texture registered in egui");
        if ui.button("Open PNG or JPEG").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Image", &["png", "jpg", "jpeg"])
                .pick_file()
            {
                match image::open(&path) {
                    Ok(image) => {
                        let size = [image.width(), image.height()];
                        let maximum = state.device.limits().max_texture_dimension_2d;
                        if size
                            .into_iter()
                            .all(|pixels| (1..=maximum).contains(&pixels))
                        {
                            let image = image.to_rgba8();
                            texture = Checker::from_rgba(&state, size, &image);
                            dimensions = size;
                            status.clear();
                        } else {
                            status = format!(
                                "The GPU supports textures up to {maximum} pixels per side"
                            );
                        }
                    }
                    Err(error) => status = error.to_string(),
                }
            }
        }
        ui.label(&status);
        let size = egui::vec2(dimensions[0] as f32, dimensions[1] as f32);
        ui.image((texture.id, size * (320.0 / size.max_elem())));
    }))
}
