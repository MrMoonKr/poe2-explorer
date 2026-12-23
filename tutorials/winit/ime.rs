//! IME(입력기)로 한글처럼 조합해서 입력하는 글자를 받습니다. (원본: winit/examples/ime.rs)
//!
//! 보이지 않는 텍스트 칸을 흉내 냅니다. 내용은 로그와 창 제목에 나옵니다.
//! 한/영 키로 한글 입력으로 바꾸고 "한글"을 쳐 보세요. 조합 중인 글자는 Ime::Preedit로,
//! 완성된 글자는 Ime::Commit으로 옵니다. 조합 창은 커서 영역(글자 수 × 10px)에 붙습니다.
//!
//! - Ctrl+I: IME 켜고 끄기. 끄면 한/영 전환과 조합이 막히고 KeyboardInput의 text만 옵니다.
//! - Ctrl+P: 입력 목적(ImePurpose)을 Normal → Password → Terminal 순으로 바꿉니다.
//! - Backspace: 마지막 글자를 지웁니다.
//!
//! 0.31과 다른 점: 0.30에는 ImeRequest/ImeCapabilities가 없고
//! `set_ime_allowed`, `set_ime_purpose`, `set_ime_cursor_area` 세 함수로 나뉩니다.
//! ImeHint(Ctrl+H), 주변 텍스트(surrounding text), Ime::DeleteSurrounding도 없습니다.

use std::cmp;
use std::error::Error;

use softbuffer::{Context, Surface};
use tracing::info;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, PhysicalSize};
use winit::event::{Ime, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{ImePurpose, Window, WindowId};

use crate::fill;

const IME_CURSOR_SIZE: PhysicalSize<u32> = PhysicalSize::new(20, 20);

struct App {
    surface: Option<Surface<OwnedDisplayHandle, Window>>,
    input_state: TextInputState,
    modifiers: ModifiersState,
}

/// 화면에 그리지 않는 텍스트 칸의 상태입니다. 커서는 항상 맨 끝에 있습니다.
struct TextInputState {
    ime_enabled: bool,
    contents: String,
    /// 조합 중인 글자. Commit되거나 취소되면 비웁니다.
    preedit: String,
    purpose: ImePurpose,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.surface.is_some() {
            return;
        }
        let attributes = Window::default_attributes().with_title("ime: 입력해 보세요");
        let window = event_loop.create_window(attributes).expect("창을 만들지 못했습니다");
        let context = Context::new(event_loop.owned_display_handle()).expect("컨텍스트 실패");
        self.surface = Some(Surface::new(&context, window).expect("표면 실패"));

        // 처음부터 IME를 허용합니다. 허용하지 않으면 Windows에서 한글 입력기가 동작하지 않습니다.
        self.window().set_ime_allowed(self.input_state.ime_enabled);
        self.window().set_ime_purpose(self.input_state.purpose);
        self.update_ime_cursor_area();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                info!("닫기 요청을 받아 종료합니다");
                self.surface = None;
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                let surface = self.surface.as_mut().expect("표면 없이 Resized");
                fill::resize(surface, size);
                surface.window().request_redraw();
            }
            WindowEvent::RedrawRequested => {
                fill::fill(self.surface.as_mut().expect("표면 없이 RedrawRequested"));
            }
            WindowEvent::Ime(event) => self.handle_ime_event(event),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                info!("수정자 키: {:?}", self.modifiers);
            }
            // 동작은 누를 때만 합니다.
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state.is_pressed() =>
            {
                self.handle_key_pressed(event, self.modifiers);
            }
            _ => (),
        }
    }
}

impl App {
    fn handle_key_pressed(&mut self, event: KeyEvent, mods: ModifiersState) {
        match fill::key_without_modifiers(&event).as_ref() {
            Key::Character("i") if mods == ModifiersState::CONTROL => self.toggle_ime(),
            Key::Character("p") if mods == ModifiersState::CONTROL => {
                self.input_state.purpose = match self.input_state.purpose {
                    ImePurpose::Normal => ImePurpose::Password,
                    ImePurpose::Password => ImePurpose::Terminal,
                    _ => ImePurpose::Normal,
                };
                self.window().set_ime_purpose(self.input_state.purpose);
                info!("입력 목적: {:?}", self.input_state.purpose);
            }
            Key::Named(NamedKey::Backspace) => {
                self.input_state.contents.pop();
                self.text_changed();
            }
            // Ctrl 조합은 단축키이므로 글자로 넣지 않습니다.
            _ if mods.control_key() => (),
            _ => {
                // IME가 조합하지 않는 키(영문, 숫자 등)는 여기로 글자가 옵니다.
                if let Some(text) = event.text {
                    self.input_state.contents.push_str(&text);
                    self.text_changed();
                }
            }
        }
    }

