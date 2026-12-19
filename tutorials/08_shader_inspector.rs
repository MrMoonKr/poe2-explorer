use crate::basics::{self, Checker, Controls, Lesson};
use eframe::egui;

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    let state = basics::install(context);
    let checker = Checker::new(state);
    let mut controls = Controls::new();
    Box::new(Lesson(move |ui: &mut egui::Ui| {
        egui::Panel::left("controls").show(ui, |ui| {
            controls.widgets(ui);
            ui.image((checker.id, egui::vec2(96., 96.)));
            ui.label("Drag to move · wheel to rotate");
        });
        egui::CentralPanel::default().show(ui, |ui| controls.canvas(ui, true));
    }))
}
