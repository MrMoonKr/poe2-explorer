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

창과 3D 미리보기는 모두 wgpu로 그립니다(eframe/egui 0.38, `Renderer::Wgpu`). OpenGL 경로는 2026-12-19에 지웠습니다.

- Windows에서는 DX12나 Vulkan을 씁니다. 둘 다 안 되는 장치는 wgpu 자체의 GL 백엔드로 그립니다. 의존성 트리의 `glow`는 이 백엔드(wgpu-hal) 때문에 남아 있습니다.
- 메시 미리보기는 `gpu::draw`와 `gpu::problem`으로만 GPU를 부르고, 둘 다 [wgpu_view.rs](src/ui/mesh_preview/wgpu_view.rs)로 넘깁니다. GPU로 그릴 수 없으면 소프트웨어 렌더러로 그립니다([mesh_preview.rs](src/ui/mesh_preview.rs)).
- [gpu.rs](src/ui/mesh_preview/gpu.rs)는 렌더러와 무관한 장면 기술입니다: `gpu::scene()`이 `View`(미리보기가 빌려 준 메시, 카메라, 조명, 머티리얼)에서 `Scene`(지오메트리, 포즈별 정점, 그리기 목록, 행렬, 바닥, 이펙트)을 만듭니다.

| 파일 | 내용 |
|---|---|
| [src/render/mod.rs](src/render/mod.rs) | egui와 무관한 공용 부분: 셰이더 모듈 생성, 오류 스코프(`checked`), 파이프라인 도우미, 클립 깊이 -1~1→0~1 변환(`depth_zero_to_one`), 4×4 역행렬(`invert`), 장치 한계(`device_limits`) |
| [src/render/shader.rs](src/render/shader.rs) | WGSL 조립기. `#include "이름"`(한 셰이더에 한 번만), `#define`, `#ifdef`/`#ifndef`/`#else`/`#endif` |
| [src/render/shaders/](src/render/shaders/) | WGSL 라이브러리: `colour`, `screen`, `frame`, `material`, `lighting`, `shadow_lookup`과 패스 `mesh`(와이어프레임 `vs_wire`/`fs_wire` 포함), `shadow`, `backdrop`, `ground`, `present`, `effect`(`MODEL`, `MULTISAMPLED`, `FLOWN` 변형), `particle_sim`, `particle_sort`, `decal`(`MULTIPLY`, `MULTISAMPLED` 변형), `occlusion`(`MULTISAMPLED` 변형), `bloom` |
| [src/render/targets.rs](src/render/targets.rs) | 장면 타깃: MSAA 색(Rgba16Float, 선형)과 깊이(Depth32Float, 읽기 가능), 1샘플 resolve 색, 아지랑이용 사본(`copy_behind`) |
| [src/ui/mesh_preview/gpu.rs](src/ui/mesh_preview/gpu.rs) | 장면 기술(`View` → `Scene`), 카메라·그림자 행렬 |
| [src/ui/mesh_preview/wgpu_view.rs](src/ui/mesh_preview/wgpu_view.rs) | 미리보기: egui_wgpu `CallbackTrait`, 캐시, 패스 |

- 한 장면은 egui의 `prepare` 단계에서 자체 인코더 명령으로 모두 그립니다: 그림자 맵, 그다음 배경, 모델, 와이어프레임, 바닥을 장면 타깃에. 이어서 데칼 패스, 앰비언트 오클루전(지역이 있을 때), 이펙트 패스(깊이는 읽기 전용으로 테스트하면서 소프트 파티클용으로 샘플), 아지랑이(`Bend`)가 있으면 그림을 `behind`로 복사한 뒤 마지막 패스. 이펙트 뒤에 지역이 있으면 블룸 체인을 만듭니다. `paint` 단계는 완성된 그림을 egui 프레임에 복사만 합니다(`present`: 블룸 모으기, 노출, 톤 곡선, 화면용 감마 인코딩). 이후 패스(G-buffer, 화면 공간 효과, 후처리, 컴퓨트)는 이 두 단계 사이에 넣습니다.
- 장면 버퍼는 선형 빛(Rgba16Float)이고 1을 넘을 수 있습니다. 톤 곡선(`tonemap`: 0.9까지 그대로, 그 위는 1을 향해 눌림)은 `present`에서 한 번만 겁니다. 게임은 노출을 곱하고 지역의 3D 색 보정 표로 그리는데(`postprocessuber.hlsl`의 `ApplyToneMapping`, `ApplyColorGrading`), 미리보기에는 그 표가 없어서 이 곡선이 대신합니다.
- 화면 인코딩은 게임의 `OETF_REC709`(sRGB 구간 곡선)이고, 배경·바닥·와이어 색의 선형 변환(`to_linear`)도 그 역함수입니다. sRGB 타깃이 쓰는 곡선과 같습니다.
- 한 프레임의 미리보기 여러 개는 모두 prepare된 뒤에 paint되므로, 그림마다 슬롯(타깃, 유니폼 버퍼, 바인드 그룹)을 따로 둡니다. 메시(512개)와 머티리얼(128개) 캐시는 공유합니다.
- 머티리얼 텍스처는 바인드 그룹 하나에 묶고(bindless 없음), 없는 텍스처는 1×1 흰색으로 채웁니다. 그리기마다 설정은 동적 오프셋 유니폼(256바이트 간격)입니다.
- 이펙트는 카드/모델 × 블렌드(알파, 가산, premultiplied) 6개 파이프라인입니다. 그리기마다 설정(`EffectUniform`, 1280바이트, 컴파일 때 간격을 넘지 않는지 확인)은 1280바이트 간격 동적 오프셋으로 한 버퍼에 담고, 레이어 텍스처는 그리기마다 바인드 그룹을 만듭니다. 색은 선형으로 내보내고 그림의 알파는 건드리지 않습니다. `effects::look`에 `Blend`가 늘면 `blend_mode`와 `Pipelines::effects`도 늘려야 합니다.
- 와이어프레임은 `POLYGON_MODE_LINE`(모든 장치에 있지 않음) 대신 삼각형마다 변 세 개를 담은 선 인덱스 버퍼(`edges`)로 그립니다. 선 토폴로지에는 depth bias가 안 되므로 `vs_wire`가 clip z를 조금 당깁니다.
- 모델 조명(1단계, 2026-12-19)은 게임의 `lighting.ffx`를 따릅니다([lighting.wgsl](src/render/shaders/lighting.wgsl)).
  - 직접광: Lambert 확산과 GGX 스페큘러(`GGXSpecular`: Smith 기하 항, 게임의 Fresnel 근사 `exp2((-5.55473v-6.98316)v)`, 거칠기 = 1-gloss, α = max(거칠기², 0.002)). 게임처럼 빛에 1/π가 없습니다.
  - 환경광: 게임은 지역의 확산·스페큘러 큐브와 `environment_ggx_sampler` 표를 씁니다. 미리보기는 하늘·땅 두 색 반구(`sky_light`)와 그 표의 해석적 근사(`environment_brdf`)로 대신하고, 둘 다 AO(`indirect_color.a`에 해당)로 줄입니다.
  - 빛: 키 라이트(그림자), 필 라이트, 반구 환경광. 지역의 `.env` 빛은 아직 읽지 않습니다.
