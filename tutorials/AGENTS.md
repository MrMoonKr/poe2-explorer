# PoE2 리소스로 배우는 컴퓨터 그래픽스와 게임 렌더러

첫 과제는 **방패의 흠집과 윤곽선이 각각 어디서 생기는지** 증명하는 것이다. 마지막 과제는 한 지역의 렌더링 패스를 추적하고, 직접광 결과에서 GI를 계산하려면 어떤 데이터를 어느 해상도로 저장해야 할지 설계하고 검증하는 것이다.

## 시작 방법

Explorer에서 사용하는 로컬 PoE2 Steam Bundles2 또는 GGPK 경로를 읽는다. 게임 파일은 저장소에 복사하지 않는다. 설치 경로가 없으면 먼저 Explorer에서 PoE2 설치본을 연다. VS Code에서 **Rust: PoE2 Graphics 001–100 (debug)** 를 고르고 F5로 실행한다. 처음에는 인덱스와 셰이더를 읽은 뒤 창이 열린다. 실행 중에는 왼쪽 강의 목록에서 이동한다.

```powershell
cargo run --locked --bin ggpk-explorer -- graphics-lab 001
cargo run --locked --bin ggpk-explorer -- graphics-lab 052 art/models/npc/marakethguards/attachments/marakethguardbuckler.fmt
cargo run --locked --bin ggpk-explorer -- graphics-lab 091 --verify
```

**첫 10분** 동안 아래 순서로 확인한다.

1. Wireframe에서 금속 고리와 흠집을 찾고 화면을 확대한다. 선만 보이면 Wireframe을 끈다.
2. 표면을 클릭한다. 화면의 위치, 삼각형 번호, 인덱스 세 개, 정점 좌표와 UV, LOD 0 색을 기록한다. 카메라를 바꿨다면 다시 클릭한다.
3. 면 법선 → 정점 법선 보간 → 노멀 맵 적용으로 전환한다. 실루엣은 유지되고 미세한 색 변화가 추가되는 지점을 찾는다.
4. N·L → 그림자 PCF → 직접 확산광 → 직접 정반사 → 최종 합성을 비교한다. Shift 드래그로 스튜디오 광원을 옮겨 그림자와 하이라이트가 다르게 움직이는 이유를 설명한다.
5. 검색창에 lighting.ffx를 입력해 설치본 원문을 연다. lighting.wgsl과 비교하고, 보이는 규칙이 게임 원본에서 확인한 사실인지 Explorer의 근사인지 기록한다.

## 수업 구성

| 범위 | 실제로 다룰 데이터 | 제출할 결과 |
|---|---|---|
| 001~018 기초와 수학 | 방패의 정점 하나, 면 하나, 텍셀 하나 | 면적, 법선, 클릭 지점 UV를 손으로 검산한 기록 |
| 019~038 GPU와 이식 | 인덱스, 정점 레이아웃, 바인딩, 셰이더 변형 | 한 드로의 리소스 표와 HLSL에서 WGSL로 옮길 때의 규약 |
| 039~054 3D와 재질 | 카메라, 깊이, UV, 탄젠트, .sm과 .smd | 두 시점의 보간 오차와 노멀 맵 이음새 분석 |
| 055~070 빛과 가시성 | 광택, 그림자 맵, 환경 큐브, 깊이 | 한 지점에서 입사각, 가시성, 반사율을 따로 설명 |
| 071~086 엔진 구현 | 지역 인스턴스, 패스, 저장 버퍼, 동기화 | 자원 수명도와 한 프레임의 GPU 작업량 |
| 087~100 GI | 실제 메시 한 점의 광선 추적, 방 전체의 프로브, 원본 GI 코드 | 표본 수별 결과와 캐스케이드 패스 설계서 |

## 구현을 읽는 순서

- [설치본 열기](../src/cli.rs) → [가상 경로 읽기](../src/data_export/source.rs) → [FMT 파서](../src/parsers/model/fmt.rs) → [MeshData 생성과 CPU 래스터화](../src/ui/mesh_preview.rs)
- [실습 창과 삼각형 검사](graphics/poe.rs) → [드로와 인스턴스](../src/ui/mesh_preview/gpu.rs) → [GPU 버퍼와 패스](../src/ui/mesh_preview/wgpu_view.rs) → [정점과 표면 계산](../src/render/shaders/mesh.wgsl)
- [지역 조립](../src/ui/hideout_viewer/world.rs) → [환경광](../src/render/shaders/scene_light.wgsl) → [차폐](../src/render/shaders/occlusion.wgsl) → [화면 출력](../src/render/shaders/present.wgsl)
- [실습용 광선 데이터 준비](graphics/poe_bounce.rs) → [광선 교차와 그룹 축약](graphics/poe_bounce.wgsl) → [프로브와 캐스케이드 비교](33-35_gi.md) → [원본 조사 기록](../AGENTS_SHADER.md)

## 실험 조건과 한계

