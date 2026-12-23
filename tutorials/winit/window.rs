//! 가장 단순한 winit 창입니다. (원본: winit/examples/window.rs)
//!
//! 창을 하나 만들고, 들어오는 모든 WindowEvent를 로그로 찍고, 다시 그리라는 요청이
//! 오면 회색으로 칠합니다. 창을 움직이고, 키를 누르고, 크기를 바꿔 보며 어떤 이벤트가
//! 어떤 순서로 오는지 확인합니다.

use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::window::{Window, WindowId};

use crate::fill;

#[derive(Default)]
struct App {
    /// softbuffer 표면이 창을 소유합니다. 창은 `surface.window()`로 꺼냅니다.
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
}

impl ApplicationHandler for App {
    // 0.31의 can_create_surfaces()에 해당합니다. 창은 여기서부터 만들 수 있습니다.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let window = event_loop
            .create_window(Window::default_attributes())
            .expect("창을 만들지 못했습니다");

        // OwnedDisplayHandle은 EventLoop가 살아 있는 동안 유효한 디스플레이 핸들입니다.
        let context =
            Context::new(event_loop.owned_display_handle()).expect("softbuffer 컨텍스트 실패");
        let surface = Surface::new(&context, window).expect("softbuffer 표면 실패");
        self.surface = Some(surface);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        info!("{event:?}");
        match event {
            WindowEvent::CloseRequested => {
                info!("닫기 요청을 받아 종료합니다");
                event_loop.exit();
            }
            // 0.31에서는 SurfaceResized로 이름이 바뀝니다.
            WindowEvent::Resized(size) => {
                let surface = self.surface.as_mut().expect("표면 없이 Resized");
                fill::resize(surface, size);
                surface.window().request_redraw();
            }
            WindowEvent::RedrawRequested => {
                // 계속 그리지 않는 앱은 about_to_wait보다 여기서 그리는 편이 낫습니다.
                // OS가 요청하는 다시 그리기(가려졌다 드러남 등)도 여기로 오기 때문입니다.
                let surface = self.surface.as_mut().expect("표면 없이 RedrawRequested");
                fill::fill(surface);

                // 매 프레임 그리려면 여기서 다시 요청합니다.
                // surface.window().request_redraw();
            }
            _ => (),
        }
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    // 다른 실행 방식은 pump_events, run_on_demand 예제를 보세요.
    event_loop.run_app(&mut App::default())?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit window::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    use winit::event_loop::EventLoop;
    use winit::platform::windows::EventLoopBuilderExtWindows;

    use super::run;

    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        // 예제가 남기는 info! 로그를 터미널에 보여 줍니다. 이미 설정돼 있으면 그대로 둡니다.
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .try_init();

        // cargo test는 메인 스레드가 아닌 곳에서 테스트를 돌리므로 Windows에서 허용해 줍니다.
        let mut builder = EventLoop::builder();
        builder.with_any_thread(true);
        let event_loop = builder.build().expect("이벤트 루프를 만들지 못했습니다");

        // 창을 닫으면 run()이 돌아오고 테스트가 끝납니다.
        run(event_loop).expect("window 예제 실행 실패");
    }
}