- 머티리얼은 게임 기본 그래프가 맵을 읽는 대로 읽습니다([material_viewer.rs](src/ui/material_viewer.rs)의 `shading`).
  - `DielectricSpecGloss`(`AlbedoTransparency_TEX`, `NormalGlossAO_TEX`): 노멀 RG, AO B, gloss A. `UseRoughness`면 A가 거칠기, `Normal_G_Flip`이면 G 반전, `Normal Intensity`로 노멀 세기. 스페큘러 색 0.04.
  - `PBRDielectric`(`AlbedoTransparency`, `NormalOcclusionGloss`), `PBRMetallicOpaque`(`AlbedoMetallic`): `Gloss | Roughness Toggle`. 금속 그래프는 색 텍스처의 알파가 금속도라서 알베도 = rgb×(1-금속도), 스페큘러 = lerp(0.04, rgb, 금속도).
  - `base_normalspec_texture`(예전 포장)는 게임의 Phong 계열이라 근사합니다: gloss 0.35, 스페큘러 = R×0.3.
  - 아직 없는 것: `PBRMetallicOpacity`, 디테일 맵, 이방성(`AnisotropicSpecGloss`), 서브서피스, 벤트 노멀.
- 스킨 메시(2단계, 2026-12-19)는 카드가 움직입니다([skin.wgsl](src/render/shaders/skin.wgsl)).
  - 바인드 포즈 정점(`MOVING`)과 정점마다 뼈 4개·가중치(`SKIN_STRIDE` 12바이트: `u16`×4, `u8`×4)는 메시를 처음 보낼 때 한 번만 보냅니다(포즈 번호 `gpu::BIND_POSE`). 포즈마다 보내는 것은 뼈 행렬(`Skeleton::skinning`, 뼈당 64바이트, 그림 슬롯마다 스토리지 버퍼, 그룹 3)뿐입니다.
  - 정점 셰이더가 가중치를 합으로 나눠 행렬을 섞고, 위치·노멀·탄젠트를 옮깁니다. `MeshData::posed`와 같은 계산입니다(가중치가 없거나 뼈 번호가 넘치면 0번 뼈).
  - 메시, 와이어프레임, 그림자 파이프라인에 `SKINNED` 변형이 있습니다(`ModelPipelines`). 정점 셰이더에서 스토리지 버퍼를 못 읽는 장치(`DownlevelFlags::VERTEX_STORAGE` 없음)에서는 예전처럼 CPU가 포즈마다 정점을 계산해 보냅니다.
  - CPU 쪽 포즈 정점(`mesh_preview::Pose::vertices`)은 필요할 때만 계산합니다: 더블클릭 선택, 소프트웨어 그림, 첫 프레임의 화면 맞춤.
  - 게임도 뼈 행렬을 한 버퍼(`animation_matrices`)에 두고 오브젝트마다 오프셋(`animation_matrices_indices`)으로 읽습니다(`skinning.ffx`). 움직이는 두대드를 여러 개 그릴 때 이 방식으로 합칠 수 있습니다. 뼈별 UV·알파 팔레트(`ReadUVAlphaVector`)는 아직 없습니다.
- 두대드(3단계, 2026-12-19)는 인스턴싱으로 그립니다.
  - 장면(`gpu::Scene`)은 배치(`gpu::Batch`)의 목록입니다. 0번은 미리보기의 모델이고 단위 행렬 하나로 그립니다. 나머지는 `View::extras`로 받은 정지 모델이고 놓인 자리마다 행렬이 하나씩 있습니다.
  - 모든 모델 파이프라인은 세 번째 정점 버퍼로 사본마다 행렬 하나를 받습니다(`COPY_STRIDE` 64바이트, 위치 6~9, 인스턴스마다 한 번). 스킨 메시의 뼈·가중치는 네 번째 버퍼로 옮겼습니다. 행렬은 다른 행렬과 같이 행이 점에 곱해지는 꼴이고, 위치·노멀·탄젠트를 스키닝 뒤에 옮깁니다. 크기가 고르지 않으면 노멀이 틀어지지만 `.arm`의 두대드는 크기가 하나뿐입니다.
  - 그림마다 모든 배치의 사본 행렬을 한 버퍼에 이어 쓰고, 배치마다 그 구간을 정점 버퍼로 묶어 `draw_indexed(.., 0..사본 수)`로 그립니다. 그림자·메시·와이어프레임 패스가 모두 같은 방식입니다.
  - 카드의 메시 캐시는 시리얼별 `HashMap`이고 `KEEP_MESHES`(512)를 넘으면 가장 오래 안 쓴 것부터 버리되, 이번 그림이 쓰는 것은 남깁니다.
  - 소프트웨어 그림과 더블클릭 선택은 두대드를 보지 않습니다.
  - 은신처 쪽(`Hideout::place_doodads`): `.arm` 두대드의 `.ao`를 종류마다 한 번 읽습니다(`AnimatedObject::load_carrying`). 스킨 메시는 바인드 포즈로 굳힙니다(`MeshData::frozen`). 자리는 `float_pairs`의 첫 쌍이 있으면 그 값, 없으면 서브타일 가운데(`(x + 0.5) × 250 / 23`). 높이는 그 자리 바로 위아래에 있는 지면 삼각형 중 가장 높은 것(가장 작은 z)입니다. 회전은 `trig1..4` 사원수(x, y, z, w), 없으면 `radians1`만큼 위 축 둘레로. `scale`을 곱합니다.
  - 실제 데이터(93개 은신처)에서 두대드 4,838개를 놓습니다. 지면 밖에 놓이는 것(바다 조각, 조각 타일이 빠진 방)은 높이 0으로 두고 "Left out"에 수를 적습니다. 읽지 못하는 `.ao`(모델이 없는 표식 등)도 종류 수를 적습니다.
  - 모르는 것: `floats`(예: 바다 조각의 690)의 뜻. 높이 오프셋일 수 있으나 쓰지 않습니다. 은신처 장식(`.hideout`의 JSON, 해시로 된 dat 키)은 아직 놓지 않습니다.
