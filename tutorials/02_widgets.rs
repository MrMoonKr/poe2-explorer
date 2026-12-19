use crate::basics::Lesson;
use eframe::egui;

pub fn create(_: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    let mut enabled = true;
    let mut value = 12.0;
    Box::new(Lesson(move |ui: &mut egui::Ui| {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.heading("Widget layout");
        });
        egui::Panel::left("controls")
            .resizable(true)
            .show(ui, |ui| {
                ui.checkbox(&mut enabled, "Show list");
                ui.add(egui::Slider::new(&mut value, 1.0..=50.0));
                ui.add(egui::DragValue::new(&mut value).range(1.0..=50.0));
            });
        egui::CentralPanel::default().show(ui, |ui| {
            if enabled {
                egui::ScrollArea::vertical().show_rows(ui, 22.0, value as usize, |ui, rows| {
                    for row in rows {
                        ui.push_id(row, |ui| {
                            ui.label(format!("Item {}", row + 1));
                        });
                    }
                });
            }
        });
    }))
}
