//! 탐색기에서 파일을 끌어다 창에 놓습니다. (원본: winit/examples/dnd.rs)
//!
//! 파일을 창 위로 끌고 오면 창이 파랗게 바뀌고, 놓으면 경로와 내용을 로그로 찍습니다.
//! PNG/JPEG이면 이미지 크기를, 아니면 파일 크기를 보여 줍니다.
//! 여러 파일을 한 번에 끌면 파일마다 이벤트가 하나씩 옵니다.
//!
//! 0.31과 다른 점: master의 예제는 새 데이터 전송 API(DataTransfer)로 텍스트, HTML, 이미지를
//! 받고 창에서 끌어내기(start_drag)도 합니다. 0.30에는 파일 경로를 받는 세 이벤트만 있습니다.
//!   HoveredFile(path)       파일이 창 위에 들어옴
//!   HoveredFileCancelled    놓지 않고 나감
//!   DroppedFile(path)       놓음
//! Windows에서는 `with_drag_and_drop(true)`(기본값)일 때 OLE 끌어다 놓기가 켜집니다.

use std::error::Error;
use std::path::Path;

use softbuffer::{Context, Surface};
use tracing::{info, warn};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::window::{Window, WindowId};

use crate::fill;

const HOVER_COLOR: u32 = 0xff1f_3a5f;

#[derive(Default)]
struct Application {
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    /// 지금 창 위에 끌고 온 파일 수.
    hovered: usize,
}

impl Application {
    fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes =
            Window::default_attributes().with_title("파일을 이 창에 끌어다 놓으세요");
        let window = event_loop.create_window(attributes).unwrap();
        let context = Context::new(event_loop.owned_display_handle()).unwrap();
        self.surface = Some(Surface::new(&context, window).unwrap());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::HoveredFile(ref path) => {
                info!("HoveredFile: {}", path.display());
                self.hovered += 1;
                self.redraw();
            }
            WindowEvent::HoveredFileCancelled => {
                info!("HoveredFileCancelled");
                self.hovered = 0;
                self.redraw();
            }
            WindowEvent::DroppedFile(ref path) => {
                info!("DroppedFile: {}", path.display());
                describe(path);
                self.hovered = self.hovered.saturating_sub(1);
                self.redraw();
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                info!("winit 0.30에는 창에서 끌어내기(start_drag)가 없습니다. 0.31부터 지원됩니다.");
            }
            WindowEvent::RedrawRequested => {
                let color = if self.hovered > 0 { HOVER_COLOR } else { fill::DEFAULT_COLOR };
                fill::fill_with_color(self.surface.as_mut().unwrap(), color);
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            _ => {}
        }
    }
}

/// 놓은 파일이 이미지면 크기를, 아니면 바이트 수를 찍습니다.
fn describe(path: &Path) {
    if path.is_dir() {
        info!("  폴더입니다");
        return;
    }
    let image = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|err| err.to_string())
        .and_then(|reader| match reader.format() {
            Some(format) => reader.decode().map(|img| (format, img)).map_err(|e| e.to_string()),
            None => Err("이미지가 아닙니다".into()),
        });
    match image {
        Ok((format, image)) => {
            info!("  {format:?} 이미지 ({}x{})", image.width(), image.height());
        }
        Err(reason) => match std::fs::metadata(path) {
            Ok(meta) => info!("  {} 바이트 ({reason})", meta.len()),
            Err(err) => warn!("  읽지 못했습니다: {err}"),
        },
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    event_loop.run_app(&mut Application::default())?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit dnd::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
