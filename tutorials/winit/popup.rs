//! 팝업: 커서 위치에 테두리 없는 창을 띄우고 화면 밖으로 나가지 않게 합니다.
//! (원본: winit/examples/popup.rs)
//!
//! - A: 커서 위치에 팝업을 띄웁니다. 팝업 안에서 다시 A를 누르면 팝업 위에 팝업이 생깁니다.
//! - D: 마지막 팝업을 닫습니다.
//! - 방향키: 포커스가 있는 창을 10픽셀씩 옮깁니다.
//!
//! 창을 화면 오른쪽/아래 가장자리로 옮긴 뒤 A를 눌러 보세요. 팝업이 커서의 오른쪽 아래에
//! 들어갈 자리가 없으면 반대쪽으로 뒤집히고(flip), 그래도 안 되면 화면 안으로 밀립니다(slide).
//!
//! 0.31은 이것을 `WindowType::Popup`과 `WindowPositioner`(Wayland xdg_positioner와 같은 모델)로
//! OS에 맡깁니다. 0.30에는 없으므로 Windows에서는
//! - 테두리 없는 소유(owned) 창으로 팝업을 만들고 (`with_decorations(false)`, `with_owner_window`)
//! - 부모 클라이언트 좌표의 커서 위치를 화면 좌표로 바꾼 뒤
//! - 모니터 영역에 맞춰 뒤집기/밀기를 직접 계산합니다. (`constrain`)

use std::collections::HashMap;
use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::monitor::MonitorHandle;
use winit::platform::windows::WindowAttributesExtWindows;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::fill;

struct WindowData {
    surface: Surface<OwnedDisplayHandle, Window>,
    color: u32,
}

struct Application {
    context: Context<OwnedDisplayHandle>,
    main_window: Option<WindowId>,
    windows: HashMap<WindowId, WindowData>,
    popups: Vec<WindowId>,
    /// 가장 최근 팝업(없으면 메인 창) 안에서의 커서 위치. 다음 팝업의 기준점이 됩니다.
    position: Option<PhysicalPosition<f64>>,
}

impl Application {
    fn window(&self, id: WindowId) -> &Window {
        self.windows[&id].surface.window()
    }

    fn move_window(&self, (dx, dy): (i32, i32), window_id: WindowId) {
        let window = self.window(window_id);
        if let Ok(mut pos) = window.outer_position() {
            pos.x += dx;
            pos.y += dy;
            window.set_outer_position(pos);
        }
    }

    fn open_popup(&mut self, event_loop: &ActiveEventLoop) {
        let parent_id = self.popups.last().copied().or(self.main_window).unwrap();
        let index = self.windows.len() - 1;
        let color = 0xff00_0000 + 3_u32.pow((index + 2).rem_euclid(16) as u32);

        let popup = spawn_popup(self.window(parent_id), event_loop, self.position);
        let id = popup.id();
        let surface = Surface::new(&self.context, popup).unwrap();
        self.windows.insert(id, WindowData { surface, color });
        self.popups.push(id);
        // 새 팝업 안으로 커서가 들어오기 전까지는 기준점이 없습니다.
        self.position = None;
    }

