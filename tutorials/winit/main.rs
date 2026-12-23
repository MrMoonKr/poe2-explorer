// winit 공식 예제(https://github.com/rust-windowing/winit/tree/master/winit/examples)를
// 이 저장소가 쓰는 winit 0.30(eframe와 같은 버전)으로 옮겨 쓴 모음입니다. Windows 기준입니다.
//
// master의 예제는 아직 출시되지 않은 0.31 API로 쓰여 있습니다. 옮기면서 바뀐 이름은
// README.md의 표에 정리했습니다.
//
// 실행: cargo run --manifest-path tutorials/Cargo.toml --target-dir target --bin winit -- <예제>
// 목록: 같은 명령에서 <예제>를 빼면 됩니다.
//
// winit은 프로세스당 EventLoop를 하나만 만들 수 있습니다. 그래서 여기서 한 번 만들어
// 각 예제의 run()에 넘깁니다.

use std::error::Error;
use std::process::ExitCode;

use winit::event_loop::EventLoop;

#[path = "util/fill.rs"]
mod fill;

mod application;
mod child_window;
mod clipboard;
mod control_flow;
mod dialog;
mod dnd;
mod ime;
mod popup;
mod pump_events;
mod run_on_demand;
mod window;

type Run = fn(EventLoop<()>) -> Result<(), Box<dyn Error>>;

/// (이름, 설명, 진입점). 쉬운 것부터 순서대로입니다.
const EXAMPLES: &[(&str, &str, Run)] = &[
    ("window", "창 하나를 띄우고 이벤트를 출력", window::run),
    ("control_flow", "Wait / WaitUntil / Poll 비교 (1, 2, 3, R)", control_flow::run),
    ("run_on_demand", "같은 EventLoop를 두 번 실행", run_on_demand::run),
    ("pump_events", "내 게임 루프에서 이벤트를 퍼 오기", pump_events::run),
    ("child_window", "부모 창 안에 자식 창 (아무 키)", child_window::run),
    ("dialog", "소유 창과 모달 대화 상자 (N, M, D)", dialog::run),
    ("popup", "커서 위치의 팝업, 화면 가장자리 처리 (A, D, 방향키)", popup::run),
    ("ime", "IME(한글 입력) 조합과 확정 (Ctrl+I, Ctrl+P)", ime::run),
    ("dnd", "파일 끌어다 놓기", dnd::run),
    ("clipboard", "클립보드 복사/붙여넣기 (C, V)", clipboard::run),
    ("application", "창 API 종합 (Ctrl+H로 단축키 목록)", application::run),
];

fn print_list() {
    eprintln!("실행할 예제를 고르세요: cargo run --bin winit -- <예제>\n");
    for (name, about, _) in EXAMPLES {
        eprintln!("  {name:<14} {about}");
    }
}

/// 각 예제의 `tests::test_run()`이 부르는 공통 실행기입니다.
///
/// VS Code(rust-analyzer)에서 `test_run` 위의 "▶ Run Test | ⚙ Debug"로 그 예제만 띄웁니다.
/// 터미널에서는 이름이 겹치지 않도록 --exact를 붙입니다.
///   cargo test --manifest-path tutorials/Cargo.toml --target-dir target --bin winit \
///     window::tests::test_run -- --ignored --exact --nocapture
#[cfg(test)]
fn run_test(run: Run) {
    use winit::error::EventLoopError;
    use winit::platform::windows::EventLoopBuilderExtWindows;

    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .try_init();

    // cargo test는 메인 스레드가 아닌 곳에서 테스트를 돌리므로 Windows에서 허용해 줍니다.
    let mut builder = EventLoop::builder();
    builder.with_any_thread(true);
    match builder.build() {
        Ok(event_loop) => run(event_loop).expect("예제 실행 실패"),
        // 이벤트 루프는 프로세스당 하나뿐입니다. `-- --ignored`로 여러 예제를 한꺼번에 돌리면
        // 먼저 잡은 하나만 실행하고 나머지는 건너뜁니다.
        Err(EventLoopError::RecreationAttempt) => {
            eprintln!("건너뜀: 이 프로세스에서 이미 다른 예제가 이벤트 루프를 쓰고 있습니다");
        }
        Err(err) => panic!("이벤트 루프를 만들지 못했습니다: {err}"),
    }
}

fn main() -> ExitCode {
    // 예제들은 tracing의 info!로 로그를 남깁니다. RUST_LOG 없이 INFO까지 보여 줍니다.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    let Some(name) = std::env::args().nth(1) else {
        print_list();
        return ExitCode::from(2);
    };
    let Some((_, _, run)) = EXAMPLES.iter().find(|(n, _, _)| *n == name) else {
        eprintln!("'{name}' 예제가 없습니다.\n");
        print_list();
        return ExitCode::from(2);
    };

    let result = EventLoop::new()
        .map_err(Into::into)
        .and_then(run);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("오류: {err}");
            ExitCode::FAILURE
        }
    }
}
