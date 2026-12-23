//! winit 창 API 종합 예제입니다. (원본: winit/examples/application.rs)
//!
//! 단축키 하나가 창 API 하나를 부릅니다. 실행하면 단축키 목록이 로그에 찍히고, Ctrl+H로
//! 다시 볼 수 있습니다. 여러 창을 열어(Ctrl+N) 창마다 상태가 따로 유지되는 것도 확인합니다.
//!
//! 텍스트를 받는 실제 앱이라면 IME를 지원해야 합니다. ime 예제를 보세요.
//!
//! 0.31과 다른 점:
//! - 프록시: 0.31은 `proxy.wake_up()` + 채널로 메시지를 보냅니다. 0.30은 `EventLoop<T>`의 사용자
//!   이벤트로 같은 일을 합니다. 여기서는 `EventLoop<()>`의 `send_event(())`를 깨우기 신호로만 쓰고,
//!   실제 내용(Action)은 master처럼 mpsc 채널로 보냅니다. `user_event()`가 `proxy_wake_up()` 자리입니다.
//! - ActiveEventLoop에 create_proxy()가 없어 프록시를 Application에 들고 있습니다.
//! - `safe_area()`가 없어 창 전체를 테마 색으로 칠합니다. (데스크톱에서는 어차피 창 전체입니다.)
//! - `surface_size` → `inner_size`, `request_surface_size` → `request_inner_size`,
//!   `surface_resize_increments` → `resize_increments`, `PointerMoved` → `CursorMoved` 등.
//! - macOS 탭, Option-as-Alt, X11/Wayland 활성화 토큰, 웹 전용 커서는 Windows에 없어 뺐습니다.

use std::borrow::Cow;
use std::collections::HashMap;
use std::error::Error;
use std::fmt::{self, Debug};
use std::mem;
use std::num::NonZeroU32;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use softbuffer::{Context, Surface};
use tracing::{error, info};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::keyboard::{Key, ModifiersState};
use winit::window::{
    Cursor, CursorGrabMode, CursorIcon, CustomCursor, CustomCursorSource, Fullscreen, Icon,
    ResizeDirection, Theme, Window, WindowId,
};

use crate::fill;

/// 창 가장자리에서 이 거리(논리 픽셀) 안이면 그 방향으로 크기를 바꿉니다.
const BORDER_SIZE: f64 = 20.;

