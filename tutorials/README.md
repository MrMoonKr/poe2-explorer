# PoE2 Explorer의 egui · eframe · wgpu 실습

[그래픽스 100강과 HLSL → WGSL 포팅 실습](AGENTS.md)은 Explorer의 로컬 PoE2 설치본을 사용합니다. VS Code에서 **Rust: PoE2 Graphics 001–100 (debug)** 를 선택하거나 `cargo run --locked --bin ggpk-explorer -- graphics-lab 001`로 시작합니다. 아래 01~35강은 게임 설치 없이 별도로 실행합니다.

각 주차의 진입점이 `01_app.rs`부터 `35_gi_cascades.rs`까지 순서대로 놓여 있습니다. 01~32주는 에디터 제작, 33~35주는 [GI 심화 실습](33-35_gi.md)입니다. 교육용 패키지가 창과 GPU 장치를 초기화하므로 PoE2 설치와 게임 에셋 없이 실습할 수 있습니다. UI는 egui 기본 스타일과 기본 도킹 위젯으로 구성합니다.

```powershell
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target -- --list
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target -- 04
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target -- 32
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target -- 33
```

egui 없이 winit만으로 창을 다루는 공식 예제 11개는 [winit/](winit/README.md)에 0.30 API로 옮겨 두었습니다. `cargo run --manifest-path tutorials/Cargo.toml --target-dir target --bin winit -- window`로 실행합니다.

VS Code에서는 Microsoft C/C++ 확장의 **Rust: Tutorial 01–35 (debug)** 구성을 선택한 뒤, F5로 시작하고 주차를 고릅니다. GPU가 필요한 예제는 wgpu를 지원하는 데스크톱 세션에서 실행합니다.

## 순서대로 따라가기

| 주차 | 실습 | 화면에서 확인할 동작 |
|---|---|---|
| 01 | `App::ui`와 구조체 상태 | 버튼을 눌러 카운터가 유지되는지 확인 |
| 02 | 패널, 위젯, 목록 | 패널 경계를 드래그하고 표시할 행 수 조정 |
| 03 | `CreationContext`와 `RenderState` | 어댑터, 창 포맷, 장치 한계 확인 |
| 04 | WGSL, 정점·인덱스, 콜백 | egui 중앙 영역의 삼각형 |
| 05 | `prepare()`의 유니폼 업로드 | 회전과 색상을 변경 |
| 06 | `Response` 입력 | 캔버스를 드래그하고 휠로 회전 |
| 07 | GPU 텍스처 등록 | 체크무늬 또는 디스크의 PNG·JPEG를 `egui::Image`로 표시 |
| 08 | 셰이더 인스펙터 | 삼각형과 텍스처 미리보기를 한 화면에서 확인 |
| 09 | 좌표 변환 | 모델 이동이 로컬, 월드, 뷰, 클립, NDC에 미치는 영향 확인 |
| 10 | 깊이 버퍼와 카메라 | 우클릭 드래그, 휠, 우클릭+WASD로 큐브 관찰 |
| 11 | 렌더 타깃과 리사이즈 | 왼쪽 패널 경계를 끌어 텍스처 크기 변경 |
| 12 | 절차형 격자와 방향 표시 | 카메라를 움직여 `fwidth`로 필터링한 바닥과 방향 축 비교 |
| 13 | glTF 정점과 인덱스 | 삼각형 메시가 포함된 `.glb` 또는 `.gltf` 열기 |
| 14 | Blinn–Phong과 다중 광원 | 방향광을 기준으로 포인트 라이트 세기와 감쇠 확인 |
| 15 | GGX와 채널 패킹 | 금속성·거칠기·패킹 강도를 조절하고, G 반전과 Fresnel 근사를 비교 |
| 16 | HDR 모델 뷰어 | 노출을 바꾸고 톤매핑과 클램핑 비교 |
| 17 | 탭 도킹과 `Storage` | 탭을 옮긴 뒤 창을 닫고 재실행 |
| 18 | 씬 그래프 | 부모와 자식 큐브의 월드 위치 확인 |
| 19 | 계층 편집 | 엔티티 생성·삭제, 노드 드롭과 루트 이동 |
| 20 | 인스펙터 | 이름, 위치, Y 회전, 균일 스케일, 색 편집 |
| 21 | 폴더 감시와 에셋 목록 | glTF가 있는 폴더를 열고 리스트·그리드 전환 |
| 22 | 에셋 드롭과 메뉴 | 모델을 Scene 또는 Inspector에 드롭 |
| 23 | RON 직렬화 | Scene 메뉴에서 저장 후 다시 열기 |
| 24 | 씬 빌더 | 배치, 계층 편집, 저장을 연속 수행 |
| 25 | CPU 레이 피킹 | 큐브를 클릭해 선택 색 확인 |
| 26 | 트랜스폼 기즈모 | 축 끝점을 드래그해서 이동·회전·스케일 조작 |
| 27 | Undo/Redo | 편집하고 Ctrl+Z / Ctrl+Y로 복원 |
| 28 | 독립 렌더 타깃 두 개 | Scene과 Game에서 같은 씬을 다른 카메라와 노출로 보기 |
| 29 | 셰이더 핫 리로드 | `14_lights.wgsl`의 하늘·땅 색을 수정하고 오류 시 기존 파이프라인 유지 확인 |
| 30 | 콘솔과 비동기 로딩 | glTF를 열고 컨트롤을 조작하며 결과 메시지 확인 |
| 31 | Play/Stop 스냅샷 | Play에서 회전한 큐브가 Stop에서 복원되는지 확인 |
| 32 | 컴퓨트 셰이더와 인스턴싱 | Compute instances를 켜고 두 뷰가 공유하는 100개 인스턴스 관찰 |
| 33 | GI 1회 · 1바운스 확산 반사 | Direct와 Indirect를 전환해 흰 바닥에 번지는 벽 색 비교 |
| 34 | GI 2회 · 방향성 프로브 격자 | Coarse grid와 Ray reference를 비교하고 가시성 필터로 빛샘 관찰 |
| 35 | GI 3회 · 두 단계 캐스케이드 | Coverage로 전환 경계를 확인하고 근거리 격자만 다시 계산 |