    fn handle_ime_event(&mut self, event: Ime) {
        let id = self.window().id();
        match event {
            Ime::Enabled => info!("IME 켜짐 (창 {id:?})"),
            // 조합 중. 커서는 조합 문자열 안의 바이트 위치 (시작, 끝)이고, None이면 숨김입니다.
            Ime::Preedit(text, cursor) => {
                let shown = match cursor {
                    Some((start, end)) => preedit_with_cursor(&text, end, start),
                    None => text.clone(),
                };
                info!("Preedit: {shown}");
                self.input_state.preedit = text;
                self.refresh_title();
            }
            Ime::Commit(text) => {
                info!("Commit: {text}");
                self.input_state.preedit.clear();
                self.input_state.contents.push_str(&text);
                self.text_changed();
            }
            Ime::Disabled => {
                self.input_state.preedit.clear();
                info!("IME 꺼짐 (창 {id:?})");
            }
        }
    }

    fn toggle_ime(&mut self) {
        self.input_state.ime_enabled = !self.input_state.ime_enabled;
        self.window().set_ime_allowed(self.input_state.ime_enabled);
        if self.input_state.ime_enabled {
            // 다시 켜면 목적과 커서 영역을 다시 알려 줍니다.
            self.window().set_ime_purpose(self.input_state.purpose);
            self.update_ime_cursor_area();
        }
        info!("IME 허용: {}", self.input_state.ime_enabled);
    }

    /// 아주 단순한 텍스트 칸 흉내: 글자(코드 포인트)마다 커서가 오른쪽으로 10px 갑니다.
    /// 입력기는 이 영역 근처에 조합 창과 후보 목록을 띄웁니다.
    fn update_ime_cursor_area(&self) {
        let chars = self.input_state.contents.chars().count() as u32;
        let position = LogicalPosition::<u32>::new(10 * chars, 0);
        self.window().set_ime_cursor_area(position, IME_CURSOR_SIZE);
    }

    fn text_changed(&self) {
        if self.input_state.ime_enabled {
            self.update_ime_cursor_area();
        }
        let text = &self.input_state.contents;
        info!("{}", preedit_with_cursor(text, text.len(), text.len()));
        self.refresh_title();
    }

    /// 제목에 내용을 보여 줍니다. 조합 중인 글자는 [ ]로 감쌉니다.
    fn refresh_title(&self) {
        let state = &self.input_state;
        let preedit =
            if state.preedit.is_empty() { String::new() } else { format!("[{}]", state.preedit) };
        self.window().set_title(&format!("ime: {}{}|", state.contents, preedit));
    }

    fn window(&self) -> &Window {
        self.surface.as_ref().unwrap().window()
    }
}

/// 커서 위치를 |로 표시합니다. 선택 영역(cursor ≠ anchor)이 있으면 반대쪽 끝을 _로 표시합니다.
fn preedit_with_cursor(text: &str, cursor: usize, anchor: usize) -> String {
    preedit_with_cursor_checked(text, cursor, anchor).unwrap_or_else(|e| format!("INVALID: {e}"))
}

fn preedit_with_cursor_checked(text: &str, cursor: usize, anchor: usize) -> Result<String, &str> {
    let first = cmp::min(cursor, anchor);
    let before = text.get(0..first).ok_or("첫 구간이 글자 경계에서 끝나지 않습니다")?;
    let second = cmp::max(cursor, anchor);
    let mid = if second == first {
        None
    } else {
        Some(text.get(first..second).ok_or("둘째 구간이 글자 경계에서 끝나지 않습니다")?)
    };
    let end = text.get(second..).ok_or("셋째 구간이 글자 경계에서 시작하지 않습니다")?;
    Ok(match (first == cursor, mid) {
        (_, None) => format!("{before}|{end}"),
        (true, Some(mid)) => format!("{before}|{mid}_{end}"),
        (false, Some(mid)) => format!("{before}_{mid}|{end}"),
    })
}

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    info!("IME로 텍스트 칸을 흉내 냅니다.");
    info!("Ctrl+I: IME 켜고 끄기");
    info!("Ctrl+P: 입력 목적 바꾸기");

    let mut app = App {
        surface: None,
        input_state: TextInputState {
            ime_enabled: true,
            contents: String::new(),
            preedit: String::new(),
            purpose: ImePurpose::Normal,
        },
        modifiers: ModifiersState::default(),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit ime::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
