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

// VS Code(rust-analyzer)에서 아래 함수 위의 "▶ Run Test | ⚙ Debug"를 누르면
// Counter 창 하나만 띄워 디버깅할 수 있습니다. 창을 닫으면 테스트가 끝납니다.
// 터미널에서는: cargo test --bin explorer-tutorials week1 -- --ignored
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn run_counter() {
        let options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: egui::ViewportBuilder::default().with_inner_size([400., 300.]),
            // cargo test는 메인 스레드가 아닌 곳에서 테스트를 돌립니다.
            // Windows의 winit은 기본적으로 그걸 막으므로 허용해 줍니다.
            event_loop_builder: Some(Box::new(|builder| {
                #[cfg(windows)]
                {
                    use winit::platform::windows::EventLoopBuilderExtWindows;
                    builder.with_any_thread(true);
                }
                #[cfg(not(windows))]
                let _ = builder;
            })),
            ..Default::default()
        };
        eframe::run_native("01 Counter", options, Box::new(|cc| Ok(create(cc)))).unwrap();
    }
}
