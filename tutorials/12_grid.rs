use crate::model::{Model, Topic};

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Model::new(context, Topic::Grid))
}

use crate::viewport;
use eframe::egui;
use glam::Vec3;
pub(crate) fn draw_axes(ui: &egui::Ui, rect: egui::Rect, camera: &viewport::Camera) {
    let rotation =
        glam::Quat::from_rotation_y(-camera.yaw) * glam::Quat::from_rotation_x(camera.pitch);
    let origin = rect.right_top() + egui::vec2(-38., 38.);
    for (axis, label, color) in [
        (Vec3::X, "X", egui::Color32::LIGHT_RED),
        (Vec3::Y, "Y", egui::Color32::LIGHT_GREEN),
        (Vec3::Z, "Z", egui::Color32::LIGHT_BLUE),
    ] {
        let local = rotation * axis;
        let end = origin + egui::vec2(local.x, -local.y) * 22.;
        ui.painter().line_segment([origin, end], (2., color));
        ui.painter().text(
            end,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(11.),
            color,
        );
    }
}
