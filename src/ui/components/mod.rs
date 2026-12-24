pub mod badge;
pub mod button;
pub mod card;
pub mod input;
pub mod modal;

pub use badge::badge;
pub use card::card;

/// Hint text for an empty field, dim enough not to read as a value.
pub fn hint(ui: &eframe::egui::Ui, text: &str) -> eframe::egui::RichText {
    eframe::egui::RichText::new(text).color(modal::shade(ui.visuals().dark_mode, [104, 104, 112], [150, 150, 160]))
}

/// A count with a comma between each three digits.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let groups: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap_or_default()).collect();
    groups.join(",")
}

pub fn modal_section(ui: &mut egui::Ui, label: &str) {
    ui.add_space(6.0);
    let color = if ui.visuals().dark_mode {
        eframe::egui::Color32::from_rgb(113, 113, 122)
    } else {
        eframe::egui::Color32::from_rgb(80, 80, 90)
    };
    ui.label(
        eframe::egui::RichText::new(label)
            .size(10.5)
            .monospace()
            .color(color),
    );
    ui.add_space(1.0);
}

/// Width a details panel leaves for the model: its files and animations on the left, and the view itself.
const MODEL_ROOM: f32 = 640.0;

/// A resizable right panel of details beside a model. What cannot wrap in it scrolls sideways:
/// egui keeps a panel as wide as its content, so one long line would push the model out and undo every drag.
pub fn details_panel(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let widest = (ui.available_width() - MODEL_ROOM).max(240.0);
    egui::Panel::right(egui::Id::unique(id)).resizable(true).default_size(320.0).max_size(widest).show(ui, |ui| {
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, add);
    });
}
