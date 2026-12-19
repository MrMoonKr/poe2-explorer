use crate::basics::{self, Controls, Lesson};
use eframe::egui;

pub fn create(context: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    basics::install(context);
    let mut controls = Controls::new();
    Box::new(Lesson(move |ui: &mut egui::Ui| {
        egui::CentralPanel::default().show(ui, |ui| controls.canvas(ui, false));
    }))
}
