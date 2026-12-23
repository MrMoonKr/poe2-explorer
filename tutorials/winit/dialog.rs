//! 대화 상자: 소유(owned) 창과 모달. (원본: winit/examples/dialog.rs)
//!
//! - N: 모달이 아닌 대화 상자. 소유자 위에 항상 떠 있지만 소유자도 계속 쓸 수 있습니다.
//! - M: 모달 대화 상자. 닫을 때까지 소유자는 입력을 받지 않습니다.
//! - D: 마지막 대화 상자를 닫습니다.
//!
//! 새 대화 상자의 소유자는 가장 최근 대화 상자(없으면 메인 창)입니다. 그래서 대화 상자를
//! 겹겹이 쌓을 수 있습니다. 모달 위에 N으로 모달이 아닌 대화 상자를 띄우면, 그 창은
//! 입력을 받으므로 거기서 D를 눌러 쌓인 대화 상자를 닫을 수 있습니다.
//!
//! 0.31의 `WindowType::Dialog`와 `with_modal()`은 0.30에 없습니다. Windows에서는 대신
//! - `with_owner_window(HWND)`: 소유자 위에 머물고, 소유자를 최소화하면 함께 숨고,
//!   소유자가 사라지면 함께 사라지는 창
//! - `set_enable(false)`: 소유자를 비활성화해서 모달로 만듦 (Win32 `EnableWindow`)
//!
//! 두 가지를 조합합니다. 모달을 닫을 때는 **창을 없애기 전에** 소유자를 다시 켜야 합니다.
//! 순서가 반대면 Windows가 포커스를 다른 앱으로 넘깁니다.

use std::collections::HashMap;
use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::windows::{WindowAttributesExtWindows, WindowExtWindows};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::fill;

struct WindowData {
    surface: Surface<OwnedDisplayHandle, Window>,
    color: u32,
}

/// 열린 대화 상자 하나. 대화 상자는 스택처럼 쌓이며, 각자 바로 아래 창이 소유자입니다.
struct Dialog {
    id: WindowId,
    owner: WindowId,
    modal: bool,
}

struct Application {
    context: Context<OwnedDisplayHandle>,
    main_window: Option<WindowId>,
    windows: HashMap<WindowId, WindowData>,
    dialogs: Vec<Dialog>,
}

impl Application {
    fn insert(&mut self, window: Window, color: u32) -> WindowId {
        let id = window.id();
        let surface = Surface::new(&self.context, window).unwrap();
        self.windows.insert(id, WindowData { surface, color });
        id
    }

    fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id).map(|data| data.surface.window())
    }

    fn open_dialog(&mut self, event_loop: &ActiveEventLoop, modal: bool) {
        let owner = self.dialogs.last().map(|d| d.id).or(self.main_window).unwrap();
        let index = self.windows.len() - 1;
        let color = 0xff00_0000 + 3_u32.pow((index + 2).rem_euclid(16) as u32);

        let owner_window = self.window(owner).unwrap();
        let dialog = spawn_dialog(owner_window, event_loop, modal);
        if modal {
            owner_window.set_enable(false);
        }
        let id = self.insert(dialog, color);
        info!("대화 상자 {id:?} (모달: {modal}, 소유자: {owner:?})");
        self.dialogs.push(Dialog { id, owner, modal });
    }

    /// `index`번째 대화 상자와 그 위에 쌓인 것들을 위에서부터 닫습니다.
    fn close_dialogs_from(&mut self, index: usize) {
        for dialog in self.dialogs.drain(index..).rev().collect::<Vec<_>>() {
            if dialog.modal {
                if let Some(owner) = self.window(dialog.owner) {
                    owner.set_enable(true);
                }
            }
            self.windows.remove(&dialog.id);
            info!("대화 상자 {:?}를 닫았습니다", dialog.id);
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId) {
        if Some(window_id) == self.main_window {
            self.close_dialogs_from(0);
            self.windows.clear();
            event_loop.exit();
        } else if let Some(index) = self.dialogs.iter().position(|d| d.id == window_id) {
            self.close_dialogs_from(index);
        }
    }
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.main_window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("메인 창 (N: 대화 상자, M: 모달, D: 닫기)")
            .with_position(LogicalPosition::new(0.0, 0.0))
            .with_inner_size(LogicalSize::new(600.0f32, 600.0f32));
        let window = event_loop.create_window(attributes).unwrap();
        let id = self.insert(window, fill::DEFAULT_COLOR);
        self.main_window = Some(id);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => self.close(event_loop, window_id),
            // 소유자가 먼저 사라지면 OS가 소유된 창도 없애고 Destroyed를 보냅니다.
            WindowEvent::Destroyed => {
                if self.windows.contains_key(&window_id) {
                    self.close(event_loop, window_id);
                }
            }
            WindowEvent::CursorEntered { .. } => {
                info!("커서가 {window_id:?} 창에 들어왔습니다");
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent { state: ElementState::Released, physical_key: PhysicalKey::Code(code), .. },
                ..
            } => match code {
                KeyCode::KeyN => self.open_dialog(event_loop, false),
                KeyCode::KeyM => self.open_dialog(event_loop, true),
                KeyCode::KeyD if !self.dialogs.is_empty() => {
                    self.close_dialogs_from(self.dialogs.len() - 1);
                }
                _ => (),
            },
            WindowEvent::RedrawRequested => {
                if let Some(window) = self.windows.get_mut(&window_id) {
                    fill::fill_with_color(&mut window.surface, window.color);
                }
            }
            _ => (),
        }
    }
}

fn spawn_dialog(owner: &Window, event_loop: &ActiveEventLoop, modal: bool) -> Window {
    let mut attributes = Window::default_attributes()
        .with_title(if modal { "모달 대화 상자" } else { "대화 상자" })
        .with_inner_size(LogicalSize::new(300.0f32, 300.0))
        .with_resizable(false)
        .with_active(true)
        // 대화 상자는 작업 표시줄에 따로 나오지 않습니다.
        .with_skip_taskbar(true);

    if let RawWindowHandle::Win32(handle) = owner.window_handle().unwrap().as_raw() {
        attributes = attributes.with_owner_window(handle.hwnd.get());
    }

    event_loop.create_window(attributes).unwrap()
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let context = Context::new(event_loop.owned_display_handle())?;
    let mut app = Application {
        context,
        main_window: None,
        windows: HashMap::new(),
        dialogs: Vec::new(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit dialog::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