- 이펙트(4단계, 2026-12-19)는 게임의 이펙트 머티리얼처럼 조명을 받습니다.
  - 실제 이펙트 머티리얼 167,437개(`effects`가 들어간 경로의 `.mat`)를 읽어 쓰인 그래프 모듈을 셌습니다(`cargo test --release effect_materials_real_data -- --ignored --nocapture`). 이 조사는 렌더 머티리얼로 읽은 것이라 이미터·중력·바람 같은 모듈이 빠진 것으로 나오지만, 그것들은 업데이트 머티리얼에 있고 `effects::spec::update`가 읽습니다. 그리기 쪽은 `channeltochannel` 11,320, `uv_ctrls` 9,467, `fx_ring_ctrls` 8,114, `lifetimedata_tochannel` 7,944, `utility_muddletexture` 4,624 순입니다.
  - 조명: 조명을 끄는 모듈(`DisableLighting`, 그래프의 `"lighting_disabled": true`)이 없는 머티리얼은 게임에서 장면의 빛을 받습니다. 실제 데이터에서 98,267개(59%)입니다. 전에는 모두 빛 없이 알베도를 그대로 그렸습니다. 지금은 알베도에 키 라이트(그림자 맵 포함), 필 라이트, 하늘 빛을 Lambert로 곱하고 발광(glow)은 그 뒤에 더합니다(`scene_light.wgsl`의 `diffuse_light`, 데칼과 같이 씀). 노멀은 모델 파티클은 모델의 것, 카드는 화면 미분으로 얻은 면 노멀을 카메라 쪽으로 돌린 것입니다. 연기 같은 머티리얼은 `TWEAK_Gloss`·`TWEAK_SpecColour`를 0으로 두어 스페큘러가 없으므로 확산광만 씁니다. 미리보기의 빛 상수는 메시와 같이 `scene_light.wgsl`에 있습니다.
  - `DarkenTex`(Texturing 단계, 램프 전)와 `DarkenTex_PreLight`(조명 직전, 램프 뒤)는 알베도에 `scale`을 곱합니다. 13,261개가 씁니다. 연기는 0.01처럼 아주 어둡게 두고 빛으로 밝힙니다.
  - `PerParticle_AlbedoMulti`: 입자마다 시드를 게임의 SmoothStep(중심, 가파름)에 넣어 최소~최대 사이 값을 알베도에 곱합니다.
  - `Scroll_UVs`(시간 기준): 모든 텍스처 레이어가 읽기 전에 좌표를 옮기므로 레이어마다 자기 타일링을 곱해 스크롤에 더합니다. 정점 알파 기준(`Scroll Over:` 켜짐)은 건너뜁니다.
  - sRGB 레이어 텍스처는 `pow 2.2` 대신 `to_linear`(게임의 OETF 역함수)로 풉니다. 이펙트마다 걸던 밝기 어깨(0.7 위를 누르던 것)를 없앴고, 선형 빛을 그대로 내보내 `present`의 톤 곡선 한 번만 받습니다.
  - 그림자 맵은 그릴 모델이 없어도 조명이 켜져 있으면 지웁니다. 이펙트도 읽기 때문입니다.
  - 아직 없는 것: `FXLit_Init`(SpecGlossPbr 조명 모델, 알베도·발광 덮어쓰기, 서브서피스 투과), `DarkenTex_ByAlpha`, `UV_Ctrls`, `FX_Ring_Ctrls`, `ChannelToChannel`의 나머지 변형, `LifetimeData_ToChannel`, 디졸브·왜곡의 나머지, 트레일 전용 모듈.
