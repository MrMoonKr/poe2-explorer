use crate::basics::Lesson;
use eframe::egui;
use glam::{Mat4, Vec3};

pub fn create(_: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    let mut x = 0.0;
    Box::new(Lesson(move |ui: &mut egui::Ui| {
        ui.add(egui::Slider::new(&mut x, -2.0..=2.0).text("Model translation"));
        let local = Vec3::new(0.5, 0., 0.);
        let world = Mat4::from_translation(Vec3::X * x).transform_point3(local);
        let view = Mat4::look_at_rh(Vec3::Z * 5., Vec3::ZERO, Vec3::Y).transform_point3(world);
        let clip = Mat4::perspective_rh(0.8, 1., 0.05, 100.) * view.extend(1.);
        for text in [
            format!("Local {local:.2}"),
            format!("World {world:.2}"),
            format!("View {view:.2}"),
            format!("Clip {clip:.2}"),
            format!("NDC {:.2}", clip.truncate() / clip.w),
        ] {
            ui.monospace(text);
        }
    }))
}