## 셰이더 학습 순서

같은 셰이더가 에디터에 어떤 데이터를 요구하는지 실습 중에 확인합니다. 아래 WGSL은 교육용으로 작성한 코드이며 저장소의 [PoE2 셰이더 조사 기록](../AGENTS_SHADER.md)에서 확인한 기법을 참고합니다.

| 주차와 소스 | 읽을 부분과 실험 | 에디터에서 쓰는 곳 |
|---|---|---|
| 04–05 · [삼각형](04_triangle.wgsl) | HLSL의 정점·픽셀 셰이더와 cbuffer에 대응하는 `@vertex`, `@fragment`, `var<uniform>`을 확인합니다. 색과 변환 행렬을 바꿉니다. | 셰이더 인스펙터에서 UI 값이 GPU로 전달되는 경로 |
| 07 · [텍스처](07_texture.rs) | 이미지 업로드와 `TextureView`, 샘플러, egui 텍스처 ID를 따라갑니다. | 썸네일과 렌더 타깃을 표시하는 경로 |
| 09–11 · [장면 셰이더](10_scene.wgsl) | 월드 위치와 노멀이 정점에서 프래그먼트로 전달되는 과정, WGSL의 `M * v`, wgpu의 0~1 깊이 범위를 확인합니다. | 깊이 테스트, 카메라, 리사이즈 가능한 Scene 뷰 |
| 12 · [격자](12_grid.wgsl) | HLSL의 `fwidth`와 같은 화면 미분을 사용합니다. 미분을 제거했을 때 멀리 있는 선이 어떻게 달라지는지 비교합니다. | 카메라 이동 중에도 읽기 쉬운 기준면 |
| 14–15 · [조명](14_lights.wgsl), [머티리얼](15_material.wgsl) | Blinn–Phong을 기준으로 GGX, Smith 기하 항, Schlick과 exp2 Fresnel 근사를 비교합니다. PoE2의 `NormalGlossAO` 관례에 맞춰 RG 노멀·B AO·A 글로스를 읽고 `1 - gloss`로 거칠기를 얻습니다. | 머티리얼 인스펙터의 채널 디버그와 조명 확인. 참고 [Explorer 조명 셰이더](../src/render/shaders/lighting.wgsl) |
| 16, 28 · [출력 패스](16_present.wgsl) | 선형 `Rgba16Float`에 1보다 큰 밝기를 보관합니다. 전체 화면 삼각형이 노출·톤매핑·sRGB 인코딩을 적용해 egui에 보여 줄 텍스처를 만듭니다. | Scene/Game 뷰의 독립 노출 제어. 참고 [Explorer 출력 셰이더](../src/render/shaders/present.wgsl) |
| 29 · [씬 셰이더 조립](04_gpu.rs) | 번호순 WGSL 파일을 조합하고, 바인딩을 깨뜨렸을 때 검증 오류가 표시되는지 확인합니다. | 편집 중 실패해도 직전 셰이더를 유지하는 작업 흐름 |
| 32 · [컴퓨트 인스턴스](32_instances.wgsl) | HLSL의 `RWStructuredBuffer`에 해당하는 `var<storage, read_write>`를 갱신합니다. 렌더 패스는 같은 버퍼를 인스턴스 정점 입력으로 읽습니다. | Scene과 Game이 공유하는 GPU 효과. 참고 [Explorer 파티클 컴퓨트](../src/render/shaders/particle_sim.wgsl) |