- 파티클(5단계, 2026-12-19)은 그래픽 카드가 날리고, 정렬하고, 카드로 만듭니다.
  - CPU(`effects::sim::frame`)는 지금처럼 언제 어떤 입자가 태어나는지, 크기·색·알파·회전 같은 수명 곡선을 계산합니다. 입자마다 태어난 자리(`start`), 발사 속도(`launch`), 나이, 이미터 번호도 남깁니다. `sim::particles`가 이것을 입자당 20 float(`PARTICLE`)로, 이미터의 움직임을 12 float(`PHYSICS`: 가속과 저항, 바람과 난류, 지면 튕김)로 보냅니다.
  - 컴퓨트 `particle_sim.wgsl`의 `simulate`가 입자마다 태어난 때부터 지금까지 1/60초 간격(최대 1,200걸음)으로 다시 적분합니다. 매 프레임 처음부터 같은 걸음으로 적분하므로 멈추거나 되감아도 같은 그림이 나옵니다. 걸음 안에서는 일정한 힘에 대한 정확한 해(가속에 밀리고 저항으로 바람 쪽으로 끌림)를 써서 CPU의 `flight`와 같은 결과를 냅니다. 그 위에 CPU 닫힌 식으로는 안 되던 것을 더합니다:
    - 난류: 사인 장의 컬(curl noise)로 발산 없이 도는 바람. 저항이 있으면 바람에 더하고, 없으면 그 속도의 10%로 입자를 실어 나릅니다(근사).
    - 지면 튕김(`bouncegroundbox`·`bouncegroundsphere`): z > 0(지면 아래, 위가 -z)로 가면 지면에 놓고 수직 속도를 0.35배로 뒤집고 수평 속도를 0.7배로 줄입니다. 반발 계수는 게임 값을 아직 모릅니다.
  - `particle_sort.wgsl`: 비토닉 정렬로 (런 번호, 카메라에서 먼 순)으로 그리기 순서(`order`)를 만듭니다. 2의 거듭제곱으로 채운 길이에서 단계마다 디스패치 하나씩(설정은 256바이트 간격 동적 오프셋), 한 컴퓨트 패스 안에서 돌립니다. 런마다 입자가 붙어 있으므로 한 버퍼를 한 번 정렬하면 런마다 정렬됩니다.
  - `effect.wgsl`의 `FLOWN` 변형이 정점 번호로 정렬된 입자를 읽어 카드 모서리 여섯 개를 만듭니다(카메라를 향함, 지면에 누움, 움직임 방향으로 늘어남). 그룹 2에 이펙트 설정과 입자·비행·순서 스토리지 버퍼를 함께 둡니다(바인드 그룹이 4개까지라서).
  - 컴퓨트나 정점 셰이더의 스토리지 버퍼가 없는 장치(`DownlevelFlags::COMPUTE_SHADERS`, `VERTEX_STORAGE`)에서는 예전처럼 CPU가 카드 정점을 만들고 정렬합니다(`gpu::flies`).
  - 아직 CPU 경로: 모델 파티클과 트레일(리본)은 CPU 닫힌 식 위치를 씁니다. 움직임 방향 카드의 늘어남 길이도 CPU 속도로 정합니다.
  - 상태를 가진 GPU 파티클(2026-12-20, [effects/pool.rs](src/ui/effects/pool.rs), [particle_pool.wgsl](src/render/shaders/particle_pool.wgsl)): 그려지는 모양이 있는 이미터의 입자는 모두 그래픽 카드가 맡습니다. 트레일만 CPU에 남습니다.
    - CPU `Pool`은 이번 프레임에 새로 태어난 입자만 계산합니다(`sim::births_between`, `sim::born`: 예전과 같은 주사위 순서). 칸마다 28 float 기록(태어난 자리와 때, 발사 속도, 수명, 크기·회전·색의 주사위, 표 번호, 플립북, 런, 세대)을 쓰고, 죽은 칸은 빈 칸 목록으로 돌려씁니다. 바뀐 칸만 이어진 구간으로 올립니다.
    - 수명 곡선은 `Curve::varied(t, luck) = at(t) + variance·luck`로 나뉘므로 (이미터, 모양)마다 64표본 표(행당 12 float: 크기, 늘어남, 색, 페이드)로 굽고, 셰이더가 선형 보간으로 읽습니다.
    - 컴퓨트 `advance`: 상태의 세대가 기록과 다르면 태어난 자리에서 다시 시작하고, 상태의 시각부터 지금까지 [particle_flight.wgsl](src/render/shaders/particle_flight.wgsl)의 `fly`(태어난 때부터 적분하는 `particle_sim`과 같은 함수)로 날립니다. 표를 읽어 `Particle`과 `Flight`를 써서 기존 정렬과 `FLOWN` 카드를 그대로 씁니다. 빈 칸은 런 1e9로 맨 뒤에 정렬됩니다.
    - 뼈에 묶인 이미터(`locked`, 2026-12-20): 입자가 지금 뼈를 따라 움직이므로, 태어날 때는 주사위 값만 기록에 남깁니다(`sim::Recipe`: 뼈를 따라간 비율, 바깥 방향과 반지름, 첫 뼈 좌표의 오프셋과 속도, 원뿔 안 흔들림의 코사인과 각). `sim::born`은 이제 `rolled`(주사위, 예전 순서 그대로)와 `placed`(포즈) 두 단계라 CPU와 GPU가 같은 식을 씁니다. 매 프레임 `Frame::holds`로 이미터마다 첫 뼈의 회전 행 셋과 앵커 점들을 보내고, `advance`가 그 위에 입자를 놓은 뒤(`placed`) 태어난 때부터 날립니다.
    - 모델 파티클(2026-12-20): 기록에 모델의 회전 행 셋(`tumble`)과 카드 크기를 두고, 런을 (모양, 블렌드, 칸, 모델)로 나눕니다. 정렬 뒤 컴퓨트 `lay`가 그리기 순서대로 입자마다 `sim::INSTANCE` 19 float 인스턴스(색, 페이드·시드·칸, 가운데, 축 셋: 면 방향 × 회전 × 크기)를 `STORAGE | VERTEX` 버퍼에 쓰고, 기존 `MODEL` 파이프라인이 그 버퍼를 인스턴스로 그립니다. 정점 상한(`sim::MAX_MODEL_VERTICES`)은 CPU와 같습니다.
    - 확인: `kept_particles_on_their_bones_and_as_models_land_where_the_processor_puts_them`(돌아간 뼈 위 선 모양 카드, 뼈에 묶인 모델과 떠나는 모델: 프로세서 그림과 다른 픽셀 0개).
    - 첫 프레임, 클립이 바뀔 때, 시간이 뒤로 가거나 0.25초 넘게 건너뛸 때는 처음부터 다시 만듭니다. 다시 만들 때도 탄생을 0.25초씩 나눠 물어서, 프레임마다 이어 온 풀과 같은 입자를 가집니다.
    - 확인: `kept_particles_flown_on_frame_by_frame_land_where_they_would_from_birth`(프레임마다 이어서 날린 그림 = 새로 만든 풀 = 태어난 때부터 날린 그림, 다른 픽셀 0개).
    - 벤치(`kept`/`processor`, CPU `simulate`): Dredgefiend `death_bwd_01` 3.34 → 0.05 ms(대부분 모델 파티클), CrazedCannibalPicts `teleport_01` 1.14 → 0.07 ms(모두 뼈에 묶인 이미터), Atziri `fire_spear_01` 0.138 → 0.045 ms, Owl `tornado_start_01` 0.354 → 0.038 ms. GPU 비행·정렬·인스턴스는 Dredgefiend에서 0.34 ms.
    - CrazedCannibalPicts는 풀에서 입자가 더 많습니다(약 5,900개, 프로세서는 3,500개). 초당 1,583개에 수명 1–3초인 이미터라 동시에 4,000개가 넘게 살아 있는데, `sim::frame`은 이미터 하나의 탄생을 `MAX_BIRTHS`(3,000)에서 자르고 그때 가장 새로 태어난 것부터 버립니다. 풀은 프레임마다 조금씩 물으므로 자르지 않습니다.
  - 큰 카드는 절반 크기로 그립니다(2026-12-20, `effect.wgsl`의 `LOW_RES` 변형, [effect_composite.wgsl](src/render/shaders/effect_composite.wgsl)).
    - 채우기 측정: 벤치가 이제 실제 텍스처를 읽고(`BENCH_TEXTURES=0`이면 흰색), 프로세서 카드로 모양마다 화면을 몇 번 덮는지 셉니다. Owl `tornado_start_01`은 `SIM_wispy_01` 연기 한 모양이 141장으로 화면을 37번 덮습니다. 렌더 머티리얼의 `LEGACY/Graphs/28_09_2024/Scale.fxgraph`가 입자 크기에 26.56을 곱하는 게임 데이터 그대로라 카드 반폭이 약 4 m입니다. 조명은 이펙트 그리기의 약 25%라, 비용은 채우기와 블렌딩입니다.
    - 풀의 런마다 카드가 닿을 수 있는 최대 반폭(`pool::Run::reach`: 이미터 크기 × 수명 크기 × 모양의 크기 곡선 최대 × 늘어남)을 두고, 카메라가 보는 곳까지의 거리에서 40픽셀을 넘으면(`LOW_RES_PIXELS`) 그 런을 절반 크기로 그립니다. 모델과 아지랑이는 제외합니다.
    - 절반 크기 그림(`SceneTargets::low`, RGBA16F)을 (0, 0, 0, 1)로 지우고, 색은 평소 블렌드로 모으며 알파에는 뒤가 얼마나 보이는지(투과율)를 둡니다. 알파·프리멀티 블렌드는 `(1 − α)`를 곱하고 덧셈 블렌드는 그대로 둡니다. 깊이 첨부가 없으므로 픽셀마다 전체 그림 깊이(`full_pixel`: 좌표 × 2)와 비교해 뒤면 버립니다. 부드러운 입자도 같은 좌표로 읽습니다.
    - 나머지 이펙트를 그린 뒤 같은 패스 끝에서 전체 화면 삼각형이 `색 + 그림 × 투과율`로 얹습니다(색 One, SrcAlpha; 그림의 알파는 그대로). 깊이를 아는 업스케일(2026-12-20): 절반 크기 픽셀은 2×2 중 (2x + 1, 2y + 1) 픽셀의 깊이로 시험했으므로, 전체 픽셀마다 둘레 절반 크기 픽셀 넷의 그 깊이를 자기 깊이와 비교합니다. 넷 모두 거리 차이가 5% 안이면 쌍선형으로 섞고, 아니면 깊이가 가장 가까운 하나만 씁니다(nearest-depth). 깊이 경계 장면에서 24단계 넘게 다른 픽셀이 149개에서 46개로 줄고, 비용은 0.02–0.04 ms입니다. 그래서 절반 크기 카드는 같은 패스의 다른 이펙트보다 위에 놓입니다. 아지랑이는 그 뒤입니다.
    - 확인: `big_kept_cards_at_half_size_look_as_they_do_at_full_size_and_hide_behind_the_scene`: 사각형 앞뒤의 부드러운 반투명 카드(24단계 넘게 다른 픽셀 10,087개 중 0개)와 사각형 바로 뒤의 밝고 불투명한 카드(9,037개 중 46개).
    - 벤치(`kept`/`full`, 1280x720, 텍스처 포함): Owl 4.25 → 1.58 ms(절반 크기 0.97 + 나머지 0.60), CrazedCannibalPicts 2.02 → 0.66 ms, Dredgefiend 1.36 → 1.20 ms.
  - 아직 없는 것: 트레일의 GPU 경로, 장면 충돌(`collision`, `cullbyscenecolliders`), 전역 바람장(`windeffects.ffx`), 입자끼리의 정렬을 넘은 OIT.
  - 화면 타이밍(2026-12-20): 미리보기 도구 줄의 `Timings`를 켜면 그림 왼쪽 위에 프레임 시간, 카드의 단계별 시간(`mark!`과 같은 이름), 프로세서의 단계별 시간(`effects simulate`, `effect cards`, `scene`, `encode and upload`)을 최근 프레임 평균(한 프레임 가중 0.1)으로 보입니다. 창의 장치는 어댑터에 있으면 `TIMESTAMP_QUERY`와 `TIMESTAMP_QUERY_INSIDE_ENCODERS`를 요청합니다(`render::device_features`). `Profiler`는 읽기 버퍼 넷을 돌려 씁니다: 그림 끝에 타임스탬프를 복사하고, 그 패스가 카드로 간 다음 그림에서 `map_async`를 걸고 `PollType::Poll`로 기다리지 않고 받습니다. 켜져 있을 때만 타임스탬프를 씁니다. 확인: `the_window_reads_timings_a_few_pictures_late_without_waiting`(세 번째 그림에서 첫 값).
  - 측정(2026-12-20): `cargo test --release effects_gpu_bench -- --ignored --nocapture`가 실제 몬스터 이펙트를 헤드리스로 1280x720에 120프레임 그리고, 단계마다 CPU 시간과 GPU 타임스탬프(`Profiler`, `TIMESTAMP_QUERY_INSIDE_ENCODERS`)를 냅니다. `BENCH_OBJECTS="경로@클립;…"`로 대상을, `BENCH_SCAN=n`으로 n번째 몬스터마다 입자가 가장 많은 클립을 찾습니다. 텍스처는 읽지 않습니다(흰색), 그래서 채우기 비용은 실제보다 낮게 나옵니다.
    - RTX 3060(Vulkan) 결과:

      | 대상 | 입자 | CPU `sim::frame` | GPU 비행+정렬 | GPU 이펙트 그리기 |
      |---|---|---|---|---|
      | Dredgefiend `death_bwd_01` | 약 15,000(모델 파티클 1,388개, 삼각형 100만 개) | 3.1 ms | 0.15 ms | 1.4 ms |
      | CrazedCannibalPicts female `teleport_01` | 약 3,500(카드) | 0.9 ms | 0.18 ms | 1.0 ms |
      | ChaosGodOwlBossMinion `tornado_start_01` | 약 1,200, 아지랑이 5개 | 0.34 ms | 0.14 ms | 3.4 ms |

    - 결론:
      - 프로세서 쪽에서 가장 큰 비용은 탄생과 수명 곡선 계산입니다(입자당 약 0.2 µs).
      - 태어난 때부터 다시 적분하는 GPU 비행은 15,000개에서도 0.15 ms라 병목이 아닙니다.
      - GPU 쪽은 입자 수보다 화면을 덮는 넓이(채우기)가 지배합니다.
      - 카드를 GPU가 만들면 보내는 양이 2.5–3.6배 줄어듭니다(최대 1 MB/프레임 안팎).
