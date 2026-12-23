# winit 공식 예제 (0.30, Windows)

[winit master의 examples](https://github.com/rust-windowing/winit/tree/master/winit/examples)를 이 저장소가 쓰는 **winit 0.30**(eframe와 같은 버전)으로 옮겨 쓰고 한국어 설명을 붙였습니다. Windows 기준입니다. 00주차([00_winit.rs](../00_winit.rs))를 마친 뒤 창 API를 더 살펴볼 때 봅니다.

```powershell
cargo run --manifest-path tutorials/Cargo.toml --target-dir target --bin winit              # 목록
cargo run --manifest-path tutorials/Cargo.toml --target-dir target --bin winit -- window
```

로그는 터미널에 `tracing`의 INFO로 나옵니다. winit은 프로세스마다 이벤트 루프를 하나만 만들 수 있어서 [main.rs](main.rs)에서 루프를 하나 만들고 고른 예제에 넘깁니다.

| 예제 | 배우는 것 | 해볼 것 |
|---|---|---|
| [window](window.rs) | 가장 작은 `ApplicationHandler`, `Resized`/`RedrawRequested` | 창을 움직이고 키를 누르면서 이벤트 순서 보기 |
| [control_flow](control_flow.rs) | `Wait`/`WaitUntil`/`Poll`, `StartCause` | 1, 2, 3, R을 누르고 `new_events` 원인 비교 |
| [run_on_demand](run_on_demand.rs) | 같은 루프를 다시 실행하는 `run_app_on_demand` | 첫 창을 닫으면 5초 뒤 두 번째 창이 뜸 |
| [pump_events](pump_events.rs) | 내 루프에서 `pump_app_events`로 이벤트 처리 | 매 바퀴 `Update()` 로그 |
| [child_window](child_window.rs) | `with_parent_window`로 만든 자식 창(WS_CHILD) | 아무 키나 눌러 자식 창 추가 |
| [dialog](dialog.rs) | 소유 창(`with_owner_window`), 모달(`set_enable`) | N, M으로 겹겹이 열고 D로 닫기 |
| [popup](popup.rs) | 테두리 없는 팝업, 화면 가장자리에서 뒤집기/밀기 | 창을 화면 구석으로 옮긴 뒤 A |
| [ime](ime.rs) | 한글 조합(`Preedit`)과 확정(`Commit`), 조합 창 위치 | 한글을 쳐 보고 창 제목에서 확인 |
| [dnd](dnd.rs) | `HoveredFile`/`DroppedFile` | 탐색기에서 이미지 파일 끌어다 놓기 |
| [clipboard](clipboard.rs) | 텍스트와 HTML 복사, 붙여넣기 | C로 복사해 워드에 붙여넣기, 다른 곳에서 복사한 뒤 V |
| [application](application.rs) | 창 API 종합: 커서, 전체 화면, 테마, 모니터, 프록시 | Ctrl+H로 단축키 목록 보기 |

## master(0.31)와 다른 점

master 예제는 아직 출시되지 않은 0.31 API로 쓰여 있습니다. 옮기면서 바꾼 이름은 다음과 같습니다.

| master (0.31) | 여기 (0.30) |
|---|---|
| `can_create_surfaces()` | `resumed()` |
| `proxy_wake_up()`, `proxy.wake_up()` | `user_event()`, `proxy.send_event(())` |
| `run_app(Box::new(app))` | `run_app(&mut app)` |
| `&dyn ActiveEventLoop`, `Box<dyn Window>` | `&ActiveEventLoop`, `Window` |
| `WindowAttributes::default()` | `Window::default_attributes()` |
| `SurfaceResized`, `surface_size()`, `with_surface_size()` | `Resized`, `inner_size()`, `with_inner_size()` |
| `PointerMoved`/`PointerEntered`/`PointerLeft`/`PointerButton` | `CursorMoved`/`CursorEntered`/`CursorLeft`/`MouseInput` |
| `event.key_without_modifiers` (필드) | `KeyEventExtModifierSupplement::key_without_modifiers()` |
| `ImeRequest::Enable/Update/Disable` | `set_ime_allowed`, `set_ime_purpose`, `set_ime_cursor_area` |
| `WindowType::Dialog` + `with_modal` | `with_owner_window(HWND)` + 소유자 `set_enable(false)` |
| `WindowType::Popup` + `WindowPositioner` | 테두리 없는 소유 창 + 모니터 영역 계산 |
| `set_clipboard`, `fetch_data_transfer` | [arboard](https://crates.io/crates/arboard) 크레이트 |
| `DragEntered`/`DataTransferReceived`, `start_drag` | `HoveredFile`/`DroppedFile` (파일 받기만 가능) |

master에는 있지만 옮기지 않은 것:

- `custom_backend.rs`: 0.31에 새로 생긴 `EventLoop::from_backend`를 보여 주는 예제라 0.30에는 대응하는 기능이 없습니다.
- `x11_embed.rs`: X11 전용입니다.
- ImeHint, 주변 텍스트, 창에서 끌어내기, primary selection 등 0.31에만 있거나 Windows에 없는 기능입니다. 각 파일 머리말에 적었습니다.

[data/](data/)의 PNG 이미지(아이콘, 커서)는 winit 저장소에서 가져왔습니다(Apache-2.0).
