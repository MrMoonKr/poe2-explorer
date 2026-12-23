//! 같은 EventLoop를 두 번 실행합니다. (원본: winit/examples/run_on_demand.rs)
//!
//! run_app()은 한 번 부르면 프로세스가 끝날 때까지 돌아오지 않지만,
//! run_app_on_demand()는 exit()하면 돌아오고, 같은 루프로 다시 실행할 수 있습니다.
//! 예를 들어 설정 창을 띄웠다 닫은 뒤 다른 일을 하고 다시 창을 띄울 때 씁니다.
//!
//! 첫 창을 닫으면 5초 뒤 두 번째 창이 열립니다.
//!
//! 주의: 다시 실행하기 전에 창을 모두 없애야 합니다. 여기서는 CloseRequested에서 창을
//! 버리고, OS가 Destroyed를 보낸 뒤에 exit()합니다.

use std::error::Error;
use std::time::Duration;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{Window, WindowId};

use crate::fill;

struct App {
    context: Context<OwnedDisplayHandle>,
    idx: usize,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    window_id: Option<WindowId>,
}

impl ApplicationHandler for App {
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(surface) = self.surface.as_ref() {
            surface.window().request_redraw();
        }
    }

    // run_app_on_demand()를 부를 때마다 다시 불립니다.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let attributes = Window::default_attributes()
            .with_title(format!("{}번째 창", self.idx))
            .with_inner_size(LogicalSize::new(128.0, 128.0));
        let window = event_loop.create_window(attributes).unwrap();
        self.window_id = Some(window.id());
        self.surface = Some(Surface::new(&self.context, window).unwrap());
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if event == WindowEvent::Destroyed && self.window_id == Some(window_id) {
            info!("{}번째 창 Destroyed", self.idx);
            self.window_id = None;
            event_loop.exit();
            return;
        }

        let Some(surface) = self.surface.as_mut() else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                info!("{}번째 창 CloseRequested", self.idx);
                // 표면을 버리면 표면이 가진 창도 함께 사라지고, 곧 Destroyed가 옵니다.
                self.surface = None;
            }
            WindowEvent::RedrawRequested => fill::fill(surface),
            _ => (),
        }
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let mut event_loop = event_loop;

    let context = Context::new(event_loop.owned_display_handle())?;
    let mut app = App { context, idx: 1, surface: None, window_id: None };
    event_loop.run_app_on_demand(&mut app)?;

    info!("첫 번째 루프가 끝났습니다");
    info!("5초 기다립니다");
    std::thread::sleep(Duration::from_secs(5));

    app.idx += 1;
    event_loop.run_app_on_demand(&mut app)?;
    info!("두 번째 루프가 끝났습니다");
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit run_on_demand::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