- 데칼(6단계, 2026-12-19)은 그림의 깊이로 투영합니다([decal.wgsl](src/render/shaders/decal.wgsl)).
  - 데칼마다 상자(단위 정육면체 → 월드 행렬)를 인스턴스 하나로 보냅니다(`gpu::DECAL` 32 float: 축 셋과 가운데, 월드 → 상자 역행 셋, 아틀라스 조각의 uv). 정점 셰이더가 `vertex_index`로 정육면체 36개 정점을 만듭니다.
  - 상자의 먼 면만 그립니다. 프래그먼트에서 `front_facing`으로 고르고(상자 축이 거울상이면 반대), 깊이 비교는 항상 통과입니다. 그래서 카메라가 상자 안에 있어도 픽셀마다 한 번씩만 덮습니다.
  - 픽셀의 깊이를 읽어(멀티샘플이면 0번 샘플) 화면 좌표와 함께 `frame.unclip`(클립 행렬의 역)으로 월드 점을 되살리고, 상자 좌표로 바꿔 상자 밖이면 버립니다. 미분과 텍스처 샘플은 버리기 전에 합니다. 상자의 위아래 끝(|z| 0.6~1)에서 흐려집니다.
  - 블렌드 두 가지(`Pipelines::decals`): `ForceAlpha` 같은 알파 데칼은 알파로 덮고(그림의 알파는 그대로), `ForceMultiply` 데칼은 `mix(1, rgb, a)`를 곱합니다. `DisableLighting`이 없는 데칼은 화면 미분 노멀로 `diffuse_light`를 받습니다.
  - 데칼 머티리얼도 모델 머티리얼과 같은 캐시(`Preview::materials`)로 올립니다. 색 텍스처만 씁니다.
