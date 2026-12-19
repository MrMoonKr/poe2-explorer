# PoE 2 셰이더: 원본 소스, 캐시, wgpu/WGSL 재작성 계획

게임에 들어 있는 셰이더 파일의 종류와 형식, 탐색기 렌더러의 현재 제약을 정리합니다.
결론은 **원본 HLSL을 참고해 wgpu의 WGSL로 새로 작성한다**입니다. 셰이더 캐시(SPIR-V 등)는 보조 자료로만 씁니다.

- 2026-12-19 로컬 Steam 설치본 인덱스를 `ggpk-explorer export-data --ls <PREFIX>`와 `--cat <PATH>`로 조사했습니다.
- 레벨 데이터와 로딩 과정은 [AGENTS_LEVEL.md](AGENTS_LEVEL.md), 확장자 전체 목록은 [AGENTS_ASSETS.md](AGENTS_ASSETS.md)에 있습니다.
- 참고 발표: "ExileCon 2023 - Rendering Path of Exile 2" (https://www.youtube.com/watch?v=TrHHTQqmAaM). 이 문서는 영상 내용이 아니라 실제 셰이더 파일을 기준으로 썼습니다.

## 원본 셰이더 소스(`shaders/`)

컴파일되지 않은 텍스트 소스 198개입니다.

| 위치 | 개수 | 내용 |
|---|---|---|
| `shaders/*.hlsl` | 102 | 화면 전체 패스와 컴퓨트 패스. 각 파일이 진입점 하나 이상을 가짐 |
| `shaders/include/*.hlsl` | 43 | 공용 코드: SH, 프로브 보간, 화면 공간 레이마칭, 톤매핑, 복셀 그리드, 쿼터니언 등 |
| `shaders/renderer/**/*.ffx` | 28 | 머티리얼 셰이더 조각 라이브러리. fxgraph 노드가 조합함 |
| `shaders/fidelityfx/**/*.h` | 23 | AMD FidelityFX: FSR1, FSR3 업스케일러, SPD |
| `shaders/*.inc` | 2 | `commondeclarations.inc`, `samplerdeclarations.inc`: 플랫폼 매크로와 샘플러 |

### 주요 파일

| 분야 | 파일 |
|---|---|
| 전역 조명(GI) | `globalillumination.hlsl`, `globalilluminationcascade.hlsl`, `globalilluminationsh.hlsl`, `shupscale.hlsl`, include `giconfig`, `imagespaceprobes`, `probeinterpolation`, `sphericalharmonics`, `hemisphericalharmonics`, `sector4raymarching`, `vssgi`, `voxelgrid` |
| 화면 공간 | `screenspaceambientocclusion.hlsl`, `screenspaceshadows.hlsl`, `screenspacerays.hlsl`, `screenspacetracer.hlsl`, `specularocclusion.hlsl`, `bentnormals.hlsl` |
| 깊이 처리 | `depthlinearizer`, `depthminmax`, `depthawaredownsampler(2)`, `depthawareupsampler(2)`, `depthawareblur`, `gbufferdownsampler` |
| 후처리 | `postprocessuber.hlsl`(1,768줄), `postprocessoutput`, `bloomcutoff`, `bloomgather`, `brightpass`, `depthoffield`, `gaussianblur`, `smaa`, `reprojector`, include `tonemapping`, `oetf` |
| 업스케일 | `upscalefsr_*.hlsl`(FSR3), `upscalenis.hlsl`, include `nis` |
| 조명 | `tiledlightassign.hlsl`, `renderer/lighting.ffx`(1,390줄), `renderer/shadows.ffx`, 큐브맵 `cubemapconverter`, `cubemapdiffusefilter`, `cubemapggxfilter`, `cubemapmipbuilder` |
| 지형·월드 | `renderer/ground.ffx`, `renderer/grass.ffx`, `renderer/water.ffx`(3,023줄), `coastlinebuilder`, `terrainburn`, `dynamicwalkability` |
| 이펙트 | `volumetricfx.hlsl`, include `volumetricfxcommon`, `volumetricfxemit`, `renderer/particles.ffx`, `trails.ffx`, `nodes/gpuparticles.ffx`, `nodes/gputrails.ffx`, `nodes/windeffects.ffx` |
| UI·미니맵 | `minimap_*.hlsl`, `ui_*.hlsl`, `orbshader`, `imgui`, `draw2d` |
| 리그 화면 효과 | `archnemesiseffects`, `hellscapeeffects`, `heistfogeffect`, `synthesis*effect`, `atlas*effect` 등 |

### `.hlsl` 형식

- 파일 맨 앞의 `//PRECOMPILE <단계> <진입점> [매크로 값 …]` 줄이 미리 컴파일할 변형을 나열합니다. 단계는 `cs_all`(컴퓨트)과 `ps_all`(픽셀) 등입니다.

  ```
  //PRECOMPILE cs_all mainCS SELF_LIGHTING 0 USE_4X_SCALING 0
  //PRECOMPILE cs_all mainCS SELF_LIGHTING 1 USE_4X_SCALING 1
  ```
- 리소스는 엔진 매크로로 선언합니다. 정의는 `commondeclarations.inc`에 있습니다.
  - 상수 버퍼: `CBUFFER_BEGIN(name) … CBUFFER_END`
  - 텍스처: `TEXTURE2D_DECL`, `TEXTURE3D_DECL`, `TEXTURECUBE_DECL`
  - 쓰기 가능한 리소스: `RWTEXTURE2D_DECL`, `RWTEXTURE3D_DECL`, `STRUCTURED_BUFFER_DECL`
  - bindless: `TEXTURE2D_DECL_UNIFORM_BINDLESS`, `TEXTURE2D_DECL_TEXTURE_BINDLESS`
  - 샘플링: `SAMPLE_TEX2DLOD_BINDLESS`, `SAMPLE_TEX2DPROJ_BINDLESS`
- 다른 파일은 `#include "Shaders/Include/X.hlsl"`로 불러옵니다.

열어서 단계를 확인한 파일:

| 단계 | 파일 |
|---|---|
| 컴퓨트(`cs_all`) | `globalilluminationcascade`, `globalilluminationsh`, `tiledlightassign`, `volumetricfx`, `terrainburn`, `dynamicwalkability` |
| 픽셀(`ps_all`) | `globalillumination`, `screenspaceambientocclusion`, `screenspaceshadows`, `specularocclusion`, `bentnormals`, `depthoffield`, `postprocessuber`, `coastlinebuilder` |

### `.ffx` 형식

`DECLARATIONS <이름>` 블록 안에 `{{ … }}`로 HLSL 코드를 담습니다. 블록은 `include <다른 블록>` 줄로 의존을 밝힙니다.

```
DECLARATIONS depth_projection
	include global
{{
	float ReadNonlinearDepth(float2 screen_coord) { … }
}}
```

- 블록 예: `water.ffx`의 `ocean_data`, `procedural_waves`, `refraction_formulas`, `screenspace_raytracing`, `flowing_surface`, `rain_surface`. `ground.ffx`의 `ground_materials`, `user_blend`, `blend_uv_generation`. `shadows.ffx`의 `shadow_map_sampling`, `shadow_map_integration`, `shadow_map_generation`.
- 머티리얼(`.mat`)이 fxgraph를 지정하고, fxgraph 노드가 이 블록들을 엮어 최종 셰이더가 됩니다. 그래서 머티리얼 셰이더의 최종 형태는 ffx만으로는 보이지 않습니다.

## 셰이더 캐시(컴파일된 결과)

| 위치 | 개수 | 내용 |
|---|---|---|
| `cachedhlslshaders/<플랫폼>/<해시>` | 플랫폼마다 652 (agc, dx11, dx12, dx12_xs, vulkan) | `shaders/*.hlsl`의 PRECOMPILE 변형으로 보임 |
| `shadercache<플랫폼>/xx/<해시>` | vulkan 644,158 · d3d11 644,149 · d3d12 644,158 · d3d12_xs 644,158 · metal 652,426 · agc 637,045 | 머티리얼·fxgraph 조합 변형으로 보임 |

- 탐색기는 `hide_shader_cache` 설정(기본 켜짐)에 따라 GUI에서 `shadercache*` 항목 약 387만 개를 인덱스에서 뺍니다([bundles/index.rs](src/bundles/index.rs)의 `drop_shader_cache`). CLI(`export-data --ls`)는 빼지 않습니다.
- Vulkan 파일 두 개를 열어 본 결과:
  - 구조: 반사 헤더(진입점 이름, 입력 시맨틱, cbuffer와 멤버 이름) 뒤에 SPIR-V(매직 `0x07230203`)가 이어집니다.
  - SPIR-V 1.3이고, 생성기는 DXC의 SPIR-V 백엔드, `OpSource`는 HLSL 600입니다.
  - 남아 있는 것: `OpName`/`OpMemberName`(리소스, cbuffer 멤버 이름. 예: `cpass_cb` 멤버 267개, `cpost_processing_desc_cb`의 `dof_focus_distance`, `exposure`)
  - 없는 것: 지역 변수 이름, `OpLine`, 원본 소스 텍스트. 함수는 `main`/`mainPS` 하나로 모두 인라인되어 있습니다.
- 파일 이름이 해시라서 어떤 셰이더인지는 반사 헤더의 진입점과 cbuffer 이름으로만 알 수 있습니다.

### 캐시를 쓰는 곳

캐시의 SPIR-V는 다음 용도의 보조 자료로만 씁니다.

- fxgraph 머티리얼(물, 지면 블렌딩 등)의 최종 조합 형태 확인
- 매크로와 `#if` 변형이 실제로 어떻게 풀렸는지 확인
- 재작성한 셰이더의 cbuffer 레이아웃과 입력 시맨틱 검증

읽을 때는 `spirv-cross`(Vulkan SDK)나 naga-cli로 디컴파일합니다. 2026-12-19 기준 이 PC에는 둘 다 설치되어 있지 않습니다.

SPIR-V를 wgpu에 그대로 올리지 않는 이유:

- 엔진 상태(리그, 날씨, 홍수 등)가 담긴 거대한 cbuffer를 앱이 채울 수 없습니다.
- bindless 디스크립터를 naga/wgpu가 지원하지 않을 수 있습니다.
- 게임의 컴파일된 코드를 앱에서 실행하거나 배포하는 문제가 생깁니다.

## 저작권

- `shaders/`의 hlsl과 ffx는 GGG의 저작물입니다. 저장소에 복사하지 말고, 알고리즘과 패스 구성을 참고해 새로 작성합니다.
- `shaders/fidelityfx/`는 AMD FidelityFX(MIT)입니다. 필요하면 AMD 공식 배포본을 씁니다.

## 현재 렌더러

- GPU 렌더러는 [src/ui/mesh_preview/gpu.rs](src/ui/mesh_preview/gpu.rs) 하나(1,526줄)이고, egui_glow 위의 OpenGL을 씁니다.
  - 셰이더 헤더는 `#version 330 core`, 웹(embedded)은 `#version 300 es`입니다.
  - `gl.*` 호출 약 290개, GLSL 셰이더 12개(약 470줄): `MESH_VERTEX`/`FRAGMENT`, `SHADOW_*`, `GROUND_*`, `EFFECT_*`, `SCREEN_VERTEX`, `BACKDROP_FRAGMENT`, `COPY_FRAGMENT`
  - 포워드 렌더링, MSAA와 resolve, 깊이 텍스처, 2048² 그림자 맵, 머티리얼(colour/surface/glow), 파티클 인스턴싱
- 메시 미리보기는 `gpu::draw` 하나로만 GPU를 부릅니다. GPU를 쓸 수 없으면 `gpu::problem` 검사 후 소프트웨어 렌더러로 그립니다([mesh_preview.rs](src/ui/mesh_preview.rs)).
- eframe/egui는 0.29입니다. `NativeOptions`는 [src/ui/mod.rs](src/ui/mod.rs)의 `run()`에 있고, renderer를 지정하지 않아 기본값인 glow를 씁니다.
- OpenGL 3.3에는 컴퓨트 셰이더, 쓰기 가능한 텍스처(image store), 스토리지 버퍼가 없습니다. 그래서 위 표의 컴퓨트 패스는 지금 구조로는 원본처럼 옮길 수 없습니다.

## wgpu 이전 계획

### 단계와 예상 기간

기간은 사람 개발자 기준입니다. 2026-12-19에 추정했습니다.

| 단계 | 내용 | 기간 |
|---|---|---|
| 1. 백엔드 전환 | `eframe`에 `wgpu` feature를 켜고 `NativeOptions.renderer = Renderer::Wgpu`로 바꿈. 폰트, 이미지, 썸네일, 창 장식 회귀 확인 | 0.5~1일 |
| 2. 기존 셰이더 이식 | GLSL 12개를 WGSL로 | 1~2일 |
| 3. 렌더러 이식 | `egui_wgpu::CallbackTrait`(prepare/paint)와 `callback_resources`, 메시·머티리얼 LRU(`KEEP_MESHES` 8, `KEEP_MATERIALS` 128), MSAA·resolve·깊이, 비교 샘플러 그림자 맵, 인스턴싱 | 3~5일 |
| 4. 화면 비교 | 모델, 스킨 메시, 이펙트, 하이드아웃을 기존 화면과 비교 | 1~2일 |

합계 약 1.5~2주입니다. 이전하는 동안에는 기존 glow 렌더러를 남겨 두고, 설정으로 둘 중 하나를 고르게 합니다.

### 주의할 점

- glow는 이펙트의 블렌드 모드를 그릴 때마다 바꿉니다. wgpu는 블렌드 상태마다 파이프라인을 따로 만들어 캐시해야 하므로, `effects::look`의 `Blend` 조합에 맞춰야 합니다.
- Windows의 wgpu는 DX12나 Vulkan을 우선 씁니다. 지원하지 않는 GPU는 wgpu의 GL 폴백, 그것도 안 되면 소프트웨어 렌더러로 그립니다.
- eframe 버전 업그레이드는 이전이 끝난 뒤 따로 합니다.
- wgpu가 들어가면 빌드 시간과 바이너리 크기가 늘어납니다.

## HLSL → WGSL 재작성

### 방법

1. **입력부터 정리**: `CBUFFER_BEGIN` 블록은 WGSL `struct` + `var<uniform>`으로 씁니다. 정렬 규칙이 다르므로 `float3` 뒤의 패딩을 확인합니다.
2. **매크로를 손으로 풀기**: `commondeclarations.inc`의 정의를 보고 리소스를 WGSL로 옮깁니다.
   - bindless 텍스처는 일반 바인딩으로 바꿉니다.
   - `RWTEXTURE2D/3D`는 `texture_storage_2d/3d`로 바꿉니다.
   - `STRUCTURED_BUFFER`는 `var<storage>`로 바꿉니다.
3. **변형 처리**: `//PRECOMPILE`의 매크로 조합은 WGSL `override` 상수나 Rust 쪽 문자열 조립으로 처리합니다.
4. **include 처리**: 공용 함수를 WGSL 모듈 문자열로 만들어 앞에 붙입니다. WGSL에는 include가 없습니다.
5. **좌표 규약**: 행렬 곱 순서(HLSL `mul(v, M)`와 WGSL `M * v`), 클립 공간 깊이 0~1, 텍스처 y축 방향을 확인합니다.
6. **검증**: 같은 입력에서 기존 화면이나 셰이더 캐시의 반사 정보(cbuffer 레이아웃, 시맨틱)와 비교합니다.

### 우선순위

| 순서 | 기법 | 원본 | 필요한 입력 |
|---|---|---|---|
| 1 | 지면 머티리얼 블렌딩 | `renderer/ground.ffx` | `.mtd`, `.gt`, `.tgm` 지면 메시 |
| 1 | 환경 조명·톤매핑 | include `tonemapping`, `lighting.ffx`, `cubemap*filter` | `.env`(JSON), 환경 큐브맵 |
| 2 | SSAO, 화면 공간 그림자, 스페큘러 오클루전 | 같은 이름의 hlsl | 깊이(이미 있음), 노멀 버퍼 |
| 2 | 그림자 필터링 | `renderer/shadows.ffx` | 그림자 맵(이미 있음) |
| 3 | 물 | `renderer/water.ffx` | 씬 색상·깊이 복사본, 물 메시 |
| 3 | DoF, 블룸, SMAA | 같은 이름의 hlsl | 씬 색상·깊이 |
| 4 | 캐스케이드 GI | `globalilluminationcascade`, `globalilluminationsh`, `globalillumination`과 include 10여 개 | G-buffer, 직접광 버퍼, 깊이 min/max, 3D 텍스처, 컴퓨트 |
| 4 | 볼류메트릭 FX, 타일 라이트, 지형 불탐 | `volumetricfx`, `tiledlightassign`, `terrainburn` | 컴퓨트, 스토리지 버퍼, 라이트 목록 |

- 1~3순위는 대부분 프래그먼트 패스라서, wgpu 이전 전에도 일부를 GLSL로 먼저 시험할 수 있습니다.
- 4순위는 컴퓨트가 필요하므로 wgpu 이전 뒤에 합니다. G-buffer와 직접광 패스가 먼저 있어야 해서 1~3주를 따로 봅니다.

## 도구

```
# shaders/ 아래 원본 목록
ggpk-explorer export-data --ls shaders/

# 원본 하나 보기
ggpk-explorer export-data --cat shaders/globalilluminationcascade.hlsl

# 셰이더 캐시 목록(CLI는 shadercache를 빼지 않음)
ggpk-explorer export-data --ls cachedhlslshaders/vulkan
ggpk-explorer export-data --ls shadercachevulkan/00
```

- 서브커맨드는 `export-data`입니다. 서브커맨드가 없거나 모르는 이름이면 GUI가 뜹니다.
- `--cat` 출력 앞에는 인덱스 로딩 로그가 붙습니다. `Index loaded:` 줄 다음부터가 파일 내용입니다.
- 앞으로 만들 만한 것: 셰이더 캐시 반사 헤더를 읽어 진입점과 cbuffer 멤버 이름으로 검색하는 뷰어. 해시 파일명으로는 셰이더를 찾을 수 없기 때문입니다.
