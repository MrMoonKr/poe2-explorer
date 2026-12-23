//! 클립보드에 복사하고 붙여넣습니다. (원본: winit/examples/clipboard.rs)
//!
//! - C: "Winit example"을 일반 텍스트와 HTML 두 형식으로 복사합니다.
//!   메모장에 붙이면 텍스트가, 워드나 메일 편집기에 붙이면 굵은 글씨가 됩니다.
//! - V: 클립보드의 텍스트를 읽어 로그로 찍습니다. 다른 앱에서 복사한 뒤 눌러 보세요.
//!
//! 0.31과 다른 점: master는 winit 자체의 클립보드 API(set_clipboard, fetch_data_transfer)를
//! 씁니다. 0.30의 winit에는 클립보드가 없으므로, egui/eframe가 쓰는 것과 같은 arboard
//! 크레이트로 대신합니다. (master의 P/가운데 클릭 = X11·Wayland primary selection은
//! Windows에 없어서 뺐습니다.)

use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::{error, info};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::Key;
use winit::window::{Window, WindowId};

use crate::fill;

struct Application {
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    /// 앱이 사는 동안 하나를 들고 있습니다. (Linux에서는 복사한 내용을 이 객체가 내어 줍니다.)
    clipboard: Option<arboard::Clipboard>,
}

impl Application {
    fn copy(&mut self) {
        let Some(clipboard) = self.clipboard.as_mut() else { return };
        let text = "Winit example";
        let html = format!("<strong>{text}</strong>");
        match clipboard.set().html(html.as_str(), Some(text)) {
            Ok(()) => info!("복사했습니다"),
            Err(err) => error!("클립보드에 쓰지 못했습니다: {err}"),
        }
    }

    fn paste(&mut self) {
        let Some(clipboard) = self.clipboard.as_mut() else { return };
        match clipboard.get_text() {
            Ok(text) => info!("붙여넣기: {text:?}"),
            Err(arboard::Error::ContentNotAvailable) => info!("클립보드에 텍스트가 없습니다"),
            Err(err) => error!("클립보드를 읽지 못했습니다: {err}"),
        }
    }
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes = Window::default_attributes().with_title("clipboard (C: 복사, V: 붙여넣기)");
        let window = event_loop.create_window(attributes).unwrap();
        let context = Context::new(event_loop.owned_display_handle()).unwrap();
        self.surface = Some(Surface::new(&context, window).unwrap());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                match event.logical_key.as_ref() {
                    Key::Character("c") => self.copy(),
                    Key::Character("v") => self.paste(),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => fill::fill(self.surface.as_mut().unwrap()),
            WindowEvent::CloseRequested => event_loop.exit(),
            _ => {}
        }
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    info!("'C': 클립보드에 복사");
    info!("'V': 클립보드에서 붙여넣기");

    let clipboard = arboard::Clipboard::new()
        .inspect_err(|err| error!("클립보드를 열지 못했습니다: {err}"))
        .ok();
    let mut app = Application { surface: None, clipboard };
    event_loop.run_app(&mut app)?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit clipboard::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
