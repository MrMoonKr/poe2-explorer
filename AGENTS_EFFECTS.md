# PoE 2 스킬 이펙트와 wgpu 렌더링

조사 기준은 2026-12-21 작업 트리(커밋 전 변경 포함), Cargo.lock의 wgpu 30.0.0, 로컬 CDN 인덱스 1.0.0.5.3이다. 셰이더 전반은 [AGENTS_SHADER.md](AGENTS_SHADER.md), 이 문서는 캐릭터가 스킬을 사용할 때 무엇을 언제 어디에 그릴지 다룬다.

**권장 경로는 기존 GPU 풀로 운동을 계산하고, 각 렌더 패스에서 가능한 경우 재질 그래프를 컴파일해 그리는 방식이다.** 현재 가장 먼저 확인할 것은 동일한 입자의 모든 패스가 살아 있는지, 각 패스가 실제로 어떤 셰이더를 썼는지다. 그래프 컴파일이 성공해도 발사 시점, 운동, 화면 왜곡까지 원본과 같다는 보장은 없다.

## 1. 조사 범위와 재현

로컬 `.cache/cdn/poe2/1.0.0.5.3/assets.json`의 4,915,200개 항목에서 경로의 확장자를 집계했다. 전체 게임 수치로, 스킬 외에 환경, 몬스터, 장식 효과도 포함한다. 실행 파일이 Steam 설치의 고해상도 인덱스까지 합친 5,025,086개와 모수가 다르다.

| 형식 | 경로 수 | 추적할 정보 |
|---|---:|---|
| .epk | 9,901 | 뼈 그룹, 부착 오브젝트, 파티클과 트레일 묶음 |
| .pet | 42,464 | 구형 블록과 JSON 이미터, 갱신 및 그리기 재질 |
| .trl | 6,500 | 시간에 따라 이어지는 궤적 |
| .mat | 251,630 | 그래프 인스턴스 순서와 파라미터 재정의 |
| .fxgraph | 13,149 | 노드, 연결, 실행 단계, 기본값 |
| .ffx | 28 | 렌더러 노드의 HLSL 조각과 확장 지점 |
| .hlsl | 145 | 독립 패스와 공용 코드 조사 출발점 |

다음은 저장소 루트의 PowerShell에서 실행한다. 메모리 절약을 위해 현재 압축되지 않은 단일 행 JSON의 표기법을 이용한다. 인덱스 직렬화 형식이 바뀌면 JSON 스트리밍 파서로 교체한다.

```powershell
@'
import collections, mmap, re
with open(".cache/cdn/poe2/1.0.0.5.3/assets.json", "rb") as f:
    with mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as m:
        paths = re.finditer(rb'"path":"[^"]+\.(pet|trl|epk|mat|fxgraph|ffx|hlsl)"', m)
        print(collections.Counter(p[1].decode() for p in paths))
'@ | .\.venv\Scripts\python.exe -

$exe = '.\target\debug\ggpk-explorer.exe'
$base = 'metadata/effects/spells/lightning_balllightning'
& $exe export-data --cat "$base/fx/ball_lightning.pet"
& $exe export-data --cat "$base/mats/core_u.mat"
& $exe export-data --cat "$base/mats/core_r1.mat"
& $exe export-data --cat "$base/mats/core_r2.mat"
& $exe export-data --cat shaders/renderer/particles.ffx
& $exe export-data --cat shaders/renderer/nodes/gpuparticles.ffx
```

실행 파일이 없으면 `cargo build --bin ggpk-explorer`로 만든다. 출력의 `Index loaded:`까지는 로그다. 이번에 본문을 직접 확인한 파일은 Steam 설치의 ball_lightning.pet과 core_r1.mat이다. CLI가 설치 패치를 식별하지 못했으므로 CDN과 동일 버전인지는 미확인이다. 다른 파일 명령은 후속 추적용이다. 비교 시 설치 경로, 패치, 정규화한 경로와 파일 해시를 함께 기록한다. 원본 에셋과 생성된 HLSL은 로컬에만 둔다.

