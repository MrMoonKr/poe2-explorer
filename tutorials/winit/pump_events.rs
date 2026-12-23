//! 내 루프가 주인이고, winit 이벤트는 필요할 때 퍼 옵니다. (원본: winit/examples/pump_events.rs)
//!
//! run_app()은 루프의 주도권을 winit에 넘기지만, pump_app_events()는 쌓인 이벤트만
//! 처리하고 바로 돌아옵니다. 이미 자기 메인 루프가 있는 엔진에 winit을 붙일 때 씁니다.
//!
//! 매 바퀴 "Update()"가 찍히는 것이 우리 쪽 게임 로직 자리입니다.

use std::error::Error;
use std::thread::sleep;
use std::time::Duration;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{Window, WindowId};

use crate::fill;

#[derive(Default)]
struct PumpDemo {
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
}

impl ApplicationHandler for PumpDemo {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes = Window::default_attributes().with_title("pump_events");
        let window = event_loop.create_window(attributes).unwrap();
        let context = Context::new(event_loop.owned_display_handle()).unwrap();
        self.surface = Some(Surface::new(&context, window).unwrap());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        info!("{event:?}");

        let Some(surface) = self.surface.as_mut() else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                fill::fill(surface);
                surface.window().request_redraw();
            }
            _ => (),
        }
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let mut event_loop = event_loop;
    let mut app = PumpDemo::default();

    loop {
        // 타임아웃 0: 쌓인 이벤트만 처리하고 기다리지 않습니다.
        let timeout = Some(Duration::ZERO);
        let status = event_loop.pump_app_events(timeout, &mut app);

        if let PumpStatus::Exit(exit_code) = status {
            info!("종료 코드 {exit_code}");
            return Ok(());
        }

        // 1/60초 동안 앱 작업을 하는 셈입니다.
        // pump_app_events는 막히지 않으므로, 이렇게 직접 속도를 조절해야 CPU를 다 쓰지 않습니다.
        info!("Update()");
        sleep(Duration::from_millis(16));
    }
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit pump_events::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
