//! 부모 창의 클라이언트 영역 안에 자식 창을 만듭니다. (원본: winit/examples/child_window.rs)
//!
//! 부모 창에서 아무 키나 누르면 128×96 자식 창이 하나씩 생깁니다. 다섯 개마다 줄을 바꿉니다.
//! Windows에서는 WS_CHILD 창이 됩니다. 자식 창은 부모 안에 잘려 그려지고 부모와 함께
//! 움직이며, 좌표는 부모의 클라이언트 영역 기준입니다.
//!
//! 커서를 자식 창 위로 옮기면 어느 창에 CursorEntered가 오는지 로그로 확인할 수 있습니다.

use std::collections::HashMap;
use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{Window, WindowId};

use crate::fill;

struct WindowData {
    surface: Surface<OwnedDisplayHandle, Window>,
    color: u32,
}

impl WindowData {
    fn new(context: &Context<OwnedDisplayHandle>, window: Window, color: u32) -> Self {
        Self { surface: Surface::new(context, window).unwrap(), color }
    }
}

struct Application {
    context: Context<OwnedDisplayHandle>,
    parent_window_id: Option<WindowId>,
    windows: HashMap<WindowId, WindowData>,
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.parent_window_id.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("부모 창 (아무 키나 누르면 자식 창)")
            .with_position(LogicalPosition::new(0.0, 0.0))
            .with_inner_size(LogicalSize::new(640.0f32, 480.0f32));
        let window = event_loop.create_window(attributes).unwrap();
        info!("부모 창 id: {:?}", window.id());
        self.parent_window_id = Some(window.id());

        self.windows.insert(window.id(), WindowData::new(&self.context, window, 0xffbb_bbbb));
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.windows.clear();
                event_loop.exit();
            }
            // 0.31에서는 PointerEntered로 이름이 바뀝니다.
            WindowEvent::CursorEntered { .. } => {
                info!("커서가 {window_id:?} 창에 들어왔습니다");
            }
            WindowEvent::KeyboardInput {
                event: KeyEvent { state: ElementState::Pressed, .. },
                ..
            } => {
                let child_index = self.windows.len() - 1;
                let child_color = 0xff00_0000 + 3_u32.pow((child_index + 2).rem_euclid(16) as u32);

                let parent = self.windows.get(&self.parent_window_id.unwrap()).unwrap();
                let child_window =
                    spawn_child_window(parent.surface.window(), event_loop, child_index);
                let child_id = child_window.id();
                info!("자식 창을 만들었습니다: {child_id:?}");
                self.windows
                    .insert(child_id, WindowData::new(&self.context, child_window, child_color));
            }
            WindowEvent::RedrawRequested => {
                if let Some(window) = self.windows.get_mut(&window_id) {
                    if Some(window_id) == self.parent_window_id {
                        fill::fill(&mut window.surface);
                    } else {
                        fill::fill_with_color(&mut window.surface, window.color);
                    }
                }
            }
            _ => (),
        }
    }
}

fn spawn_child_window(parent: &Window, event_loop: &ActiveEventLoop, child_count: usize) -> Window {
    let parent = parent.window_handle().unwrap().as_raw();

    // 자식이 늘수록 x는 0*128 … 4*128을 돌고,
    let x = child_count.rem_euclid(5) as f64 * 128.0;
    // 다섯 개를 가로로 놓으면 새 줄을 시작합니다.
    let y = (child_count / 5) as f64 * 96.0;

    let attributes = Window::default_attributes()
        .with_title("자식 창")
        .with_inner_size(LogicalSize::new(128.0f32, 96.0))
        .with_position(LogicalPosition::new(x, y))
        .with_visible(true);
    // with_parent_window는 unsafe입니다. 넘기는 핸들이 살아 있는 창이어야 합니다.
    let attributes = unsafe { attributes.with_parent_window(Some(parent)) };

    event_loop.create_window(attributes).unwrap()
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let context = Context::new(event_loop.owned_display_handle())?;
    let mut app = Application { context, parent_window_id: None, windows: HashMap::new() };
    event_loop.run_app(&mut app)?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit child_window::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