## 2. 스킬에서 화면까지의 참조 관계

| 단계 | 코드 | 확인할 내용 |
|---|---|---|
| 선택 | [catalog.rs](src/player_effects/catalog.rs), [actions.rs](src/player_effects/actions.rs), [weapons.rs](src/player_effects/weapons.rs) | GrantedEffects의 ActiveSkill 키로 ActiveSkills 행을 찾고 Animation과 연결한다. 캐릭터, 장비, 자세별 .act 분기와 실제 클립을 기록한다. 표시 이름만으로 파일을 고르면 같은 애니메이션을 공유하는 스킬이 섞인다. |
| 시간 | [scene.rs](src/player_effects/scene.rs), [timeline.rs](src/ui/effects/timeline.rs) | .act의 클립과 timeline 경로로 .atl을 읽는다. 부모 이벤트에 자식의 동일 id 교체와 delete를 적용한다. view와 inherit_animation_events로 가져온 이벤트도 추적한다. |
| 부착 | [effects/mod.rs](src/ui/effects/mod.rs), [파서](src/parsers/effects/mod.rs) | .ao/.aoc 구성 요소와 타임라인에서 직접 참조 및 .epk를 따라간다. ParticleEffect, TrailEffect, AttachedObjectEx를 구분한다. 그룹 패턴을 스켈레톤에 대입해 Anchor의 뼈와 로컬 오프셋을 만든다. When은 상시 또는 클립의 시작·종료 구간이다. |
| 생성 | [spec.rs](src/ui/effects/spec.rs), [curve.rs](src/parsers/effects/curve.rs) | 구형 .pet 블록과 후행 JSON gpu_emitters를 모두 읽는다. 생성 주기, 개수, 수명, 모양, 초기 속도와 렌더 패스를 분리한다. .trl은 별도 Trail로 유지한다. |
| 재생 | [sim.rs](src/ui/effects/sim.rs), [pool.rs](src/ui/effects/pool.rs) | 생성 시점의 뼈 위치를 쓰는 입자와 매 프레임 뼈를 따라가는 입자를 구분한다. CPU에서 생성과 궤적을 결정하고 GPU에서 살아 있는 슬롯을 갱신한다. |
| 출력 | [gpu.rs](src/ui/mesh_preview/gpu.rs), [wgpu_view.rs](src/ui/mesh_preview/wgpu_view.rs) | 그리기 묶음, 재질, 모델, 깊이, 블렌드, 장면 색 의존성을 확인한다. 그래프를 사용할 수 없는 패스는 기존 WGSL 경로로 보낸다. |

누락은 먼저 `Note.path/on/when/drawn/problem`에서 좁힌다. 그룹 최대 12개, 부착 오브젝트 최대 64개, 파티클 모델 최대 4,096 삼각형은 뷰어의 제한이다. 경로가 있어도 그룹이 비거나 모델 제한에 걸릴 수 있다. 경로 조회는 기존 links::normalize를 거치고 진단에는 원래 대소문자를 보존한다.

### 투사체의 시간과 공간

[projectile.rs](src/player_effects/projectile.rs)의 ball_lightning_player → Metadata/Projectiles/BallLightningPlayer 대응은 이름 기반 추정이다. 서버의 실제 선택을 확인한 값으로 저장하지 않는다. 클라이언트 이펙트와 별도로 서버 이벤트 contact에서 시점과 발사점을 얻는다. 뷰어는 전방 −Y로 움직이는 뼈에 투사체와 관련 효과를 옮기고 비행 및 충돌 클립을 이어 붙인다. 발사 전 손의 효과, 비행 중 따라오는 코어, 날아간 자리에 남는 잔광, 충돌 지점의 폭발을 개별 시간축으로 검사한다. 투사체를 껐을 때 시전 효과까지 사라지면 소유 관계부터 확인한다.

## 3. 실제 사례 — Ball Lightning

위 명령의 ball_lightning.pet 첫 부분에서 다음 참조를 확인했다. 경로는 같은 MATs 폴더 기준이다.

