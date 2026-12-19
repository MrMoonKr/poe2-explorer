use eframe::egui;

pub fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::NONE
    .fill(ui.visuals().widgets.noninteractive.bg_fill)
    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
    .inner_margin(egui::Margin::same(10))
    .corner_radius(egui::CornerRadius::same(6))
        .show(ui, |ui| add_contents(ui))
        .inner
}