**개별 모델**은 방패 또는 대검을 고른 후 열기를 누른다. 다른 .fmt, .sm, .smd 가상 경로도 입력할 수 있다. 스킨은 바인드 포즈로 읽는다. CPU 클릭 검사는 투영된 삼각형에서 가장 가까운 점을 고르며 알파 컷아웃, 컬링, 근평면에 걸친 면, MSAA 경계 처리를 단순화한다. UV 수치는 클릭 순간의 값이다.

**진단 출력**은 GPU와 Lit을 켠 상태에서 사용한다. 프래그먼트에서 선택한 값을 색으로 기록한 뒤 기존 화면 후처리를 통과한다. 최종 화면의 회색값은 원시 깊이나 조도 수치와 다르다. 재질 AO와 SSAO, 환경광과 동적 GI를 구분한다.

**지역**은 은신처 또는 Act 1 레벨 로드로 연다. 지역 조립과 텍스처 디코딩은 백그라운드에서 진행되며 디버그 빌드에서는 수 분이 걸릴 수 있다. GPU에서 동일 메시의 복제 수와 데칼 수를 확인한다. 환경 파일이 있으면 경로 옆 체크를 꺼서 스튜디오와 비교한다. 지역에는 개별 삼각형 검사와 입자 재생을 적용하지 않는다.

**광선 추적**은 개별 모델에서 버튼을 눌렀을 때만 실행하는 한 지점의 참조 계산이다. 정점 순서와 보간 법선으로 반구를 정하고, 불투명 삼각형과 회색 바닥을 검사한다. 두 번째 표면의 반사율은 면 중심의 색을 사용한다. 법선 맵, 금속, 반투명, 환경 큐브는 생략한다. GPU 버퍼 생성과 동기 읽기가 포함되므로 버튼 응답 시간으로 실시간 패스 비용을 판단하지 않는다.

**수치 검산**은 게임 설치가 없어도 가능하다. VS Code의 Graphics numeric 또는 아래 명령을 사용한다. 각 강의 하단에 접힌 수치 예제는 한 수식만 분리한 것이다. 실제 장면은 공유 렌더러와 위 소스에서 실행된다. CSM, deferred 전환, 시간 누적, 다중 반사, PoE2 GI 통합은 분석·설계 과제다.

```powershell
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target --bin graphics -- 056
cargo test --locked --bin ggpk-explorer every_shader_compiles_in_every_variant
cargo test --locked --bin ggpk-explorer graphics_lab_buckler_outputs -- --ignored
```

## GI 최종 과제

기존 실행기로 33, 34, 35를 차례로 실행한다. 카메라와 광원을 같은 위치에 두고 노출을 고정하며 Indirect gain은 1로 둔다. Direct, Indirect, Combined를 각각 기록한다. 선형 공간에서 합성한 뒤 톤매핑하므로 화면의 두 픽셀 값을 단순 합산하면 차이가 생긴다.

33강의 광선 수를 늘려 비교용 이미지를 만든다. 34강에서는 상자 아래의 빛샘을 찾고 35강에서는 Coverage로 두 격자의 혼합 경계를 확인한다. 광선 수의 단위가 픽셀당인지 프로브당인지 함께 기록한다. 성능 측정에는 장면 렌더링 시간을 사용한다. 이 과정의 콘솔 실행 시간에는 장치 생성과 GPU 읽기 대기가 포함된다.

[원본 조사 기록](../AGENTS_SHADER.md)의 GI 파일별로 진입점, 좌표계, 입력 텍스처, 출력 형식, 다음 소비 패스를 표로 만든다. 093~100강의 가정과 실제 소스에서 확인한 사실을 구분한다.

## 수정과 검증

강의 문서는 [화면 등록 목록](graphics/pages.rs)에서 읽는다. 수치 예제는 번호별 `.md`, `.rs`, `.wgsl` 세 파일과 [등록 목록](graphics/index.rs)을 함께 관리한다. 문서 예시와 깊이 왕복은 CPU 테스트로, 전체 셰이더 컴파일과 수치 비교는 GPU 검사로 확인한다.

```powershell
cargo test --locked --manifest-path tutorials/Cargo.toml --target-dir target --bin graphics
cargo run --locked --manifest-path tutorials/Cargo.toml --target-dir target --bin graphics -- --check
```

## 01 그래픽스 기초

- [001 화면과 픽셀](graphics/001.md)
- [002 CPU와 GPU](graphics/002.md)
- [003 해상도](graphics/003.md)
- [004 RGBA 합성](graphics/004.md)
- [005 색상 정밀도](graphics/005.md)
- [006 sRGB 디코딩](graphics/006.md)
- [007 프레임 시간](graphics/007.md)
- [008 화면 초기화](graphics/008.md)

## 02 그래픽스 수학

- [009 스칼라와 벡터](graphics/009.md)
- [010 방향 벡터](graphics/010.md)
- [011 길이와 정규화](graphics/011.md)
- [012 내적](graphics/012.md)
- [013 외적](graphics/013.md)
- [014 삼각함수](graphics/014.md)
- [015 행렬 곱](graphics/015.md)
- [016 동차 좌표](graphics/016.md)
- [017 역전치 행렬](graphics/017.md)
- [018 선형 보간](graphics/018.md)

