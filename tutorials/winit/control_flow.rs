//! ControlFlow가 이벤트 루프의 잠과 깨어남을 어떻게 바꾸는지 봅니다.
//! (원본: winit/examples/control_flow.rs)
//!
//! - 1: Wait      이벤트가 올 때까지 잠듭니다. CPU 0%.
//! - 2: WaitUntil 이벤트가 없어도 100ms마다 깨어납니다. (StartCause::ResumeTimeReached)
//! - 3: Poll      잠들지 않고 계속 돕니다. 여기서는 100ms씩 일부러 쉬어 로그 폭주를 막습니다.
//! - R: 루프가 잠들기 직전마다 request_redraw()를 부를지 켜고 끕니다.
//! - Esc: 종료
//!
//! 로그의 new_events 원인(StartCause)을 모드마다 비교해 봅니다.

use std::error::Error;
use std::thread;
use std::time::{Duration, Instant};

use softbuffer::{Context, Surface};
use tracing::{info, warn};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::fill;

const WAIT_TIME: Duration = Duration::from_millis(100);
const POLL_SLEEP_TIME: Duration = Duration::from_millis(100);

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Wait,
    WaitUntil,
    Poll,
}

#[derive(Default)]
struct ControlFlowDemo {
    mode: Mode,
    request_redraw: bool,
    /// WaitUntil 중에 시간이 되기 전 다른 이벤트로 깨어났는지.
    /// 그럴 때 마감 시각을 다시 미루면 타이머가 영영 오지 않을 수 있어 그대로 둡니다.
    wait_cancelled: bool,
    close_requested: bool,
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
}

impl ApplicationHandler for ControlFlowDemo {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        info!("new_events: {cause:?}");

        self.wait_cancelled = match cause {
            StartCause::WaitCancelled { .. } => self.mode == Mode::WaitUntil,
            _ => false,
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes = Window::default_attributes().with_title(
            "1, 2, 3으로 ControlFlow 모드를, R로 다시 그리기 요청을 바꿉니다",
        );
        let window = event_loop.create_window(attributes).unwrap();
        let context = Context::new(event_loop.owned_display_handle()).unwrap();
        self.surface = Some(Surface::new(&context, window).unwrap());
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        info!("{event:?}");

        match event {
            WindowEvent::CloseRequested => {
                self.close_requested = true;
            }
            WindowEvent::KeyboardInput {
                event: KeyEvent { logical_key: key, state: ElementState::Pressed, .. },
                ..
            } => match key.as_ref() {
                Key::Character("1") => {
                    self.mode = Mode::Wait;
                    warn!("mode: {:?}", self.mode);
                }
                Key::Character("2") => {
                    self.mode = Mode::WaitUntil;
                    warn!("mode: {:?}", self.mode);
                }
                Key::Character("3") => {
                    self.mode = Mode::Poll;
                    warn!("mode: {:?}", self.mode);
                }
                Key::Character("r") => {
                    self.request_redraw = !self.request_redraw;
                    warn!("request_redraw: {}", self.request_redraw);
                }
                Key::Named(NamedKey::Escape) => {
                    self.close_requested = true;
                }
                _ => (),
            },
            WindowEvent::RedrawRequested => {
                fill::fill(self.surface.as_mut().unwrap());
            }
            _ => (),
        }
    }

    // 이번 묶음의 이벤트를 다 처리했고 이제 잠들 차례입니다. 다음에 언제 깨어날지 정합니다.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.request_redraw && !self.wait_cancelled && !self.close_requested {
            self.surface.as_ref().unwrap().window().request_redraw();
        }

        match self.mode {
            Mode::Wait => event_loop.set_control_flow(ControlFlow::Wait),
            Mode::WaitUntil => {
                if !self.wait_cancelled {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + WAIT_TIME));
                }
            }
            Mode::Poll => {
                thread::sleep(POLL_SLEEP_TIME);
                event_loop.set_control_flow(ControlFlow::Poll);
            }
        };

        if self.close_requested {
            event_loop.exit();
        }
    }
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    info!("'1': Wait 모드");
    info!("'2': WaitUntil 모드");
    info!("'3': Poll 모드");
    info!("'R': request_redraw() 호출 켜고 끄기");
    info!("'Esc': 창 닫기");

    event_loop.run_app(&mut ControlFlowDemo::default())?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit control_flow::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
