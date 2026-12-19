use crate::editor::{Editor, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Editor::new(context, Topic::Inspector))
}

use crate::scene::Entity;
use eframe::egui;
pub(crate) trait Inspectable {
    fn inspect(&mut self, ui: &mut egui::Ui) -> bool;
}

impl Inspectable for Entity {
    fn inspect(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = ui.text_edit_singleline(&mut self.name).changed();
        ui.horizontal(|ui| {
            for (axis, value) in [
                ("X", &mut self.position.x),
                ("Y", &mut self.position.y),
                ("Z", &mut self.position.z),
            ] {
                changed |= ui
                    .add(egui::DragValue::new(value).speed(0.02).prefix(axis))
                    .changed();
            }
        });
        changed |= ui
            .add(
                egui::DragValue::new(&mut self.angle)
                    .speed(0.03)
                    .prefix("Yaw "),
            )
            .changed();
        changed |= ui
            .add(
                egui::DragValue::new(&mut self.scale)
                    .speed(0.02)
                    .range(0.05..=10.0)
                    .prefix("Scale "),
            )
            .changed();
        changed |= ui.color_edit_button_rgb(&mut self.color).changed();
        if let Some(asset) = &self.asset {
            ui.label(asset.display().to_string());
        }
        changed
    }
}