## 03 GPU 파이프라인

- [019 장치와 큐](graphics/019.md)
- [020 GPU 버퍼](graphics/020.md)
- [021 정점 버퍼](graphics/021.md)
- [022 인덱스 버퍼](graphics/022.md)
- [023 정점 셰이더](graphics/023.md)
- [024 래스터화](graphics/024.md)
- [025 프래그먼트 셰이더](graphics/025.md)
- [026 렌더 파이프라인](graphics/026.md)
- [027 Uniform과 Bind Group](graphics/027.md)
- [028 렌더 패스와 명령 기록](graphics/028.md)

## 04 HLSL → WGSL

- [029 자료형 변환](graphics/029.md)
- [030 행렬과 벡터](graphics/030.md)
- [031 시맨틱과 입출력](graphics/031.md)
- [032 상수 버퍼](graphics/032.md)
- [033 레지스터와 바인딩](graphics/033.md)
- [034 텍스처와 샘플러](graphics/034.md)
- [035 내장 함수](graphics/035.md)
- [036 패딩과 정렬](graphics/036.md)
- [037 인클루드와 매크로](graphics/037.md)
- [038 포팅 검증](graphics/038.md)

## 05 공간과 카메라

- [039 로컬 공간](graphics/039.md)
- [040 월드 공간](graphics/040.md)
- [041 뷰 공간](graphics/041.md)
- [042 원근 투영](graphics/042.md)
- [043 클립 공간과 NDC](graphics/043.md)
- [044 깊이 버퍼](graphics/044.md)
- [045 직교와 원근](graphics/045.md)
- [046 월드 위치 복원](graphics/046.md)

## 06 메시와 텍스처

- [047 메시 구조](graphics/047.md)
- [048 UV 매핑](graphics/048.md)
- [049 텍스처 필터](graphics/049.md)
- [050 밉맵과 LOD](graphics/050.md)
- [051 법선과 접선](graphics/051.md)
- [052 노멀 맵과 TBN](graphics/052.md)
- [053 머티리얼 채널 패킹](graphics/053.md)
- [054 스키닝](graphics/054.md)

## 07 조명과 PBR

- [055 환경광](graphics/055.md)
- [056 Lambert 확산 반사](graphics/056.md)
- [057 방향광](graphics/057.md)
- [058 점광원](graphics/058.md)
- [059 스포트라이트](graphics/059.md)
- [060 거리 감쇠](graphics/060.md)
- [061 Blinn–Phong](graphics/061.md)
- [062 PBR과 BRDF](graphics/062.md)
- [063 Cook–Torrance](graphics/063.md)
- [064 환경 맵과 IBL](graphics/064.md)

## 08 그림자와 가시성

- [065 가시성](graphics/065.md)
- [066 그림자 맵](graphics/066.md)
- [067 Shadow Bias](graphics/067.md)
- [068 PCF](graphics/068.md)
- [069 캐스케이드 그림자](graphics/069.md)
- [070 SSAO](graphics/070.md)

## 09 렌더링과 후처리

- [071 렌더 타깃](graphics/071.md)
- [072 전체 화면 삼각형](graphics/072.md)
- [073 Forward Rendering](graphics/073.md)
- [074 Deferred와 G-buffer](graphics/074.md)
- [075 HDR와 톤매핑](graphics/075.md)
- [076 Bloom](graphics/076.md)
- [077 화면 공간 레이 마칭](graphics/077.md)
- [078 시간 누적](graphics/078.md)

## 10 컴퓨트

- [079 컴퓨트 파이프라인](graphics/079.md)
- [080 워크그룹](graphics/080.md)
- [081 스토리지 버퍼](graphics/081.md)
- [082 스토리지 텍스처](graphics/082.md)
- [083 공유 메모리와 배리어](graphics/083.md)
- [084 원자 연산과 리덕션](graphics/084.md)
- [085 Hi-Z 깊이 피라미드](graphics/085.md)
- [086 복셀 그리드](graphics/086.md)

## 11 GI 기초

- [087 렌더링 방정식](graphics/087.md)
- [088 광선과 평면](graphics/088.md)
- [089 반구 샘플링](graphics/089.md)
- [090 몬테카를로 적분](graphics/090.md)
- [091 1회 반사 GI](graphics/091.md)
- [092 다중 반사 GI](graphics/092.md)

## 12 PoE2 GI 분석 준비

- [093 조도 프로브](graphics/093.md)
- [094 구면 조화 함수](graphics/094.md)
- [095 반구 조화 함수](graphics/095.md)
- [096 프로브 보간](graphics/096.md)
- [097 GI 캐스케이드](graphics/097.md)
- [098 화면 공간 GI와 복셀](graphics/098.md)
- [099 SH 업스케일링](graphics/099.md)
- [100 GI 통합과 검증](graphics/100.md)