| emitter_duration_min/max (초) | update_material | render_passes의 render_material 순서 |
|---|---|---|
| 1.0 / 1.0 | core_U.mat | core_R1.mat → core_R2.mat |
| 2.5 / 2.5 | lightningSphere_U.mat | lightningSphere_R.mat |
| 2.5 / 2.5 | center_U.mat | center_R.mat |

첫 이미터의 emitters_per_sec는 −1이다. 이 값을 초당 입자 수로 사용하지 않는다. spec::gpu_emitter는 개수 모드에 따라 주기당 개수와 burst 또는 particles_per_second 곡선을 사용한다. 이미터 지속 시간과 개별 입자 수명도 별개다.

core_R1.mat은 version 4이며 graphinstances 앞부분에 ForceAddablend, DisableZWrites, DisableLighting, DisableAlphaTesting, GpuParticles/Render/VTX/Lifetime/Scale_OverLife가 순서대로 나온다. 마지막 그래프의 Over-Life Multiplier 중 A 곡선은 시간 0에서 0, 약 0.065에서 1이다. 이 시간은 수명 비율로 검사한다. 첫 프레임만 캡처하면 크기 0을 로딩 실패로 오판할 수 있다. 상태 노드의 이름은 의도에 대한 단서이며 실제 파이프라인 상태는 별도로 대조한다.

**검증할 불변 조건**은 코어 한 입자의 생성 시드, 위치, 나이가 R1과 R2에서 같고 패스별 UV, 크기, 색이 독립적이라는 것이다. 두 패스를 위해 난수와 운동을 두 번 계산하면 겹쳐야 할 광원이 갈라진다. 반대로 첫 재질만 선택하면 두 번째 층이 사라진다. 현재 gpu_emitter는 첫 유효 look을 넣을 때 face_lock을 정하고 이후 look을 추가한다. 패스별 방향이 다르면 방향도 패스 속성으로 분리해야 한다. 개별 재질 조회 실패는 원래 패스 번호와 함께 남긴다.

## 4. 갱신 재질과 렌더 재질의 처리 차이

### 운동과 생성

Library::update는 .mat에서 그래프 인스턴스를 읽고 spec::update가 알려진 모듈을 Emitter 값으로 변환한다. 현재 임의의 update_material 전체를 컴퓨트 셰이더로 컴파일하지 않는다. 읽기 실패가 빈 목록으로 바뀌므로 빈 재질과 파일 누락을 구분해서 계측할 필요가 있다.

| 모듈 예 | 현재 의미와 오차 원인 |
|---|---|
| BonePointEmitter, BoneLineEmitter, BoneTubeEmitter, SphereEmitter, CircleEmitter | 점·선·관·구·원에서 생성한다. 뼈 순서와 반경, 채움 비율을 먼저 검사한다. |
| OffsetLocal, EmitVelocityAlong, EmitVelocityLocalXYZ, EmitVelocityWorldXYZ | 위치 오프셋과 발사 방향을 정한다. 캐릭터를 90도 돌려 로컬과 월드 축을 구분한다. |
| Gravity, CustomGravity, Drag, Air, CurlNoise_Wind | 가속·저항·난류로 근사한다. 일부 계수는 범위 중간값 또는 곡선의 0.5 지점만 쓰므로 시간 변화가 손실된다. |
| EmitScale, EmitColour, Scale | 생성 값과 수명 중 배율을 구분한다. 렌더 그래프의 Scale_OverLife까지 중복해서 굽는지 검사한다. |

미해석 이름은 Emitter.unhandled로 집계한다. 명시적으로 무시하는 분기도 있어 이 목록이 비어도 완전 지원을 뜻하지 않는다. 먼저 자주 쓰이는 모듈에 대해 생성 때 한 번, 매 적분 단계, 그리기 직전 중 언제 실행되는지 분류한다. 시간 의존 힘은 수명 LUT에서 현재 단계의 나이로 읽도록 확장한다.

### 렌더 그래프