    fn close(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        if Some(window_id) == self.main_window {
            // 팝업부터 없앱니다. 소유자가 먼저 사라지면 OS가 팝업을 대신 없애 버립니다.
            for id in self.popups.drain(..).rev() {
                self.windows.remove(&id);
            }
            self.windows.clear();
            event_loop.exit();
        } else if let Some(index) = self.popups.iter().position(|id| *id == window_id) {
            for id in self.popups.drain(index..).rev().collect::<Vec<_>>() {
                self.windows.remove(&id);
            }
        }
    }
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.main_window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("메인 창 (A: 팝업, D: 닫기, 방향키: 이동)")
            .with_position(LogicalPosition::new(0.0, 0.0))
            .with_inner_size(LogicalSize::new(600.0f32, 600.0f32));
        let window = event_loop.create_window(attributes).unwrap();
        let id = window.id();
        let surface = Surface::new(&self.context, window).unwrap();
        self.windows.insert(id, WindowData { surface, color: 0xffbb_bbbb });
        self.main_window = Some(id);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self.windows.contains_key(&window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.close(event_loop, window_id),
            WindowEvent::Destroyed => self.close(event_loop, window_id),
            WindowEvent::CursorEntered { .. } => {
                info!("커서가 {window_id:?} 창에 들어왔습니다");
            }
            WindowEvent::CursorMoved { position, .. } => {
                let tracked = self.popups.last().copied().or(self.main_window);
                self.position = (tracked == Some(window_id)).then(|| {
                    info!("물리 좌표: {position:?}");
                    position
                });
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent { state: ElementState::Released, physical_key: PhysicalKey::Code(code), .. },
                ..
            } => match code {
                KeyCode::KeyA => self.open_popup(event_loop),
                KeyCode::KeyD => {
                    if let Some(&last) = self.popups.last() {
                        self.close(event_loop, last);
                    }
                }
                KeyCode::ArrowLeft => self.move_window((-10, 0), window_id),
                KeyCode::ArrowUp => self.move_window((0, -10), window_id),
                KeyCode::ArrowRight => self.move_window((10, 0), window_id),
                KeyCode::ArrowDown => self.move_window((0, 10), window_id),
                _ => (),
            },
            WindowEvent::RedrawRequested => {
                let window = self.windows.get_mut(&window_id).unwrap();
                fill::fill_with_color(&mut window.surface, window.color);
            }
            _ => (),
        }
    }
}

fn spawn_popup(
    parent: &Window,
    event_loop: &ActiveEventLoop,
    cursor: Option<PhysicalPosition<f64>>,
) -> Window {
    let size: PhysicalSize<u32> = LogicalSize::new(300.0, 300.0).to_physical(parent.scale_factor());

    // 기준점(anchor): 부모 클라이언트 영역의 커서 위치를 화면 좌표로 바꿉니다.
    // 커서가 부모 밖에 있었다면 클라이언트 영역의 왼쪽 위를 씁니다.
    let origin = parent.inner_position().unwrap_or_default();
    let cursor = cursor.unwrap_or_default();
    let anchor = PhysicalPosition::new(origin.x + cursor.x as i32, origin.y + cursor.y as i32);
    let position = constrain(anchor, size, parent.current_monitor());
    info!("팝업 기준점 {anchor:?} → 위치 {position:?}");

    let mut attributes = Window::default_attributes()
        .with_title("팝업")
        .with_inner_size(size)
        .with_position(position)
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(true)
        .with_active(true) // 키보드 포커스를 가져옵니다.
        .with_skip_taskbar(true);

    if let RawWindowHandle::Win32(handle) = parent.window_handle().unwrap().as_raw() {
        attributes = attributes.with_owner_window(handle.hwnd.get());
    }

    event_loop.create_window(attributes).unwrap()
}

/// 팝업을 기준점의 오른쪽 아래(gravity: BottomRight)에 놓되, 모니터를 벗어나면
/// 축마다 먼저 반대쪽으로 뒤집고, 그래도 벗어나면 모니터 안으로 밀어 넣습니다.
/// 0.31의 `WindowConstraintAdjustment::all()`을 손으로 계산하는 셈입니다.
fn constrain(
    anchor: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    monitor: Option<MonitorHandle>,
) -> PhysicalPosition<i32> {
    let Some(monitor) = monitor else {
        return anchor;
    };
    let min = monitor.position();
    let max = PhysicalPosition::new(
        min.x + monitor.size().width as i32,
        min.y + monitor.size().height as i32,
    );

    let axis = |anchor: i32, len: i32, min: i32, max: i32| -> i32 {
        if anchor + len <= max {
            anchor // 그대로 들어감
        } else if anchor - len >= min {
            anchor - len // flip: 기준점의 왼쪽(위쪽)으로
        } else {
            (max - len).max(min) // slide: 모니터 안으로 밀기
        }
    };

    PhysicalPosition::new(
        axis(anchor.x, size.width as i32, min.x, max.x),
        axis(anchor.y, size.height as i32, min.y, max.y),
    )
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let context = Context::new(event_loop.owned_display_handle())?;
    let mut app = Application {
        context,
        main_window: None,
        windows: HashMap::new(),
        popups: Vec::new(),
        position: None,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit popup::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
