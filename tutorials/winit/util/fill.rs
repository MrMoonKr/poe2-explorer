// 모든 예제가 함께 쓰는 softbuffer 도우미입니다. (원본: winit/examples/util/fill.rs)
//
// winit은 창만 만들고 픽셀은 건드리지 않으므로, 예제들은 softbuffer로 창 전체를
// 한 가지 색으로 칠해 "창이 살아 있다"는 것만 보여 줍니다.
// 픽셀 형식은 0x00RRGGBB입니다. (맨 위 바이트는 무시됩니다.)

use std::borrow::Borrow;
use std::num::NonZeroU32;

use softbuffer::Surface;
use winit::dpi::PhysicalSize;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

/// 예제들의 기본 배경색입니다.
pub const DEFAULT_COLOR: u32 = 0xff18_1818;

/// 표면 버퍼를 창 크기에 맞춥니다. 최소화된 창처럼 크기가 0이면 건너뜁니다.
/// 크기를 바꿨으면 true를 돌려줍니다.
pub fn resize<D: HasDisplayHandle, W: HasWindowHandle>(
    surface: &mut Surface<D, W>,
    size: PhysicalSize<u32>,
) -> bool {
    let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
    else {
        return false;
    };
    surface.resize(width, height).expect("softbuffer 표면 크기를 바꾸지 못했습니다");
    true
}

/// 창을 한 가지 색으로 칠해서 화면에 올립니다.
///
/// `W`는 `Window`, `Rc<Window>`, `Arc<Window>` 어느 것이든 됩니다(`Borrow<Window>`).
pub fn fill_with_color<D, W>(surface: &mut Surface<D, W>, color: u32)
where
    D: HasDisplayHandle,
    W: HasWindowHandle + Borrow<Window>,
{
    let size = surface.window().borrow().inner_size();
    if !resize(surface, size) {
        return;
    }

    // 그리기 직전에 알려 주면 OS가 프레임 타이밍을 맞추는 데 씁니다. (Windows에서는 아무 일도 안 함)
    surface.window().borrow().pre_present_notify();

    let mut buffer = surface.buffer_mut().expect("softbuffer 버퍼를 얻지 못했습니다");
    buffer.fill(color);
    buffer.present().expect("softbuffer 버퍼를 화면에 올리지 못했습니다");
}

/// 기본 배경색으로 칠합니다.
pub fn fill<D, W>(surface: &mut Surface<D, W>)
where
    D: HasDisplayHandle,
    W: HasWindowHandle + Borrow<Window>,
{
    fill_with_color(surface, DEFAULT_COLOR);
}

/// 수정자 키를 뺀 키를 돌려줍니다. Ctrl+Q를 누르면 `logical_key`는 제어 문자가 될 수
/// 있지만 이 값은 "q"입니다. 단축키를 판별할 때 씁니다.
pub fn key_without_modifiers(event: &winit::event::KeyEvent) -> winit::keyboard::Key {
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
    event.key_without_modifiers()
}
