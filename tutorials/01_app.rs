// 앱 상태는 ui()가 호출될 때마다 같은 인스턴스에 유지됩니다.
use eframe::egui;

#[derive(Default)]
struct Counter {
    clicks: u32,
}

impl eframe::App for Counter {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            if ui.button("Count").clicked() {
                self.clicks += 1;
            }
            ui.label(format!("Clicks: {}", self.clicks));
        });
    }
}

pub fn create(_: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    Box::new(Counter::default())
}