pub fn run(event_loop: EventLoop<()>) -> Result<(), Box<dyn Error>> {
    let (sender, receiver) = mpsc::channel();

    // 다른 스레드에서 1초마다 메시지를 보내고 이벤트 루프를 깨웁니다.
    let proxy = event_loop.create_proxy();
    {
        let proxy = proxy.clone();
        let sender = sender.clone();
        std::thread::spawn(move || {
            info!("1초마다 사용자 이벤트를 보내기 시작합니다");
            loop {
                if sender.send(Action::Message).is_err() || proxy.send_event(()).is_err() {
                    break; // 이벤트 루프가 끝났습니다.
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
    }

    let mut app = Application::new(&event_loop, receiver, sender, proxy)?;
    event_loop.run_app(&mut app)?;
    Ok(())
}

/// 앱 상태와 이벤트 처리.
struct Application {
    /// 프록시로 깨울 때 함께 보내는 동작들.
    receiver: Receiver<Action>,
    sender: Sender<Action>,
    proxy: EventLoopProxy<()>,
    /// 사용자 지정 커서 이미지들.
    custom_cursors: Vec<CustomCursor>,
    /// 창 아이콘.
    icon: Icon,
    windows: HashMap<WindowId, WindowState>,
    /// 그리기 컨텍스트. OpenGL이라면 EGLDisplay에 해당합니다.
    context: Context<OwnedDisplayHandle>,
}

impl Application {
    fn new(
        event_loop: &EventLoop<()>,
        receiver: Receiver<Action>,
        sender: Sender<Action>,
        proxy: EventLoopProxy<()>,
    ) -> Result<Self, Box<dyn Error>> {
        let context = Context::new(event_loop.owned_display_handle())?;

        // 아이콘 크기는 알아서 골라야 합니다. Windows는 화면 배율도 따져야 합니다.
        // 32px이면 대부분 무난합니다. 너무 크면 OS의 축소 품질이 나빠 흐려집니다.
        let icon = load_icon(include_bytes!("data/icon.png"));

        info!("커서 이미지를 읽습니다");
        let custom_cursors = vec![
            event_loop.create_custom_cursor(decode_cursor(include_bytes!("data/cross.png"))),
            event_loop.create_custom_cursor(decode_cursor(include_bytes!("data/cross2.png"))),
            event_loop.create_custom_cursor(decode_cursor(include_bytes!("data/gradient.png"))),
        ];

        Ok(Self { receiver, sender, proxy, context, custom_cursors, icon, windows: HashMap::new() })
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Result<WindowId, Box<dyn Error>> {
        let attributes = Window::default_attributes()
            .with_title("Winit window")
            .with_transparent(true)
            .with_window_icon(Some(self.icon.clone()));

        let window = event_loop.create_window(attributes)?;

        let window_state = WindowState::new(self, window)?;
        let window_id = window_state.window.id();
        info!("새 창을 만들었습니다: id={window_id:?}");
        self.windows.insert(window_id, window_state);
        Ok(window_id)
    }

    fn handle_action_from_proxy(&mut self, _event_loop: &ActiveEventLoop, action: Action) {
        match action {
            Action::Message => {
                info!("사용자 이벤트로 깨어났습니다");
                for (id, window) in self.windows.iter() {
                    if window.emit_surface_size {
                        let size = window.window.inner_size();
                        info!("창 {id:?}의 물리 크기 {}x{}", size.width, size.height);
                    }
                }
            }
            _ => unreachable!("WindowId 없이 실행할 수 없는 동작입니다"),
        }
    }

    fn handle_action_with_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        action: Action,
    ) {
        let window = self.windows.get_mut(&window_id).unwrap();
        info!("동작 실행: {action:?}");
        match action {
            Action::CloseWindow => {
                let _ = self.windows.remove(&window_id);
            }
            Action::CreateNewWindow => {
                if let Err(err) = self.create_window(event_loop) {
                    error!("새 창을 만들지 못했습니다: {err}");
                }
            }
            Action::ToggleResizeIncrements => window.toggle_resize_increments(),
            Action::ToggleCursorVisibility => window.toggle_cursor_visibility(),
            Action::ToggleResizable => window.toggle_resizable(),
            Action::ToggleDecorations => window.toggle_decorations(),
            Action::ToggleFullscreen => window.toggle_fullscreen(),
            Action::ToggleMaximize => window.toggle_maximize(),
            Action::Minimize => window.minimize(),
            Action::NextCursor => window.next_cursor(),
            Action::NextCustomCursor => window.next_custom_cursor(&self.custom_cursors),
            Action::CycleCursorGrab => window.cycle_cursor_grab(),
            Action::DragWindow => window.drag_window(),
            Action::DragResizeWindow => window.drag_resize_window(),
            Action::ShowWindowMenu => window.show_menu(),
            Action::PrintHelp => self.print_help(),
            Action::SetTheme(theme) => {
                window.window.set_theme(theme);
                // 실제로 적용된 테마로 그립니다.
                let actual_theme = theme.or_else(|| window.window.theme()).unwrap_or(Theme::Dark);
                window.set_draw_theme(actual_theme);
            }
            Action::RequestResize => window.swap_dimensions(),
            Action::DumpMonitors => self.dump_monitors(event_loop),
            Action::Message => {
                // 프록시를 거쳐 자기 자신에게 메시지를 보냅니다.
                self.sender.send(Action::Message).unwrap();
                let _ = self.proxy.send_event(());
            }
            Action::ToggleAnimatedFillColor => {
                window.animated_fill_color = !window.animated_fill_color;
                window.window.request_redraw();
            }
            Action::ToggleContinuousRedraw => {
                window.continuous_redraw = !window.continuous_redraw;
                window.window.request_redraw();
            }
            Action::EmitSurfaceSize => window.toggle_emit_surface_size(),
        }
    }

    fn dump_monitors(&self, event_loop: &ActiveEventLoop) {
        info!("모니터 정보");
        let primary_monitor = event_loop.primary_monitor();
        for monitor in event_loop.available_monitors() {
            let intro = if primary_monitor.as_ref() == Some(&monitor) { "주 모니터" } else { "모니터" };

            match monitor.name() {
                Some(name) => info!("{intro}: {name}"),
                None => info!("{intro}: [이름 없음]"),
            }

            // 0.30에는 current_video_mode()가 없어 모니터의 크기와 주사율을 씁니다.
            let PhysicalSize { width, height } = monitor.size();
            let m_hz = monitor
                .refresh_rate_millihertz()
                .map(|m_hz| format!(" @ {}.{} Hz", m_hz / 1000, m_hz % 1000))
                .unwrap_or_default();
            info!("  {width}x{height}{m_hz}");

            let PhysicalPosition { x, y } = monitor.position();
            info!("  위치: {x},{y}");

            info!("  배율: {}", monitor.scale_factor());

            info!("  가능한 모드 (너비 x 높이 x 색 깊이):");
            for mode in monitor.video_modes() {
                let PhysicalSize { width, height } = mode.size();
                let bits = mode.bit_depth();
                let m_hz = mode.refresh_rate_millihertz();
                info!("    {width}x{height}x{bits} @ {}.{} Hz", m_hz / 1000, m_hz % 1000);
            }
        }
    }

    fn process_key_binding(key: &str, mods: &ModifiersState) -> Option<Action> {
        KEY_BINDINGS
            .iter()
            .find_map(|binding| binding.is_triggered_by(&key, mods).then_some(binding.action))
    }

    fn process_mouse_binding(button: MouseButton, mods: &ModifiersState) -> Option<Action> {
        MOUSE_BINDINGS
            .iter()
            .find_map(|binding| binding.is_triggered_by(&button, mods).then_some(binding.action))
    }

    fn print_help(&self) {
        info!("키보드 단축키:");
        for binding in KEY_BINDINGS {
            info!(
                "{}{:<10} - {} ({})",
                modifiers_to_string(binding.mods),
                binding.trigger,
                binding.action,
                binding.action.help(),
            );
        }
        info!("마우스 단축키:");
        for binding in MOUSE_BINDINGS {
            info!(
                "{}{:<10} - {} ({})",
                modifiers_to_string(binding.mods),
                mouse_button_to_string(binding.trigger),
                binding.action,
                binding.action.help(),
            );
        }
    }
}

impl ApplicationHandler for Application {
    // 0.31의 proxy_wake_up()에 해당합니다.
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: ()) {
        while let Ok(action) = self.receiver.try_recv() {
            self.handle_action_from_proxy(event_loop, action)
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.windows.get_mut(&window_id) else {
            return;
        };

        match event {
            WindowEvent::Resized(size) => window.resize(size),
            WindowEvent::Focused(focused) => {
                if focused {
                    info!("창 {window_id:?} 포커스 얻음");
                } else {
                    info!("창 {window_id:?} 포커스 잃음");
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                info!("창 {window_id:?}의 배율이 {scale_factor}(으)로 바뀌었습니다");
            }
            WindowEvent::ThemeChanged(theme) => {
                info!("테마가 {theme:?}(으)로 바뀌었습니다");
                window.set_draw_theme(theme);
            }
            WindowEvent::RedrawRequested => {
                if let Err(err) = window.draw() {
                    error!("창을 그리지 못했습니다: {err}");
                }
                if window.continuous_redraw {
                    window.window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => window.set_occluded(occluded),
            WindowEvent::CloseRequested => {
                info!("창 {window_id:?}을(를) 닫습니다");
                self.windows.remove(&window_id);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                window.modifiers = modifiers.state();
                info!("수정자 키: {:?}", window.modifiers);
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(x, y) => info!("마우스 휠 줄 단위: ({x},{y})"),
                MouseScrollDelta::PixelDelta(px) => {
                    info!("마우스 휠 픽셀 단위: ({},{})", px.x, px.y)
                }
            },
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                let mods = window.modifiers;

                // 누를 때만 동작합니다.
                if event.state.is_pressed() {
                    // 수정자를 뺀 키로 판별해야 Ctrl+Q가 "Q"로 잡힙니다.
                    let action = if let Key::Character(ch) = fill::key_without_modifiers(&event).as_ref()
                    {
                        Self::process_key_binding(&ch.to_uppercase(), &mods)
                    } else {
                        None
                    };

                    if let Some(action) = action {
                        self.handle_action_with_window(event_loop, window_id, action);
                    }
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                info!("마우스 버튼 {button:?} {state:?}");
                let mods = window.modifiers;
                if let Some(action) =
                    state.is_pressed().then(|| Self::process_mouse_binding(button, &mods)).flatten()
                {
                    self.handle_action_with_window(event_loop, window_id, action);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                info!("커서가 창 {window_id:?}을(를) 떠났습니다");
                window.cursor_left();
            }
            WindowEvent::CursorMoved { position, .. } => {
                info!("커서 이동 {position:?}");
                window.cursor_moved(position);
            }
            // 아래 제스처는 macOS·iOS 터치패드용입니다. Windows에서는 오지 않습니다.
            WindowEvent::PinchGesture { delta, .. } => {
                window.zoom += delta;
                info!("확대/축소 {delta:.5} (현재 {:.5})", window.zoom);
            }
            WindowEvent::RotationGesture { delta, .. } => {
                window.rotated += delta;
                info!("회전 {delta:.5} (현재 {:.5})", window.rotated);
            }
            WindowEvent::PanGesture { delta, phase, .. } => {
                window.panned.x += delta.x;
                window.panned.y += delta.y;
                info!("이동 {delta:?} (현재 {:?}), {phase:?}", window.panned);
            }
            WindowEvent::DoubleTapGesture { .. } => info!("스마트 줌"),
            _ => (),
        }
    }

    // 창과 상관없는 장치 원시 입력입니다. 마우스를 움직이면 MouseMotion이 쏟아집니다.
    fn device_event(&mut self, _event_loop: &ActiveEventLoop, device_id: DeviceId, event: DeviceEvent) {
        info!("장치 {device_id:?} 이벤트: {event:?}");
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            return;
        }
        info!("표면을 만들 수 있습니다");
        self.dump_monitors(event_loop);

        // 첫 창을 만듭니다.
        self.create_window(event_loop).expect("첫 창을 만들지 못했습니다");

        self.print_help();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty() {
            info!("남은 창이 없어 종료합니다");
            event_loop.exit();
        }
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        info!("앱이 끝났습니다");
    }
}

/// 창 하나의 상태.
struct WindowState {
    /// 그리기 표면. 표면과 아래 window가 같은 창을 Arc로 나눠 가집니다.
    surface: Surface<OwnedDisplayHandle, Arc<Window>>,
    window: Arc<Window>,
    /// 지금 그리는 테마.
    theme: Theme,
    /// 색이 변하는 애니메이션으로 칠할지.
    animated_fill_color: bool,
    /// 애니메이션 기준 시각.
    start_time: Instant,
    /// 계속 다시 그릴지.
    continuous_redraw: bool,
    /// 1초마다 크기를 출력할지.
    emit_surface_size: bool,
    /// 창 안의 커서 위치.
    cursor_position: Option<PhysicalPosition<f64>>,
    /// 수정자 키 상태.
    modifiers: ModifiersState,
    /// 가려졌는지.
    occluded: bool,
    /// 커서 가두기 모드.
    cursor_grab: CursorGrabMode,
    zoom: f64,
    rotated: f32,
    panned: PhysicalPosition<f32>,

    // 커서 상태.
    named_idx: usize,
    custom_idx: usize,
    cursor_hidden: bool,
}

impl WindowState {
    fn new(app: &Application, window: Window) -> Result<Self, Box<dyn Error>> {
        let window = Arc::new(window);
        let surface = Surface::new(&app.context, Arc::clone(&window))?;

        let theme = window.theme().unwrap_or(Theme::Dark);
        info!("테마: {theme:?}");
        let named_idx = 0;
        window.set_cursor(CURSORS[named_idx]);

        let size = window.inner_size();
        let mut state = Self {
            custom_idx: app.custom_cursors.len() - 1,
            cursor_grab: CursorGrabMode::None,
            named_idx,
            surface,
            window,
            theme,
            animated_fill_color: false,
            continuous_redraw: false,
            emit_surface_size: false,
            start_time: Instant::now(),
            cursor_position: None,
            cursor_hidden: false,
            modifiers: ModifiersState::default(),
            occluded: false,
            rotated: 0.0,
            panned: PhysicalPosition::default(),
            zoom: 0.0,
        };

        state.resize(size);
        Ok(state)
    }

    fn minimize(&mut self) {
        self.window.set_minimized(true);
    }

    fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.cursor_position = Some(position);
    }

    fn cursor_left(&mut self) {
        self.cursor_position = None;
    }

    fn toggle_maximize(&self) {
        self.window.set_maximized(!self.window.is_maximized());
    }

    fn toggle_decorations(&self) {
        self.window.set_decorations(!self.window.is_decorated());
    }

    fn toggle_resizable(&self) {
        self.window.set_resizable(!self.window.is_resizable());
    }

    fn toggle_cursor_visibility(&mut self) {
        self.cursor_hidden = !self.cursor_hidden;
        self.window.set_cursor_visible(!self.cursor_hidden);
    }

    /// 크기를 25 논리 픽셀 단위로만 바꿀 수 있게 하거나 그 제한을 풉니다.
    fn toggle_resize_increments(&mut self) {
        let new_increments = match self.window.resize_increments() {
            Some(_) => None,
            None => Some(LogicalSize::new(25.0, 25.0)),
        };
        info!("크기 단위 사용: {}", new_increments.is_some());
        self.window.set_resize_increments(new_increments);
    }

    fn toggle_fullscreen(&self) {
        let fullscreen = if self.window.fullscreen().is_some() {
            None
        } else {
            Some(Fullscreen::Borderless(None))
        };
        self.window.set_fullscreen(fullscreen);
    }

    fn toggle_emit_surface_size(&mut self) {
        self.emit_surface_size = !self.emit_surface_size;
    }

    /// 가두기 모드를 차례로 바꿉니다. Windows는 Locked를 지원하지 않아 오류가 납니다.
    fn cycle_cursor_grab(&mut self) {
        self.cursor_grab = match self.cursor_grab {
            CursorGrabMode::None => CursorGrabMode::Confined,
            CursorGrabMode::Confined => CursorGrabMode::Locked,
            CursorGrabMode::Locked => CursorGrabMode::None,
        };
        info!("커서 가두기 모드: {:?}", self.cursor_grab);
        if let Err(err) = self.window.set_cursor_grab(self.cursor_grab) {
            error!("커서 가두기 실패: {err}");
        }
    }

    /// 너비와 높이를 맞바꾸도록 요청합니다.
    fn swap_dimensions(&mut self) {
        let old_inner_size = self.window.inner_size();
        let mut inner_size = old_inner_size;

        mem::swap(&mut inner_size.width, &mut inner_size.height);
        info!("크기 변경 요청: {old_inner_size:?} → {inner_size:?}");

        match self.window.request_inner_size(inner_size) {
            Some(new_inner_size) if new_inner_size == old_inner_size => {
                info!("크기 변경이 무시됐습니다")
            }
            Some(new_inner_size) => self.resize(new_inner_size),
            None => info!("크기 변경은 비동기로 처리됩니다 (Resized를 기다립니다)"),
        }
    }

    fn next_cursor(&mut self) {
        self.named_idx = (self.named_idx + 1) % CURSORS.len();
        info!("커서: {:?}", CURSORS[self.named_idx]);
        self.window.set_cursor(Cursor::Icon(CURSORS[self.named_idx]));
    }

    fn next_custom_cursor(&mut self, custom_cursors: &[CustomCursor]) {
        self.custom_idx = (self.custom_idx + 1) % custom_cursors.len();
        let cursor = Cursor::Custom(custom_cursors[self.custom_idx].clone());
        self.window.set_cursor(cursor);
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        info!("표면 크기 {size:?}");
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        self.surface.resize(width, height).expect("버퍼 크기를 바꾸지 못했습니다");
        self.window.request_redraw();
    }

    fn set_draw_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.window.request_redraw();
    }

    /// 시스템 창 메뉴(Alt+Space 메뉴)를 커서 위치에 띄웁니다.
    fn show_menu(&self) {
        if let Some(position) = self.cursor_position {
            self.window.show_window_menu(position);
        }
    }

    /// 마우스 버튼을 누른 채로 창을 끌어 옮깁니다. 테두리를 없앴을 때 유용합니다.
    fn drag_window(&self) {
        match self.window.drag_window() {
            Ok(()) => info!("창 끌기 시작: {:?}", self.window.id()),
            Err(err) => info!("창 끌기 실패: {err}"),
        }
    }

    /// 커서가 가까운 가장자리 방향으로 크기 바꾸기를 시작합니다.
    fn drag_resize_window(&self) {
        let Some(position) = self.cursor_position else {
            info!("크기 바꾸기는 커서가 창 안에 있어야 합니다");
            return;
        };

        let win_size = self.window.inner_size();
        let border_size = BORDER_SIZE * self.window.scale_factor();

        let x_direction = if position.x < border_size {
            ResizeDirection::West
        } else if position.x > (win_size.width as f64 - border_size) {
            ResizeDirection::East
        } else {
            // 간단히 하려고 None 대신 아무 방향이나 씁니다.
            ResizeDirection::SouthEast
        };

        let y_direction = if position.y < border_size {
            ResizeDirection::North
        } else if position.y > (win_size.height as f64 - border_size) {
            ResizeDirection::South
        } else {
            ResizeDirection::SouthEast
        };

        let direction = match (x_direction, y_direction) {
            (ResizeDirection::West, ResizeDirection::North) => ResizeDirection::NorthWest,
            (ResizeDirection::West, ResizeDirection::South) => ResizeDirection::SouthWest,
            (ResizeDirection::West, _) => ResizeDirection::West,
            (ResizeDirection::East, ResizeDirection::North) => ResizeDirection::NorthEast,
            (ResizeDirection::East, ResizeDirection::South) => ResizeDirection::SouthEast,
            (ResizeDirection::East, _) => ResizeDirection::East,
            (_, ResizeDirection::South) => ResizeDirection::South,
            (_, ResizeDirection::North) => ResizeDirection::North,
            _ => return,
        };

        match self.window.drag_resize_window(direction) {
            Ok(()) => info!("크기 바꾸기 시작: {:?}", self.window.id()),
            Err(err) => info!("크기 바꾸기 실패: {err}"),
        }
    }

    fn set_occluded(&mut self, occluded: bool) {
        self.occluded = occluded;
        if !occluded {
            self.window.request_redraw();
        }
    }

    fn draw(&mut self) -> Result<(), Box<dyn Error>> {
        if self.occluded {
            info!("가려진 창은 그리지 않습니다: {:?}", self.window.id());
            return Ok(());
        }

        let color = if self.animated_fill_color {
            // 시간에 따라 세 채널이 서로 다른 위상으로 0..255를 오갑니다.
            let time = self.start_time.elapsed().as_secs_f32() * 1.5;
            let channel = |phase: f32| (((time + phase).sin() * 0.5 + 0.5) * 255.0) as u32;
            (channel(0.0) << 16) | (channel(2.1) << 8) | channel(4.2)
        } else {
            match self.theme {
                Theme::Light => 0xffe8_e8e8, // 밝은 회색
                Theme::Dark => 0xff52_5252,  // 중간 회색
            }
        };

        let mut buffer = self.surface.buffer_mut()?;
        buffer.fill(color);
        self.window.pre_present_notify();
        buffer.present()?;
        Ok(())
    }
}

struct Binding<T: Eq> {
    trigger: T,
    mods: ModifiersState,
    action: Action,
}

impl<T: Eq> Binding<T> {
    const fn new(trigger: T, mods: ModifiersState, action: Action) -> Self {
        Self { trigger, mods, action }
    }

    fn is_triggered_by(&self, trigger: &T, mods: &ModifiersState) -> bool {
        &self.trigger == trigger && &self.mods == mods
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    CloseWindow,
    ToggleCursorVisibility,
    CreateNewWindow,
    ToggleResizeIncrements,
    ToggleDecorations,
    ToggleResizable,
    ToggleFullscreen,
    ToggleMaximize,
    Minimize,
    NextCursor,
    NextCustomCursor,
    CycleCursorGrab,
    PrintHelp,
    DragWindow,
    DragResizeWindow,
    ShowWindowMenu,
    SetTheme(Option<Theme>),
    RequestResize,
    DumpMonitors,
    Message,
    ToggleAnimatedFillColor,
    ToggleContinuousRedraw,
    EmitSurfaceSize,
}

impl Action {
    fn help(&self) -> &'static str {
        match self {
            Action::CloseWindow => "창 닫기",
            Action::ToggleCursorVisibility => "커서 숨기기",
            Action::CreateNewWindow => "새 창",
            Action::ToggleDecorations => "테두리와 제목 표시줄 켜고 끄기",
            Action::ToggleResizable => "크기 조절 가능 여부 바꾸기",
            Action::ToggleFullscreen => "전체 화면 (테두리 없는 창)",
            Action::ToggleMaximize => "최대화",
            Action::Minimize => "최소화",
            Action::ToggleResizeIncrements => "25px 단위로만 크기 조절",
            Action::NextCursor => "다음 시스템 커서",
            Action::NextCustomCursor => "다음 사용자 지정 커서",
            Action::CycleCursorGrab => "커서 가두기 모드 바꾸기",
            Action::PrintHelp => "도움말",
            Action::DragWindow => "창 끌어 옮기기",
            Action::DragResizeWindow => "가장자리를 끌어 크기 바꾸기",
            Action::ShowWindowMenu => "창 메뉴 띄우기",
            Action::SetTheme(None) => "시스템 테마 따르기",
            Action::SetTheme(Some(Theme::Light)) => "밝은 테마",
            Action::SetTheme(Some(Theme::Dark)) => "어두운 테마",
            Action::RequestResize => "너비와 높이 맞바꾸기 요청",
            Action::DumpMonitors => "모니터 정보 출력",
            Action::Message => "프록시를 거쳐 메시지 보내기",
            Action::ToggleAnimatedFillColor => "색 애니메이션 켜고 끄기",
            Action::ToggleContinuousRedraw => "계속 다시 그리기 켜고 끄기",
            Action::EmitSurfaceSize => "1초마다 크기 출력",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self, f)
    }
}

fn decode_cursor(bytes: &[u8]) -> CustomCursorSource {
    let img = image::load_from_memory(bytes).unwrap().to_rgba8();
    let samples = img.into_flat_samples();
    let (_, w, h) = samples.extents();
    let (w, h) = (w as u16, h as u16);
    // 핫스팟(클릭 지점)을 가운데로 둡니다.
    CustomCursor::from_rgba(samples.samples, w, h, w / 2, h / 2).unwrap()
}

fn load_icon(bytes: &[u8]) -> Icon {
    let image = image::load_from_memory(bytes).unwrap().into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).expect("아이콘을 열지 못했습니다")
}

fn modifiers_to_string(mods: ModifiersState) -> String {
    let mut mods_line = String::new();
    // 단축키의 일부로 찍으므로 항상 +를 붙입니다.
    for (modifier, desc) in [
        (ModifiersState::SUPER, "Win+"),
        (ModifiersState::ALT, "Alt+"),
        (ModifiersState::CONTROL, "Ctrl+"),
        (ModifiersState::SHIFT, "Shift+"),
    ] {
        if mods.contains(modifier) {
            mods_line.push_str(desc);
        }
    }
    mods_line
}

fn mouse_button_to_string(button: MouseButton) -> Cow<'static, str> {
    match button {
        MouseButton::Left => "LMB",
        MouseButton::Right => "RMB",
        MouseButton::Middle => "MMB",
        MouseButton::Back => "Back",
        MouseButton::Forward => "Forward",
        MouseButton::Other(other) => return format!("button {other}").into(),
    }
    .into()
}

/// 차례로 바꿔 볼 시스템 커서.
const CURSORS: &[CursorIcon] = &[
    CursorIcon::Default,
    CursorIcon::Crosshair,
    CursorIcon::Pointer,
    CursorIcon::Move,
    CursorIcon::Text,
    CursorIcon::Wait,
    CursorIcon::Help,
    CursorIcon::Progress,
    CursorIcon::NotAllowed,
    CursorIcon::ContextMenu,
    CursorIcon::Cell,
    CursorIcon::VerticalText,
    CursorIcon::Alias,
    CursorIcon::Copy,
    CursorIcon::NoDrop,
    CursorIcon::Grab,
    CursorIcon::Grabbing,
    CursorIcon::AllScroll,
    CursorIcon::ZoomIn,
    CursorIcon::ZoomOut,
    CursorIcon::EResize,
    CursorIcon::NResize,
    CursorIcon::NeResize,
    CursorIcon::NwResize,
    CursorIcon::SResize,
    CursorIcon::SeResize,
    CursorIcon::SwResize,
    CursorIcon::WResize,
    CursorIcon::EwResize,
    CursorIcon::NsResize,
    CursorIcon::NeswResize,
    CursorIcon::NwseResize,
    CursorIcon::ColResize,
    CursorIcon::RowResize,
];

const KEY_BINDINGS: &[Binding<&'static str>] = &[
    Binding::new("Q", ModifiersState::CONTROL, Action::CloseWindow),
    Binding::new("H", ModifiersState::CONTROL, Action::PrintHelp),
    Binding::new("F", ModifiersState::SHIFT, Action::ToggleAnimatedFillColor),
    Binding::new("F", ModifiersState::CONTROL, Action::ToggleFullscreen),
    Binding::new("D", ModifiersState::CONTROL, Action::ToggleDecorations),
    Binding::new("L", ModifiersState::CONTROL, Action::CycleCursorGrab),
    Binding::new("P", ModifiersState::CONTROL, Action::ToggleResizeIncrements),
    Binding::new("R", ModifiersState::CONTROL, Action::ToggleResizable),
    Binding::new("R", ModifiersState::ALT, Action::RequestResize),
    Binding::new("R", ModifiersState::SHIFT, Action::ToggleContinuousRedraw),
    // M.
    Binding::new("M", ModifiersState::CONTROL.union(ModifiersState::ALT), Action::DumpMonitors),
    Binding::new("M", ModifiersState::CONTROL, Action::ToggleMaximize),
    Binding::new("M", ModifiersState::ALT, Action::Minimize),
    // N.
    Binding::new("N", ModifiersState::CONTROL, Action::CreateNewWindow),
    // C.
    Binding::new("C", ModifiersState::CONTROL, Action::NextCursor),
    Binding::new("C", ModifiersState::ALT, Action::NextCustomCursor),
    Binding::new("Z", ModifiersState::CONTROL, Action::ToggleCursorVisibility),
    // K. (master의 Cmd/Super+K는 Windows에서 Win+K가 연결 패널이라 Alt+K로 바꿨습니다.)
    Binding::new("K", ModifiersState::empty(), Action::SetTheme(None)),
    Binding::new("K", ModifiersState::ALT, Action::SetTheme(Some(Theme::Light))),
    Binding::new("K", ModifiersState::CONTROL, Action::SetTheme(Some(Theme::Dark))),
    Binding::new("S", ModifiersState::ALT, Action::EmitSurfaceSize),
    Binding::new("S", ModifiersState::CONTROL, Action::Message),
];

const MOUSE_BINDINGS: &[Binding<MouseButton>] = &[
    Binding::new(MouseButton::Left, ModifiersState::ALT, Action::DragResizeWindow),
    Binding::new(MouseButton::Left, ModifiersState::CONTROL, Action::DragWindow),
    Binding::new(MouseButton::Right, ModifiersState::CONTROL, Action::ShowWindowMenu),
];

// VS Code에서 아래 test_run 위의 "▶ Run Test | ⚙ Debug"로 이 예제만 띄웁니다.
// 터미널: cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit application::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "창을 띄우는 수동 실행용입니다"]
    fn test_run() {
        crate::run_test(super::run);
    }
}