15주의 노멀 UV는 단순 투영이며 연습용 데이터는 Rust에서 생성합니다. 16주의 출력에는 비교하기 쉬운 Reinhard 곡선을 사용합니다. 32주의 GPU 효과는 컴퓨트에서 위치를 계산하는 인스턴스 예제입니다. 실제 게임의 지역별 색 보정, 스키닝, 그림자 필터, 소프트 파티클, 굴절, SSAO는 추가 학습 주제로 남깁니다.

## 공통 소스 읽는 순서

- `main.rs`에서 `run_native()`와 주차 선택을 찾습니다. egui 0.38에서는 `App::ui()`가 필수 메서드이고, 위젯은 `Panel::left()` 등으로 배치합니다.
- `01_shared_ui.rs`와 `04_gpu.rs`에는 콜백 직접 그리기와 네이티브 텍스처 등록 예제가 있습니다. `10_viewport.rs`는 논리 좌표를 물리 픽셀로 바꾸고 컬러·깊이 텍스처를 리사이즈하며 기존 `TextureId`를 갱신합니다.
- `10_model.rs`는 9~16주의 3D 실험을 연결합니다. `18_scene_data.rs`와 `17_editor.rs`에는 씬 데이터와 17~32주의 에디터 동작이 있습니다. 격자, 메시 로딩, 계층 위젯, 인스펙터, 피킹, 로그 수집의 구현은 각각 12·13·19·20·25·30주 파일에 있습니다. 뒤 주차에서 공통 파이프라인을 재사용합니다.
- 실제 Explorer의 적용 사례는 `../src/ui/app.rs`와 `../src/ui/mesh_preview/wgpu_view.rs`에서 확인할 수 있습니다. 실제 뷰어는 콜백의 `prepare()`에서 오프스크린 렌더링을 하고 `paint()`에서 합성합니다. 실습의 11주차는 오프스크린 결과를 egui 텍스처로 등록하는 경로입니다.

glTF 로더는 삼각형 프리미티브의 기하를 읽습니다. 머티리얼 실습은 별도로 생성한 텍스처를 사용합니다. 에셋 브라우저는 폴더 탐색과 파일 목록·그리드를 제공하며 피킹은 정규화한 메시의 근사 바운딩 박스를 사용합니다. 기즈모는 축별 이동과 Y축 회전, 균일 스케일을 제공합니다. Undo/Redo는 씬 스냅샷 스택을 사용합니다. 32주의 시간 표시는 egui 프레임 간격입니다.

GPU가 있는 환경에서는 `cargo test --locked --manifest-path tutorials/Cargo.toml --target-dir target -- --ignored`로 텍스처 ID 유지, HDR 출력과 인스턴스 컴퓨트의 wgpu 검증을 실행할 수 있습니다.