1. [graph/mod.rs](src/ui/effects/graph/mod.rs)와 [graph.rs](src/ui/effects/graph/graph.rs)가 재질의 parent, 기본값, custom_parameters와 연결을 해석한다. 같은 그래프가 여러 번 등장할 수 있으므로 경로만으로 인스턴스를 합치지 않는다.
2. [ffx.rs](src/ui/effects/graph/ffx.rs)는 FRAGMENT, 선언, 확장 지점과 조건부 포트를 읽는다. particles.ffx와 nodes/gpuparticles.ffx에서 노드 이름을 찾아 입력 타입, semantic, generate/read/write를 대조한다. trails.ffx와 nodes/gputrails.ffx는 연결형 기하를 조사할 때 쓴다.
3. [compose.rs](src/ui/effects/graph/compose.rs)는 노드 함수를 생성하고 단계별로 그래프 순서를 유지한다. 앞 그래프가 쓴 값을 뒤의 Input 계열 노드가 받는다. 정점에서 계산하고 픽셀에서 읽는 값은 보간 경로를 거친다.
4. [template.rs](src/ui/effects/graph/template.rs)는 엔진이 제공할 실행 환경을 구현한다. 로컬 카드 모서리는 cm 단위다. LocalTransform 후 카메라 방향과 입자 위치를 적용하고 WorldTransform부터 월드 좌표, ProjectionTransform부터 투영 좌표를 쓴다. 입자 phase, emitter phase, duration, seed, custom data를 구분한다.
5. [compile.rs](src/ui/effects/graph/compile.rs)는 합성 HLSL을 glslang → SPIR-V → naga → WGSL로 변환한다. vs_main과 ps_main은 필수이며 vs_mesh 결과는 별도다. 카드 성공만으로 모델 지원을 판정하지 않는다.
6. [graph_draw.rs](src/ui/mesh_preview/wgpu_view/graph_draw.rs)가 반영된 리소스 이름과 타입으로 레이아웃, 텍스처, 샘플러, 상수, 곡선 표를 준비한다. 일부 엔진 버퍼는 대체 값이다. 바인딩이 유효해도 조명이나 시간 값이 기대와 다를 수 있다.

**실제 선택 조건**은 player-effects 시작 시 PE_NO_GRAPHS 환경 변수가 없고, [look.rs](src/ui/effects/look.rs)에서 left_out과 bend가 없으며 chains가 거짓인 경우다. 전역 ENABLED 초기값은 false다. 다른 실행 진입점의 활성화 여부는 따로 확인한다. 그리기 단계에서도 pooled, shader 존재, 파이프라인과 바인드 그룹 생성 성공이 필요하다. 실패 시 graph::problem과 런타임 실패를 구분한다. 후자는 현재 continue로 넘어가는 지점이 있다.

기본 WGSL용 Look은 최대 8개 레이어, 텍스처 4개, RAMP 16이다. 이 한계를 그래프 컴파일러 전체에 적용하지 않는다. bend는 배경 굴절 처리가 필요하며 chains는 인접 입자 연결이 필요하다. 특히 모델이 있고 모든 look이 chains인 이미터는 spec.rs에서 건너뛴다.

## 5. wgpu 프레임 구성과 버퍼 계약

셰이더 경로는 [src/render/shaders](src/render/shaders/) 기준이다. 아래는 효과 처리의 데이터 의존 순서다.