- 씬(7단계, 2026-12-19)은 지역의 `.env`로 방 하나를 게임처럼 비춥니다.
  - `.env`([parsers/env.rs](src/parsers/env.rs)): 실제 파일 1,068개 중 1,066개를 읽습니다(`cargo test --release environments_real_data -- --ignored --nocapture`). 방향광은 `colour × multiplier`, 각도는 `theta`가 위 축 둘레 방위(실제 값이 -π~2π로 한 바퀴를 돎), `phi`가 +z(아래)에서 잰 극각입니다(실제 값 대부분 1.95~2.4, 수평선 위 25~48°). 그 밖에 `environment_mapping`(큐브 두 개, `env_brightness`, `direct_light_env_ratio`, `hor_angle`), `camera.exposure`, `global_illumination.ambient_occlusion_power`, `post_processing.hdr_bloom_*`를 읽습니다.
  - 은신처의 `.env` 찾기: `.hideout`의 `hideout_hash`가 `WorldAreas.HASH16`이고, 그 행의 `Environment` → `Environments.Base_ENVFile`입니다. 스키마가 있으면 이 길로, 없으면 폴더 이름(`hideout{폴더}.env` 등, 93개 중 75개 맞음)으로 찾습니다. 스키마로 93개 모두 큐브 둘까지 찾습니다.
  - 환경 큐브는 BC6H HDR(확산 32×32, 밉 포함)입니다. `image_dds`로 풀어 Rgba16Float 큐브 텍스처로 올리고(그룹 0의 3, 4번), 지역이 바뀔 때만 다시 묶습니다. 큐브의 위는 +y입니다(확산 큐브 400개 중 182개가 +y 면이 가장 밝고, 게임의 `GetTotalEnvLight`도 (0,1,0)을 읽음). 방의 위는 -z이므로 `cube_dir`이 (x, -z, y)로 바꾸고 `hor_angle`만큼 돌립니다. 도는 방향과 `vert_angle`(514개 파일, 대부분 0)은 아직 게임과 맞춰 보지 않았습니다.
  - 조명은 게임의 `AddDiffuseEnvironmentLight`, `AddSpecularEnvironmentLight`대로: 확산 = 확산 큐브(노멀) × (`env_brightness` + 직접광 × `direct_light_env_ratio`) × 알베도 × AO, 스페큘러 = 스페큘러 큐브(반사, 밉 `GetRoughnessMipGGX` = log2(크기 × 거칠기² × 2/π)) × 환경 BRDF. 키 라이트는 `.env`의 방향과 색이고 필 라이트는 없습니다. 지역이 없는 미리보기는 예전 스튜디오 빛(키, 필, 하늘·땅)을 그대로 씁니다(`frame.environment.w`로 고름).
  - 노출: PoE 2의 `ApplyToneMapping`처럼 `max(1, exposure)`를 곱합니다(1보다 작으면 그대로). 그다음 `tonemap` 곡선입니다.
  - 앰비언트 오클루전([occlusion.wgsl](src/render/shaders/occlusion.wgsl)): 게임의 `screenspaceambientocclusion.hlsl`처럼 방향마다 가장 가파른 지평선을 찾아 1 - sin(각)을 평균하고 `ambient_occlusion_power`(기본 3, 게임 셰이더의 값)로 거듭제곱해 그림에 곱합니다(`ApplyAmbientOcclusion`처럼 색 전체에 곱함). 게임은 노멀 버퍼와 60방향 × 30걸음을 쓰지만, 여기서는 깊이에서 노멀을 구하고 12방향 × 10걸음, 걸음이 닿는 거리의 두 배 밖은 덜 셉니다. 지역이 있을 때만 켭니다.
  - 블룸([bloom.wgsl](src/render/shaders/bloom.wgsl)): `BloomCutoff`(채널 평균이 컷오프를 넘는 만큼 × 세기로 색을 늘림)를 절반 크기에, 그 뒤 밉마다 4×4 평균(`BrightPassPS`처럼), `present`에서 `BloomGather`처럼 밉 1~5를 `pow(weight_mult, 밉)` 가중으로 모아 `색 × original_intensity + 블룸`으로 더합니다. `hdr_bloom_radius`를 `weight_mult`로 봤습니다. 이 값들을 적은 `.env`는 몇 개뿐이라 기본값(컷오프 1, 세기 1, 반경 1)은 추측입니다.
  - 장치는 어댑터가 허락하는 만큼 큰 버퍼를 요청합니다(`render::device_limits`, 앱과 테스트 모두). 기본 256 MiB로는 Bloodreaver Manor 지면(830만 삼각형, 정점 버퍼 352 MB)이 검증 오류를 내고 소프트웨어 그림으로 떨어졌습니다. 그래도 넘는 메시는 그리지 않고 건너뜁니다.
  - 실제 방 확인: `cargo test --release a_real_hideout_draws -- --ignored --nocapture`가 은신처 하나(기본 Beacon of Salvation, `HIDEOUT=경로`로 바꿈)를 텍스처·두대드·데칼과 함께 위에서 그려 `%TEMP%\ggpk_wgpu_hideout_area.png`(지역 빛)와 `_studio.png`(미리보기 빛)로 저장합니다. `ZOOM=4`로 가까이, `OCCLUSION=0`으로 AO를 끄고 비교할 수 있습니다.
