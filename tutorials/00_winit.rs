// 00주차: egui/eframe 없이 winit만으로 창을 띄우고 이벤트를 받아 봅니다.
//
// winit 0.30의 흐름은 세 단계입니다.
//   1. EventLoop를 만든다.             (OS 메시지 루프 준비, 창은 아직 없음)
//   2. ApplicationHandler를 구현한다.  (OS가 보내는 이벤트마다 호출될 콜백 모음)
//   3. run_app()으로 루프를 넘겨준다.  (창이 닫히고 exit()될 때까지 돌아오지 않음)
//
// winit은 창만 만들 뿐 그 안의 픽셀은 건드리지 않습니다. 아무도 칠하지 않으면
// 창을 키웠을 때 새로 생긴 영역에 쓰레기 값이 그대로 보입니다.
// 그래서 softbuffer로 CPU 픽셀 버퍼를 만들고,
//   Resized         → 버퍼 크기를 창 크기에 맞추고 다시 그리기를 요청
//   RedrawRequested → 버퍼 전체를 칠해서 화면에 올림(present)
// 하는 가장 기본적인 렌더 루프를 만듭니다. (GPU로 바꾸면 04주차 wgpu가 됩니다.)
//
// 해볼 것: 마우스 이동(사각형이 따라옴), 왼쪽 클릭(배경색 변경), 창 크기 조절,
//         Space(다시 그리기 요청), Esc(종료), 다른 창으로 포커스 옮기기.

use std::num::NonZeroU32;
use std::rc::Rc;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// 클릭할 때마다 돌아가며 쓰는 배경색입니다. 픽셀 형식은 0x00RRGGBB입니다.
const BACKGROUNDS: [u32; 4] = [0x00_20_24_2c, 0x00_1f_3a_5f, 0x00_3d_2b_56, 0x00_2b_4a_33];
const CURSOR_COLOR: u32 = 0x00_f2_c1_4e;
const CURSOR_HALF: i64 = 12;

/// 창과, 그 창에 픽셀을 올리는 표면입니다. 둘은 함께 만들어지고 함께 사라집니다.
/// 표면이 창을 참조해야 하므로 창을 Rc로 나눠 가집니다.
struct Canvas {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

/// 이벤트 콜백 사이에 유지되는 앱 상태입니다.
/// 창은 resumed()에서야 만들 수 있으므로 처음에는 None입니다.
#[derive(Default)]
struct WinitApp {
    canvas: Option<Canvas>,
    cursor: PhysicalPosition<f64>,
    clicks: u32,
    redraws: u32,
}

impl WinitApp {
    /// 현재 상태를 창 제목에도 보여 줍니다.
    fn refresh_title(&self) {
        if let Some(canvas) = &self.canvas {
            canvas.window.set_title(&format!(
                "00 winit | cursor ({:.0}, {:.0}) | clicks {} | redraws {}",
                self.cursor.x, self.cursor.y, self.clicks, self.redraws
            ));
        }
    }

    fn request_redraw(&self) {
        if let Some(canvas) = &self.canvas {
            canvas.window.request_redraw();
        }
    }

    /// 창 크기가 바뀌면 픽셀 버퍼도 같은 크기로 다시 잡아야 합니다.
    fn resize(&mut self, size: PhysicalSize<u32>) {
        let Some(canvas) = &mut self.canvas else { return };
        // 최소화하면 0x0이 오는데, 0 크기 버퍼는 만들 수 없으므로 건너뜁니다.
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        canvas.surface.resize(width, height).expect("버퍼 크기를 바꾸지 못했습니다");
        // 크기만 바꾼 버퍼는 아직 비어 있으므로 다시 그려 달라고 요청합니다.
        canvas.window.request_redraw();
    }

    /// 버퍼 전체를 칠한 뒤 화면에 올립니다.
    fn draw(&mut self) {
        let Some(canvas) = &mut self.canvas else { return };
        let size = canvas.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let mut buffer = canvas.surface.buffer_mut().expect("버퍼를 얻지 못했습니다");
        let width = size.width as i64;
        let height = size.height as i64;

        // 1) 배경: 모든 픽셀을 덮어써서 이전 내용(쓰레기 값)을 지웁니다.
        buffer.fill(BACKGROUNDS[self.clicks as usize % BACKGROUNDS.len()]);

        // 2) 커서 위치에 사각형. 창 밖으로 나가는 부분은 잘라냅니다.
        let (cx, cy) = (self.cursor.x as i64, self.cursor.y as i64);
        for y in (cy - CURSOR_HALF).max(0)..(cy + CURSOR_HALF).min(height) {
            for x in (cx - CURSOR_HALF).max(0)..(cx + CURSOR_HALF).min(width) {
                buffer[(y * width + x) as usize] = CURSOR_COLOR;
            }
        }

        // 3) 다 칠한 버퍼를 창에 올립니다. 이 호출 전에는 화면이 바뀌지 않습니다.
        buffer.present().expect("화면에 올리지 못했습니다");
    }
}

impl ApplicationHandler for WinitApp {
    // ── 루프 단위 콜백 ─────────────────────────────────────────────
    // 루프가 깨어날 때마다 가장 먼저 불립니다. 왜 깨어났는지(cause)를 알려 줍니다.
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::Init = cause {
            println!("[new_events] 루프 시작");
        }
    }