1. CPU가 생성 시각, 수명, 시드, 초기 조건을 정해 슬롯을 배정한다. pool.rs의 RECORD는 60 float(240 B), HOLD는 16 float(64 B), 곡선은 SAMPLES 64와 ROW 12다. 최대 60,000 슬롯이다. 클립 변경, 역재생, 0.25초 초과 도약 시 해당 시각에 살아 있는 입자를 재구성한다.
2. particle_pool.wgsl의 advance가 세대 변경을 인식하고 particle_flight.wgsl의 fly로 적분한다. 뼈에 고정된 경우 현재 뼈에서 다시 출발한다. particle_sim.wgsl은 생성 시점부터 계산하는 비교 경로다. GPU 풀과 CPU sim::frame 출력을 동시에 그릴 때 같은 입자를 두 번 제출하지 않는다.
3. particle_sort.wgsl이 런과 카메라 깊이를 기준으로 인덱스를 정렬한다. 비토닉 정렬은 2의 거듭제곱으로 패딩한다. 빈 슬롯이 유효 범위에 들어오지 않는지 확인한다. 런 내부 정렬은 서로 다른 투명 재질의 전역 순서를 보장하지 않는다.
4. 정렬 인덱스로 카드 또는 모델을 인스턴싱한다. 그래프 경로는 advance의 binding 10에 쓴 renders를 읽는다. 기존 effect.wgsl 경로의 MODEL, FLOWN, MULTISAMPLED 변형도 유지한다. .trl은 CPU가 만든 시간순 궤적을 사용한다.
5. 불투명 장면 깊이와 비교하며 투명 효과를 합성한다. 그래프 파이프라인은 Less, 깊이 쓰기 꺼짐, SCENE_FORMAT, Alpha/Additive/Premultiplied 변형을 사용한다. 반해상도 효과의 경계는 effect_composite.wgsl의 장면 깊이와 함께 검사한다. bloom 전후를 나누어 과노출과 발광 누락을 구별한다.

### RenderParticle의 메모리 배치