- 월드(8단계, 2026-12-19)는 `.dgr` 레벨 전체를 그립니다. 조립은 [AGENTS_LEVEL.md](AGENTS_LEVEL.md)의 "레벨 3D 빌드"에 있습니다.
  - 타일 셀 메시는 합치지 않고 두대드처럼 사본 행렬로 인스턴싱합니다(`Hideout::ground_sets`). 1_11에서 셀 메시 100개, 사본 528개입니다.
  - CPU 컬링(`gpu::seen`): 사본마다 경계 구를 `CULL_MARGIN`(1.5)배로 키워 클립 행렬의 왼쪽·오른쪽·아래·위·가까운 평면과 비교하고, 밖이면 사본 행렬을 보내지 않습니다. 그림자 패스도 같은 목록을 쓰므로 화면 밖 그림자가 빠질 수 있습니다.
  - 거울상 사본: 사본 행렬의 행렬식이 음수면 `mesh.wgsl`이 `tangent.w`를 뒤집어 노멀 맵이 뒤집히지 않게 합니다.
  - 땅 그래프 머티리얼(`metal.y` > 0)은 메시 uv 대신 `(world.x, -world.y) / metal.y`를 씁니다. 모든 샘플과 미분이 같은 좌표를 씁니다.
  - 머티리얼 캐시(`KEEP_MATERIALS` 128)는 이번 그림이 쓰는 머티리얼을 버리지 않습니다. 전에는 한 장면이 128개를 넘으면(1_11은 155개) 같은 프레임 안에서 버려 흰 지면이 됐습니다.
  - 아직 없는 것: GI 캐스케이드(`globalillumination*`), 볼류메트릭(`volumetricfx`), 방 단위 스트리밍, GPU 컬링.
- wgpu는 잡히지 않은 오류가 나면 프로그램을 끝냅니다. 그래서 파이프라인은 오류 스코프 안에서 만들고, 장치에 오류 처리기를 달아 오류가 나면 미리보기를 소프트웨어로 돌립니다.
- 행렬은 열 우선, 클립 깊이 -1~1로 만들고 `depth_zero_to_one`으로 바꿉니다. 화면 공간 y와 텍스처 v는 wgpu에서 아래쪽이 양수라서, 그림자 맵 좌표는 `0.5 - y * 0.5`로 읽습니다.
- egui 0.38은 패널을 `Ui` 안에서만 엽니다(`App::ui`). 테스트에서 패스를 돌릴 때는 `crate::ui::run_ui`를 씁니다. 출력의 텍스처 변경분을 비워야 egui의 디버그 단언에 걸리지 않습니다.

### 검증

- `cargo test render::`: 모든 셰이더와 변형을 조립해 naga로 파싱·검증합니다.
- `cargo test wgpu_view -- --ignored`: 그래픽 카드로 사각형 하나를 화면 밖에 그리고 읽어 옵니다(그림은 `%TEMP%\ggpk_wgpu_*.png`). 배경색이 지운 OpenGL 경로의 값과 ±3 안에서 맞는지, 금속 머티리얼이 확산광 없이 반사만 하는지, 카드의 스키닝이 CPU 스키닝과 같은 픽셀에 그리는지, 와이어프레임이 변만 바꾸는지, 가산 카드가 덮은 곳을 밝히는지, 소프트 카드와 아지랑이가 검증 오류 없이 그려지는지, 한 모델의 사본 둘이 각자의 행렬(이동·크기)대로 놓이는지, 조명을 받는 카드가 빛으로 밝아지고 `DarkenTex_PreLight`로 어두워지는지, 카드가 날린 입자가 발사 속도와 가속대로 간 자리에 그려지는지, 섞어 그리는 입자를 먼 것부터 그리는지, 데칼이 상자 안의 사각형에만 놓이는지(알파, 반투명, 곱하기, 거울상 상자, 카메라를 품은 상자, 빗나간 상자), 지역의 확산 큐브가 노멀이 향한 면의 색으로 비추고 노출이 밝히는지(1 아래는 그대로) 확인합니다. VS Code의 "Rust: test wgpu_view on the GPU (debug)"로 디버거에서 돌릴 수 있습니다.
- 실제 게임 모델을 OpenGL 경로와 나란히 비교하지 않고 OpenGL 경로를 지웠습니다. 앞으로 그림이 맞는지는 게임 HLSL과 게임 화면을 기준으로 봅니다.