    // 앱이 화면을 쓸 수 있게 되면 불립니다. 데스크톱에서는 시작 직후 한 번입니다.
    // 창은 여기서 만들어야 합니다(모바일에서는 여러 번 불릴 수 있음).
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.canvas.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("00 winit")
            .with_inner_size(LogicalSize::new(640.0, 400.0));
        let window = Rc::new(
            event_loop
                .create_window(attributes)
                .expect("창을 만들지 못했습니다"),
        );
        println!(
            "[resumed] 창 생성: id {:?}, 크기 {:?}, 배율 {}",
            window.id(),
            window.inner_size(),
            window.scale_factor()
        );

        // softbuffer: Context는 디스플레이(OS 연결), Surface는 이 창 하나의 픽셀 버퍼입니다.
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer 컨텍스트 실패");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer 표면 실패");
        self.canvas = Some(Canvas { window: window.clone(), surface });

        // 첫 Resized가 오기 전에도 그릴 수 있게 현재 크기로 버퍼를 잡아 둡니다.
        self.resize(window.inner_size());
        self.refresh_title();
    }

    // ── 창 단위 콜백 ───────────────────────────────────────────────
    // 특정 창에서 일어난 입력·크기·포커스 등은 모두 이 한 곳으로 들어옵니다.
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                // X 버튼. winit은 창을 직접 닫지 않으므로 우리가 루프를 끝냅니다.
                println!("[window_event] CloseRequested → exit()");
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                println!("[window_event] Resized {}x{}", size.width, size.height);
                self.resize(size);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // 배율이 다른 모니터로 옮기면 옵니다. 이어서 Resized도 따라옵니다.
                println!("[window_event] ScaleFactorChanged {scale_factor}");
            }
            WindowEvent::Focused(focused) => {
                println!("[window_event] Focused {focused}");
            }
            WindowEvent::CursorMoved { position, .. } => {
                // 아주 자주 오므로 로그 대신 제목 갱신과 다시 그리기만 합니다.
                self.cursor = position;
                self.refresh_title();
                self.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                if button == MouseButton::Left {
                    self.clicks += 1;
                }
                println!("[window_event] MouseInput {button:?} at {:?}", self.cursor);
                self.refresh_title();
                self.request_redraw();
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                println!("[window_event] KeyboardInput {logical_key:?}");
                match logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    // 다시 그려 달라고 요청하면 곧 RedrawRequested가 옵니다.
                    Key::Named(NamedKey::Space) => self.request_redraw(),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                // OS가 "다시 그려라"라고 할 때(창 크기 변경, 가려졌다 드러남)와
                // 우리가 request_redraw()를 불렀을 때 옵니다. 여기서 한 프레임을 그립니다.
                self.redraws += 1;
                println!("[window_event] RedrawRequested #{} ({id:?})", self.redraws);
                self.draw();
                // 주의: 여기서 set_title()을 부르면 Windows가 다시 그리기를 또 보내
                // RedrawRequested가 끝없이 반복됩니다. 제목은 입력 이벤트에서만 바꿉니다.
            }
            // 나머지(ModifiersChanged, Moved, Ime 등)는 무시합니다.
            _ => {}
        }
    }

    // 쌓인 이벤트를 모두 처리한 뒤, 루프가 잠들기 직전에 불립니다.
    // 매 프레임 갱신이 필요한 게임이라면 여기서 request_redraw()를 부릅니다.
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {}

    // run_app()이 돌아오기 직전, 마지막으로 불립니다.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        println!(
            "[exiting] 종료: clicks {}, redraws {}",
            self.clicks, self.redraws
        );
    }
}

/// 이미 만든 이벤트 루프로 예제를 실행합니다. 창이 닫힐 때까지 돌아오지 않습니다.
pub fn run_with(event_loop: EventLoop<()>) -> Result<(), winit::error::EventLoopError> {
    // Wait: 이벤트가 없으면 잠듭니다(CPU 0%). 매 프레임 그리는 게임은 Poll을 씁니다.
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = WinitApp::default();
    event_loop.run_app(&mut app)
}

/// `cargo run -- 00`에서 부르는 진입점입니다.
pub fn run() -> Result<(), winit::error::EventLoopError> {
    run_with(EventLoop::new()?)
}

// VS Code(rust-analyzer)에서 아래 함수 위의 "▶ Run Test | ⚙ Debug"로 이 창만 띄웁니다.
// 터미널에서는: cargo test --bin explorer-tutorials week0 -- --ignored --nocapture
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn run_winit() {
        let mut builder = EventLoop::builder();
        // cargo test는 메인 스레드가 아닌 곳에서 테스트를 돌리므로 Windows에서 허용해 줍니다.
        #[cfg(windows)]
        {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        }
        let event_loop = builder.build().expect("이벤트 루프를 만들지 못했습니다");
        run_with(event_loop).unwrap();
    }
}