particle_pool.wgsl, template.rs의 RENDER_PARTICLE, graph_draw.rs의 RENDER_BYTES를 함께 수정한다. 현재 7 × vec4<f32> = 28 float = 112 B다. 생성 레코드와 다른 버퍼다. [WGSL 정렬과 크기 규칙](https://www.w3.org/TR/WGSL/#alignment-and-size)에 따라 vec4<f32>의 정렬과 크기는 각각 16 B다.

| 바이트 오프셋 | 필드 | 의미 |
|---:|---|---|
| 0 | position_phase | 월드 위치 xyz, 입자 수명 비율 |
| 16 | scale_duration | 반너비, 반높이, 깊이, 수명 초 |
| 32 | rotation | 회전 4성분 |
| 48 | velocity_seed | 속도 xyz, 시드 |
| 64 | colour | RGBA |
| 80 | card | 롤, 방향 모드, 이미터 진행률, 런 |
| 96 | extra | 아틀라스 셀, 사용자 값, 역질량, 크기 |

현재 graph_draw의 pipeline_layout에는 그룹 0 프레임, 1 입자·순서·드로 설정, 2 재질만 있다. template.rs 주석의 그룹 3 배경·깊이는 이 레이아웃에 없다. 굴절을 추가할 때는 장면 색을 별도 텍스처에 복사하거나 이전 패스의 결과를 읽고 새 타깃에 쓴다. MSAA 색은 resolve하고 깊이는 샘플 수에 맞는 타입으로 읽는다. 템플릿 선언, 반영 결과, 레이아웃, 실제 set_bind_group을 동시에 변경한다. 드로별 동적 오프셋은 장치의 min_uniform_buffer_offset_alignment를 확인한다.

## 6. 검증 순서와 실패 진단

다음은 실행 가능한 검증 절차다. 이번 조사에서는 원본 파일 조회와 코드 분석까지만 수행했으며 아래 테스트의 통과나 게임 화면과의 일치는 확인하지 않았다.

```powershell
cargo test --bin ggpk-explorer effects::
cargo test --bin ggpk-explorer fireball_materials_compile_real_data -- --ignored --nocapture
cargo test --bin ggpk-explorer kept_particles_ -- --ignored --nocapture
cargo test --bin ggpk-explorer soft_cards_and_haze_draw_without_errors -- --ignored --nocapture
cargo test --bin ggpk-explorer effects_gpu_bench -- --ignored --nocapture
```

테스트 개수가 0이면 `cargo test --bin ggpk-explorer -- --list`로 실제 필터를 확인한다. GPU가 없어 건너뛴 로그는 성공 집계에서 분리한다. 실데이터 컴파일 테스트는 Fireball의 head, ember, flames, distortion과 surgeWaveFIRE를 대상으로 한다. FX_OUT을 기존 로컬 디렉터리로 지정하면 생성 코드를 비교할 수 있다. distortion 컴파일 성공과 실제 굴절 패스 선택은 별도로 검사한다.

### 동일 장면 A/B

새 PowerShell에서 아래를 순서대로 실행한다. 매 실행마다 같은 클래스, 무기, 스킬, 클립 시각, 카메라, 해상도와 노출을 맞춘다. PE_NO_GRAPHS는 존재 여부를 검사하므로 0을 넣어도 비활성화된다.

```powershell
$env:PE_NO_GRAPHS = '1'
cargo run --bin player-effects
Remove-Item Env:PE_NO_GRAPHS
cargo run --bin player-effects
$env:PE_GRAPH_DEBUG = '1'
cargo run --bin player-effects
Remove-Item Env:PE_GRAPH_DEBUG
```

| PE_GRAPH_DEBUG | 관찰값 | 다음 확인 |
|---|---|---|
| 1 | 고정 보라색 | 변화가 없으면 그래프 선택, 드로 범위, 깊이, 정점 크기와 클리핑 |
| 2 / 3 | 최종 RGB / 알파 | 색이 있고 알파가 0이면 수명 곡선, 마스크, 블렌드 |
| 4 | 정점 color0 | 생성 색, 수명 색, 슬롯 인덱스 |
| 5 / 6 / 7 | 텍스처 적용 전 RGB / 적용 후 RGB / 적용 후 알파 | UV, 아틀라스 셀, 샘플러, 텍스처 채널과 색 공간 |
| 8 | emissive_color | 발광 값이 살아 있으면 이후 HDR 합성, 노출, bloom |

### 다음 구현의 우선순위

1. **패스별 기록을 먼저 추가한다.** 스킬 id, 클립, 이벤트 id, 뼈, pet 경로, 이미터 번호, 원래 패스 번호, U/R 경로, 생존 수, 실제 선택 경로, 실패 이유를 한 행으로 남긴다. 에셋 누락, 미해석 모듈, 컴파일 실패, 파이프라인 실패, 바인딩 실패, 의도적 대체를 분리한다. 그래프 성공률은 실제 그래프 드로 수를 대상 드로 수로 나누고 제외 사유도 표시한다.
2. **Ball Lightning을 회귀 사례로 추가한다.** 코어만 켜고 R1 단독, R2 단독, 양쪽을 비교한다. 수명 비율 0, 0.065, 0.5, 종료 직전을 캡처한다. 패스 수를 바꿔도 생존 수와 위치가 유지되어야 한다. 같은 시각에 순차 재생, 되감기, 큰 도약 결과를 비교한다.
3. **운동 오차를 분리한다.** 동일 시드와 뼈 포즈에서 CPU와 GPU의 위치·속도·크기를 비교하고 오차가 처음 커지는 모듈을 찾는다. 고정 시간 간격, 지면 반발, 뼈 추종, 난류를 하나씩 켠다. 장면 충돌이나 전역 바람이 없을 때의 한계를 기록한다.
4. **연결형 효과와 왜곡을 확장한다.** 리본은 방출 순서와 체인 id를 별도로 유지한다. 깊이 정렬된 인덱스를 이웃으로 사용하면 카메라 회전에 따라 끊어진다. 양 끝과 길이 0 구간을 처리하고 누적 거리로 UV를 만든다. 굴절은 그룹 3을 구현한 뒤 배경 경계, MSAA, 반해상도에서 검사한다.
5. **성능은 정확도와 함께 측정한다.** 최초 컴파일과 캐시 적중 프레임을 구분한다. 생존 수, 패딩 슬롯 수, 드로 수, 업로드 바이트, 적분·정렬·합성 GPU 시간과 프레임 시간 중앙값 및 p95를 기록한다. 패치나 그래프 정의 변경 시 경로 기반 성공·실패 캐시를 무효화한다.