## 셰이더 구현 순서

2026-12-19에 정한 순서입니다. 앞 단계의 패스와 데이터를 뒤 단계가 그대로 씁니다.

| 단계 | 대상 | 지금 있는 것 | 할 일 | 참고 원본 |
|---|---|---|---|---|
| 1. 정적 메시 | `.fmt`, `.tgm` | 게임 기본 그래프대로 맵 해석(유전체·금속), GGX 직접광, 반구 환경광, 톤 곡선은 `present`로(2026-12-19) | 남음: 지역 `.env`의 빛과 큐브맵, `PBRMetallicOpacity`·디테일 맵 같은 다른 그래프, 실제 모델로 화면 확인 | `renderer/lighting.ffx`, `shadows.ffx`, include `tonemapping`, `cubemap*filter` |
| 2. 스킨 메시 | `.sm`/`.smd`, `.ast` | GPU 스키닝(뼈 행렬 스토리지 버퍼, 정점별 뼈·가중치), 포즈마다 뼈 행렬만 업로드, CPU 포즈는 필요할 때만(2026-12-19) | 남음: 뼈별 UV·알파 팔레트, 실제 애니메이션으로 화면 확인 | `renderer/skinning.ffx` |
| 3. 두대드 | `.ao`(애니메이션 오브젝트), `.ddt`, `.dlp` | 오브젝트 하나씩 미리보기, 사본 행렬 인스턴싱, 은신처 `.arm` 두대드를 지면 위에 배치(2026-12-19) | 남음: 움직이는 두대드(한 뼈 버퍼에 오프셋), 부착물·머티리얼 오버라이드, `floats`의 뜻, 은신처 장식, 실제 방으로 화면 확인 | `.ao`의 렌더 컴포넌트, 셰이더 캐시의 인스턴싱 정점 셰이더 |
| 4. 이펙트 | `.epk`, `.pet`, `.trl` | 카드·모델 파티클, 블렌드 3종, 소프트 파티클, 아지랑이, 조명 받는 이펙트(키·필·하늘, 그림자), `DarkenTex`, 입자별 알베도, UV 스크롤, 선형 HDR 출력(2026-12-19) | 남음: `FXLit_Init`·서브서피스, `UV_Ctrls`·`FX_Ring_Ctrls`·`ChannelToChannel` 변형, 트레일 전용 모듈, 디졸브·왜곡, 실제 이펙트로 화면 확인 | `renderer/particles.ffx`, `trails.ffx` |
| 5. 파티클 | GPU 파티클 | 탄생은 CPU, 상태를 가진 풀(뼈에 묶인 이미터와 모델 파티클 포함)·수명 곡선 표·비행(1/60초 적분, 컬 노이즈 난류, 지면 튕김)·비토닉 정렬·카드와 모델 인스턴스는 컴퓨트와 정점 셰이더(2026-12-20), 없는 장치는 CPU | 남음: 트레일도 카드에서, 장면 충돌, 전역 바람장, 게임의 반발 계수 | `nodes/gpuparticles.ffx`, `gputrails.ffx`, `windeffects.ffx` |
| 6. 레벨 | `.tdt`, `.tgt`, `.tgm`, `.gt`, `.arm` | 은신처 방 하나의 타일 지면과 두대드, `.arm` 데칼의 깊이 투영(2026-12-19) | 남음: 지면 머티리얼 블렌딩(엔진이 만드는 블렌드 아틀라스), 조각 타일(하위 타일 기록 해독), 물, 실제 방으로 화면 확인 | `renderer/ground.ffx`, `grass.ffx`, `water.ffx` |
| 7. 씬 | 방 하나를 게임처럼 | 지역 `.env`의 방향광·환경 큐브·노출, 깊이로 구한 앰비언트 오클루전, HDR 블룸(2026-12-19) | 남음: 색 보정 표(`post_transform`), 화면 공간 안개, 타일 라이트(점광원), 화면 공간 그림자, DoF·SMAA, 큐브의 `vert_angle`, 노멀 버퍼 | `tiledlightassign`, `screenspace*`, `postprocessuber` |
| 8. 월드 | `.dgr` 던전 그래프 → 여러 `.arm` 방 | 그래프의 선·높이로 방을 골라 레벨 전체 조립, 셀 메시 인스턴싱, CPU 컬링, 땅 그래프 월드 UV(2026-12-19) | 남음: GI 캐스케이드, 볼류메트릭, 땅 종류별 블렌딩, 레이캐스트 풀, 스트리밍 | `globalillumination*`, `volumetricfx`, `voxelgrid` |

- 1~4단계는 대부분 프래그먼트·정점 셰이더 작업이고, 5단계부터 컴퓨트와 스토리지 버퍼가 필요합니다. wgpu의 GL 백엔드(오래된 장치)에는 컴퓨트가 없으므로, 그런 장치에서는 5단계 이후 기능을 끄고 앞 단계까지만 그립니다.
- 7단계의 G-buffer와 직접광 패스가 있어야 8단계의 GI를 시작할 수 있습니다.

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

### 기법별 난이도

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

- 기법별로 본 난이도입니다. 실제 작업 순서는 위의 "셰이더 구현 순서"를 따릅니다.
- 4순위는 컴퓨트가 필요하고, G-buffer와 직접광 패스가 먼저 있어야 합니다.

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
