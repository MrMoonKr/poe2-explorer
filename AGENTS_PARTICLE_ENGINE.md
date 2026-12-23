# PoE 2 GPU 파티클: `.pet` 필드 → 엔진 값 → 셰이더 동작

조사일 2026-12-21. 근거는 설치된 게임의 엔진 셰이더와 엔진 그래프 원문이다.
- `shaders/renderer/nodes/gpuparticles.ffx`
- `shaders/commondeclarations.inc`
- `Metadata/EngineGraphs/gpuparticles/*.fxgraph`

각 항목에 근거 수준을 적었다.
- **[코드]**: 셰이더나 그래프에 그대로 있다.
- **[이름]**: 이름이 맞아서 대응한다고 추정했다. 엔진 C++가 채우는 부분이라 직접 보지는 못했다.
- **[외부]**: 다른 프로젝트가 잰 값이다.

예시는 Fireball의 원뿔(`surgeWave_Fire_01.pet`)을 따라간다.

## 1. 큰 그림

GPU 파티클 하나는 세 단계를 거친다.

1. **CPU(엔진 C++)**: 이미터마다 `ParticleEmitterData`(160바이트) 한 개를 채운다. 본 선은 `emitter_bones_data`에 넣는다.
   - `.pet`의 잠금 설정은 비트(`lock_flags`)가 된다.
   - 이미터가 붙은 곳의 변환은 `translation`/`rotation`/`scale`이 된다.
2. **업데이트(컴퓨트)**: 업데이트 머티리얼의 그래프와 엔진 그래프(`spawn`, `update_lock_*`)를 실행한다.
   - 파티클의 위치, 회전, `along_direction`, 스케일, 본 번호를 정해 `ParticleData`에 쓴다.
3. **렌더**: 렌더 머티리얼 그래프와 엔진 그래프를 하나의 셰이더로 조합한다.
   - 엔진 그래프는 `face_<lock>`, `render_transform`, `render_lock_scale`, `render_mesh` 등이다.
   - 메시 정점을 월드로 옮긴다.

**방향과 크기는 셰이더 코드와 엔진 그래프가 정한다. 뷰어가 따로 정할 것이 없다.** 뷰어가 할 일은 1단계 값을 바르게 채우고, 엔진 그래프를 머티리얼 그래프와 함께 조합하는 것이다.

## 2. `ParticleEmitterData` (commondeclarations.inc) [코드]

| 필드 | 뜻 |
|---|---|
| `scale`, `last_scale`, `inverse_scale`, `last_inverse_scale` | 이미터 스케일. `last_*`는 앞 프레임 값이고, 서브프레임 보간에 쓴다. |
| `emitter_duration`, `dead_time`, `time`, `prev_time` | 이미터 시계 |
| `lock_flags` | 3절의 잠금 비트 |
| `speed_factor` | 반정밀도 두 개: 시뮬레이션 속도, 파티클 속도 |
| `rotation`, `last_rotation` | 이미터 회전(쿼터니언) |
| `translation`, `last_translation` | 이미터 위치 |
| `bones` | `(시작 << 8) \| 개수`. `emitter_bones_data` 안에서 이 이미터의 본 범위다. |
| `culling_tag` | 아래 비트부터 동적 컬링 태그, 그룹 크기, 잠금 조건, **이미터 플래그**(`IS_ALIVE`, `IS_INFINITE`, `REVERSE_BONES`, `IS_NEW`…)가 차례로 들어 있다. |
| `particles_start` | 풀에서 이 이미터의 첫 슬롯 |
| `custom_data_a/b` | 사용자 데이터 |

- 본 목록의 각 항목은 `pos.xyz`와 **`pos.w` = 첫 본부터의 누적 거리**를 가진다. `prev_pos`도 같은 형식이다. [코드]
- 업데이트 셰이더에 따로 들어가는 값(외부 측정, [immo-poe PR #186](https://github.com/immo0815/immo-poe/pull/186)):
  - `gpu_particles_duration` = (`particle_duration_min`, `_max`)
  - `gpu_particle_burst` = `emit_burst / 100`
  - `gpu_particle_count` = 풀 크기 × 그룹 크기
  - `gpu_particle_seed`, `gpu_particle_culling_priority`(Gameplay 0, Cosmetic 1, Important 100)

## 3. 잠금 비트 (`PARTICLE_LOCK_FLAG_*`) [코드]와 `.pet` 필드 [이름]

| 비트 | 이름 | 추정되는 `.pet` 필드 |
|---|---|---|
| 0x1 | TRANSLATION | `lock_translation` |
| 0x2 / 0x4 | ROTATION / ROTATION_EMIT | `lock_rotation` (Disabled / Enabled / OnEmit?) |
| 0x8, 0x20, 0x80 | SCALE_X/Y/Z | `lock_scale_x/y/z` |
| 0x10, 0x40, 0x100 | SCALE_*_EMIT | `lock_scale_*` = "OnEmit"류 |
| 0x200, 0x800, 0x2000 | SCALE_X/Y/Z_BONE | `lock_scale_*_to_bone` = Enabled |
| 0x400, 0x1000, 0x4000 | SCALE_*_BONE_EMIT | `lock_scale_*_to_bone` = OnEmit류 |
| 0x8000 | MOVEMENT | `lock_movement` |
| 0x10000 | TRANSLATION_BONE | `lock_translation_to_bone` |
| 0x20000 / 0x40000 | ROTATION_BONE / _EMIT | `lock_rotation_to_bone` |
| 0x80000 | MOVEMENT_BONE | `lock_movement_to_bone` |
| 0x100000 | ROTATION_BONE_FIXED | `lock_rotation_to_bone` = Fixed류 |
| 0x200000 | ALONG | `lock_along` |
| 0x400000 | ALONG_BONE | `lock_along_to_bone` |
| 0x800000 | INVERSE_CND | 잠금 조건 반전 |

- immo-poe의 `ParticlePrograms.LocksOf`도 위 표와 똑같이 대응시킨다. 다만 거기서도 측정값이 아니라 고른 값("CHOSEN")이다. [외부]
  - 불리언 키는 그대로 비트가 된다.
  - 모드 단어는 Disabled가 아니면 기본 비트가 된다. 단어에 "Emit"이 들어 있으면 `_EMIT` 비트가 된다.
  - 이 대응은 `lock_rotation_bone_fixed` 키도 따로 있다고 본다(0x100000).
- 잠금 조건(`ParticleLockCondition`)이 커스텀 플래그 0~3 가운데 하나를 가리킬 때가 있다. 그 플래그가 반전 여부와 같으면 **잠금 전체가 꺼진다**(`ParticleLockFlags`). [코드]
- `.pet` 값 가운데 "Disabled"/"Enabled" 말고 다른 문자열(OnEmit 등)이 어떤 비트가 되는지는 아직 확인하지 못했다. 게임 전체의 `.pet` 값 분포를 세어 보고 이름과 맞춰야 한다.

### 잠금의 효과 (`particles_lock_utils`) [코드]

- **본 방향 회전**: `bone_r = 이미터회전 · QuatFromTwoVecs((0,0,−1), (본[i+1] − 본[i]) · 이미터스케일)`.
  - **모델의 −Z축을 본 진행 방향으로 돌린다.**
- **위치**:
  - TRANSLATION_BONE이면 `pos = rotate((pos + lerp(본[i], 본[i+1], bone_frac)) · s, r) + t`
  - TRANSLATION이면 `pos = rotate(pos · s, r) + t`
- **스케일**:
  - SCALE_*_BONE이면 `0.01 × |본[i+1] − 본[i]| × (1 − bone_frac)`
  - SCALE_*만 있으면 이미터 스케일 성분
  - 0.01은 "정규화 메시 100 cm = 1"이라는 뜻이다. 원뿔(높이 100)은 Z 스케일이 본 길이/100이 되어 **정확히 다음 본까지 닿는다.**
- **along**:
  - `along_dir`를 ALONG이면 이미터 회전으로, ALONG_BONE이면 본 회전으로 돌린다.
- **Spawn / Update / Unlock**:
  - `ParticleLockModeSpawn`: 생성 때 한 번 적용한다(`*_EMIT` 비트).
  - `ParticleLockMode`: 매 프레임 적용한다.
  - `ParticleUnlockMode`: 역변환으로 잠금을 푼다.

## 4. 셰이더 조합 순서 [외부, 엔진 바이너리에서 읽음]

immo-poe의 `ParticleComposition.cs`가 엔진의 셰이더 조합 함수(module+0x135D340…)를 읽어 정리한 순서다. 머티리얼 그래프는 맨 뒤에 붙는다.

**업데이트(컴퓨트)**:
1. `update_base`
2. 조건에 따라:
   - [정렬하면 `update_init_sort`]
   - [`is_persistent`면 `update_persistent`]
3. `update_dynamic_culling`
4. 수명 그래프 하나:
   - PPS/EPS면 `lifetime_pps`
   - `particles_distribution`이 있으면 `lifetime_distributed`
   - 그 밖에는 `lifetime_default`
5. `seed`
6. [`emit_once`이고 초당 개수가 아니면 `emit_once`]
7. `integrate`
8. [정점 그룹을 쓰면 `update_vertex_group`(+`update_mesh_set`)]
9. `spawn`
10. 잠금 그래프 하나:
    - `lock_to_screen`면 `update_lock_screen2`
    - 위치·이동·along·회전 잠금이 하나라도 있으면 `update_lock_mode2`
    - 스케일 잠금만 있으면 `update_lock_scale2`
11. [`update_group_N`]
12. **업데이트 머티리얼**

**렌더 패스마다**:
1. `base.fxgraph`
2. [`render_persistent`]
3. 본체 그래프 하나:
   - 메시가 없으면 `render_default`
   - 메시가 있으면 `render_mesh`
   - 정점 그룹을 쓰면 `render_vertex_group`
   - 업데이트 머티리얼이 없으면 각각의 `_stateless`
4. [정렬하면 `render_sort`]
5. `face_<face_lock 소문자>` (None이면 빠진다)
6. face가 받으면 `render_transform`
   - 받는 face: None, Camera, Camera_Z, Camera_Fixed, 그리고 Velocity·Emitter·EmitterShape·Along·X·Y·Z 계열과 `_Fixed`, `Z_*`
   - 받지 않는 face(14개)는 face 그래프가 `VertexPosition`을 직접 쓴다: Camera_Velocity, Camera_Emitter, Camera_Along, Velocity_Camera, Emitter_Camera, EmitterShape_Camera, Along_Camera, `Old_*` 가운데 Camera가 들어간 7개
   - immo-poe는 이 차이를 게임 출력과 대조해 확인했다(MEASURED). 거꾸로 적용하면 정점이 두 번 변환된다.
7. [메시가 없으면 `render_flip_normal`]
8. [`render_group_N`]
9. **렌더 머티리얼**

**아직 모르는 것**: 메시가 있을 때 정렬과 face 사이에 엔진이 더 넣는 그래프(module+0x13C0490). immo-poe도 읽지 못했다.

`.pet`의 face_lock 이름 38개가 엔진 enum 순서대로 정리돼 있다(None=0, Camera, Camera_Z, …, Old_Velocity_Camera). [외부]

## 5. face lock → 엔진 그래프 [코드 + 이름]

`Metadata/EngineGraphs/gpuparticles/`에는 face lock 이름별 그래프가 있다.
- `face_along`, `face_camera`, `face_velocity`, `face_emitter`, `face_z`
- 섞인 형태: `face_along_camera`, `face_camera_velocity` 등
- `_fixed`, `face_old_*` 변형

`.pet`의 `face_lock` 문자열("Along", "Camera", "Camera_Velocity", "Velocity", "None"…)은 이 이름과 대응한다. [이름]

**`face_along.fxgraph`** (`WorldTransform` 단계) [코드]:
```
rotation' = QuatFromTwoVecs(rotate((0,0,−1), rotation), along_direction) · rotation
```
- 파티클이 지금 −Z로 가리키는 방향을 `along_direction`으로 돌린다.
- `along_direction`은 `ParticleData`에 저장된다. 값이 없으면 `(0,0,−1)`이다(월드 −Z, 즉 위쪽).

**`render_transform.fxgraph`** (`WorldTransform`) [코드]:
```
VertexPosition = (Compose3x3(rotation, VertexParticleScale) · local) + VertexParticlePosition
```
- 노멀은 역전치 행렬로, 탄젠트는 같은 행렬로 옮긴다.

**`render_lock_scale.fxgraph`** (`VertexInit`): `ParticleLockScale`로 `VertexParticleScale`에 본/이미터 스케일 잠금을 곱한다. [코드]

## 6. 생성 위치와 방향: 업데이트 머티리얼

원뿔의 업데이트 머티리얼(`surgeWaveFIRE_Update.mat`)은 `BonePointEmitter.fxgraph` 하나만 쓴다. [코드]
- `SpawnPosition` = `lerp(본[Target Bone], 본[Target Bone+1], Bone Lerp)`
  - 이미터 변환을 거친다.
  - 기본값은 본 0, Lerp 0이다.
- `SpawnDirection` = `normalize(본[t+1] − 본[t])`
  - 본이 하나면 `(0,0,−1)`이다.
- "Scale with Bone Length"를 켜면 `SpawnScale` × 본 길이
- `spawn.fxgraph`가 `AlongDirection ← SpawnDirection`으로 넘긴다. [코드]

## 7. 렌더 정점의 단계 순서 [코드]

`VertexInit` → `LocalTransform_Calc` → `LocalTransform` → `WorldTransform` → `ProjectionTransform` → `VertexOutput`

원뿔 머티리얼의 버텍스 그래프는 이렇게 끼어든다.
- `VertexInit`:
  - `ScaleXYZ`가 **`VertexParticleScale`**에 수명 곡선을 곱한다(X/Y 1.5→0.8, Z 1→1.37).
  - `DATA_TimeData_to_vtxC`가 `VertexColor.a` = 수명 곡선(1→0)을 쓴다.
- `LocalTransform_Calc`: `OffsetLocal`이 로컬 정점을 작은 각도로 돌린다(X/Y ±2°, Z ±180°).
- `LocalTransform`: `VTX_MeshParticleRampScale`이 UV(V) 마스크로 로컬 정점의 XYZ를 따로 늘리거나 줄인다.
- `WorldTransform`:
  - 엔진의 `face_along`, `render_transform`이 들어간다.
  - 그 뒤 RampScale이 "Lock Mesh to the Ground"로 마스크 부분을 지형 높이에 붙인다. `TerrainHeightMap`을 쓴다.

## 8. 원뿔에 적용하면

- 원뿔 메시 `mp_cone_LOD0.fmt`: 바닥 반지름 100(z=0), 꼭짓점 z=−100, V는 바닥 1 → 꼭짓점 0.
- 타임라인: `surgeWave.ao`를 `aux_position`(발밑)에서 `neck_jntBnd`(목)까지 `Stretch`로 붙인다. 이미터는 그 `.ao`의 `FX_line` 본 그룹에서 돈다.
- `.pet` 설정: `face_lock: Along`, `lock_translation: true`, `lock_scale_z_to_bone: Enabled`, 파티클 2~3개, 수명 0.825~2초.

엔진대로라면 이렇게 된다. 정확히는 `FX_line`의 본 순서가 바닥→목일 때다.
- 원뿔은 발밑(본 0)에서 생긴다.
- `along_direction`이 위쪽이므로 −Z, 즉 꼭짓점이 목을 향한다. **바닥은 넓고 꼭짓점은 위다.**
- Z 스케일은 본 길이/100이어서 꼭짓점이 목 높이에 닿는다.
- 수명 동안 X/Y가 1.5→0.8로 좁아지고 Z가 1→1.37로 길어진다. 마스크와 알파가 바닥→위로 지나간다. 이것이 "아래에서 위로 모이는" 움직임이다.

## 9. 지금 구현과 어긋난 곳

1. **이미터 데이터를 항등값으로 채운다.**
   - `graph_draw.rs`의 `emitter_bytes`가 회전 없음, 스케일 1, `lock_flags` 0, 본 없음으로 채운다.
   - 그래서 셰이더 쪽 잠금과 본 계산이 전혀 돌지 않는다.
2. **face lock과 변환을 템플릿이 직접 흉내 낸다.**
   - `vs_mesh`가 파티클 풀의 `lay` 축으로 메시를 놓는다.
   - "Along"은 `spec.rs`에서 바닥(Ground)으로 바뀐다. 그 결과 원뿔이 뒤집힌다.
   - 그래프가 바꾼 `VertexParticleScale`(ScaleXYZ)이 **메시 배치에 쓰이지 않는다.** 그래서 모이는 움직임이 빠진다.
3. **붙는 `.ao`의 `to` 본을 버린다.**
   - `effects/mod.rs`의 `attach`가 `from` 본 하나에만 붙인다.
   - 그래서 `FX_line`에 해당하는 바닥→목 선이 없다.
4. **지형 높이와 깊이에 가짜 값이 들어간다.** Lock to Ground와 Soft particle이 맞게 나오는지 확인하지 않았다.

## 10. 다음 단계 제안

1. 붙는 `.ao`의 `from`/`to`를 두 점짜리 본 선으로 만든다. 이것을 `emitter_bones_data`(누적 거리 포함)에 넣는다.
2. `.pet`의 잠금 필드를 `lock_flags`로 바꾼다. 먼저 게임 전체 `.pet`의 값 분포를 세어 3절의 [이름] 추정을 확인한다.
3. 렌더 셰이더를 조합할 때 4절 순서대로 엔진 그래프를 함께 넣는다.
   - `render_lock_scale`, `face_<lock>`, `render_transform`
   - 이렇게 하면 템플릿의 손수 만든 배치 코드를 지울 수 있다.
   - `VertexParticleRotation`, `VertexParticleAlongDirection`, `VertexParticleScale`이 파티클 값에서 흘러 들어가게 한다.
4. 파티클의 `along_direction`과 회전을 업데이트에서 채운다.
   - 지금은 CPU 풀이다. `BonePointEmitter` 규칙(본 방향)을 따르고, 나중에는 업데이트 머티리얼 컴파일로 바꾼다.
5. 화면 밖 렌더로 원뿔을 시간대별로 뽑아 8절의 예상과 비교한다.

## 11. 구현하며 확인한 것 (원뿔, 화면 밖 렌더)

`cone_frames_real_data` 테스트로 원뿔을 시간대별로 그려 보며 확인했다.

1. **원뿔이 뒤집혀 보인 진짜 원인은 Y 뒤집기였다.**
   - naga의 SPIR-V 읽기(`adjust_coordinate_space`, 기본 켜짐)가 정점 위치의 Y를 뒤집는다. Vulkan의 Y-아래 공간을 wgpu의 Y-위 공간으로 바꾸려는 것이다.
   - 템플릿의 clip 행렬은 이미 wgpu 공간이라, 컴파일한 그림 전체가 화면 가운데를 기준으로 위아래가 뒤집혔다.
   - `compile.rs`에서 이 옵션을 끄자, 원뿔이 바닥에 넓게 서고 꼭짓점이 목에 닿았다.
2. **렌더 패스의 잠금은 렌더 그래프가 아니라 업데이트가 건다.**
   - immo-poe의 조합 순서로는 스케일·위치 잠금이 업데이트의 `update_lock_mode2`/`update_lock_scale2`에 있다.
   - 그래서 풀(`particle_pool.wgsl`의 `advance`)이 업데이트 대신 본 스케일 잠금을 걸어 `RenderParticle.model`에 넣는다.
   - 모델 패스에는 `face_<lock>`, `render_transform`만 머티리얼 앞에 넣는다(`graph::placing_graphs`).
3. **Soft particle은 `depth_sampler_type`이 0이면 알파가 0이 된다.**
   - `DepthDistance`가 거리 0을 내어 `SoftAlphaParticle`이 전부 지운다.
   - 템플릿이 `depth_sampler_type = 1`과 해상도 값을 채우게 했다. 깊이 자리에는 아직 흰 텍스처(뒤에 아무것도 없음)가 들어간다.
4. **흰색으로 타던 원인은 톤매핑이 아니라 합성 버그였다.**
   - `Data_LuminanceFromAlpha`는 `InputAlbedoColor 0`/`AlbedoColor 0`을 네 텍스처링 스테이지마다 한 벌씩 두고, 스테이지로만 구분한다(링크에도 `stage`가 있다).
   - (타입, 번호)로만 노드를 찾던 `graph.rs`가 넷을 하나로 합쳐, 마지막 연결(Final, 조건 거짓 → 원래 색)이 이겼다. 그래서 이 그래프가 아무 일도 하지 않았다.
   - 결과적으로 Vibrance(×14)에 Init 단계의 마스크된 알파 대신 텍스처 RGB(약 0.6으로 고른 값)가 들어가 거의 흰색 14가 되었다.
   - `apart_by_stage`가 스테이지만 다른 같은 번호 노드에 번호를 따로 준다. 이제 불꽃이 주황색으로 반투명하게, 아래에서 위로 모인다.
   - HueShift는 동적 값 기본 0이라 영향이 없다.
   - PoE2 톤매핑(`postprocessuber.hlsl`의 `ApplyToneMapping`)은 노출만 곱한다. 컬러 그레이딩은 최대 채널로 나눠 LUT를 거친 뒤 다시 곱하므로, SDR에서는 게임도 채널마다 1에서 잘린다.
5. **count_type이 없는 이미터는 들어 있는 개수 키로 센다.**
   - surgeWave의 원뿔은 `count_type` 없이 `particles_count_min/_max`(2–3), `emit_once`, `emit_burst 100`을 쓴다.
   - 예전에는 기본값 PPS(초당 10)로 읽어 원뿔이 계속 쌓였다. immo-poe의 `ParticleEffect.Pool`처럼 min/max가 있으면 Random, `particles_count`가 있으면 Fixed로 읽는다.
6. **모델 파티클은 뒷면을 버린다.**
   - 머티리얼 패스는 엔진 기본 ccw(화면에서 시계 방향이 앞면)로 시작한다(immo-poe `FaceCull`).
   - 카드의 `render_default`는 `cull_mode: none`을 쓰고, 모델의 `render_mesh`는 아무것도 쓰지 않는다.
   - `mp_cone`은 양면 메시라 앞/뒤 어느 쪽을 버려도 같은 그림이다. `PE_MESH_CULL`(none, front, back)로 바꿔 볼 수 있다.
7. **남은 차이**
   - 장면 깊이와 지형 높이는 가짜다. 바닥과 맞닿는 부분의 부드러운 페이드가 없다.
   - 그래프의 `render_state_overwrite.cull_mode`는 아직 읽지 않는다.
8. **조명은 엔진의 `base.fxgraph`가 그대로 한다.**
   - `base.fxgraph`의 픽셀 단계 체인: `BeginLighting` → `ReprojectLighting`(Lighting) → `TiledLighting` → `DynamicLighting`(Lighting_Calc) → `SpecularIrradienceCube` → `DiffuseIrradienceCube`(Lighting_Final) → `EndLighting`(LightingEnd) → `FullBrightDirectLight`(FogStage).
   - 모든 재질 앞에 이 픽셀 부분을 넣는다. 정점 작업, `PixelInput`, `PixelOutput*`, 모션 벡터는 템플릿 몫이라 뺀다.
   - 매크로: 항상 `OUTPUT_COLOR`, `lighting_disabled`가 없으면 `HAS_LIGHTING`(immo-poe PassMacros). 조명이 꺼진 패스는 `FullBrightDirectLight`가 `albedo + emissive`를 쓴다.
   - 조명 모델: `overriden_lighting_model`이 `SpecGlossPbrMaterial`이면 `GGX`(→ `PBR`, `SUBSURFACE_SCATTERING`), 없으면 Phong. 기본값이 Phong이라는 것은 [추정]이다.
   - `PARTICLE`은 정의하지 않는다. 구형 CPU 파티클 변환(`render_downscale`의 `CpuParticles::LegacyLighting`)만 이것을 켠다.
   - 단계 없는 노드는 첫 소비자의 단계에서 돈다(immo-poe ParticleLinker). 이 규칙이 없으면 `BeginLighting`이 재질 단계보다 먼저 돌아 조명이 0이 된다.
   - 광원: 미리보기의 키/필 라이트를 `dynamic_light_infos`의 방향광 두 개로 준다(그림자 없음).
   - 환경 큐브: 엔진의 `diffuse_cube`/`specular_cube`를 미리보기의 group 0 바인딩 3·4(지역 .env의 큐브)에 선언한다. `cube_brightness` = (env_brightness, 1, 1, 0.3), `direct_light_env_ratio`, `env_map_rotation`(방의 위 -z → 큐브 +y, `cube_dir`과 같은 회전)은 템플릿이 프레임 값으로 채운다.
   - 지역이 없으면 미리보기의 하늘/땅색(`sky_light`)으로 만든 8×8 큐브를 쓴다. 메시 셰이더는 `has_environment()`로 막혀 있어 이 큐브를 읽지 않는다.
   - `environment_ggx_sampler`는 게임 파일 `Art/2DArt/Lookup/environment_ggx.dds`(64×64 G16R16F, R=bias, G=scale)를 재질 텍스처로 불러 묶는다.
   - naga 우회: 비교 샘플링(`SAMPLE_CMPLEVELZERO`)은 텍셀 4개를 읽어 쌍선형 PCF로 흉내 낸다. GI의 `depth_sample` 자기 대입은 뺀다.
   - 결과: 얼음 가시(iceSpikes02)가 빛이 꺼진 뒤에도 조명받은 얼음으로 남는다. 파이어볼 폭발 연기가 보인다. 1000개 재질 중 973개 컴파일(전 968).
9. **블룸은 엔진의 `BuildBloomPass` 순서를 따른다** (immo-poe `BloomChain.cs`가 엔진 코드에서 읽고 클라이언트에서 잰 값).
   - 레벨 0: 그림을 1/4로 박스 평균(`rendertargetscaler.hlsl` `Downsample` AVG_FILTER)하고 `BloomCutoff`를 건다.
   - 레벨 1~5: 앞 레벨의 절반 평균. 레벨마다 `blur.hlsl` `ApplyBlur`를 x, y로 한 번씩(반경 4, exp_mult 0.2, gamma 1).
   - `BloomGather`: 레벨 1~5를 `pow(weight_mult, level)`로 가중해 1/4 크기로 모은다. `ApplyBloom`이 그것을 쌍선형으로 읽어 `colour * original_intensity + bloom`.
   - 컷오프 세기는 `hdr_bloom_intensity`가 아니라 `camera.exposure * 0.3 * bloom_strength`(옵션, 기본 1)다. 엔진은 `hdr_bloom_intensity`를 읽지 않는다.
   - 기본값: `hdr_bloom_cutoff` 0, `hdr_bloom_radius`(weight_mult) 1, `original_intensity` 1. .env 대부분은 이 값을 적지 않는다.
   - `brightpass.hlsl`(saturate 컷오프)과 `gaussianblur.hlsl`은 이 체인에 쓰이지 않는다.
   - 블룸은 화면 픽셀 단위다. 320px 테스트 그림에서는 레벨 5가 몇 픽셀이라 화면 전체가 번진다. `CONE_SCALE=4`로 크게 보면 가시 주변에만 번진다.
10. **sparkhit(번개 적중)에서 확인한 것.**
    - `face_lock`이 렌더 패스가 아니라 이미터에 있는 version 4 파일이 있다(확인한 34개 중 2개). 패스에 없으면 이미터 값을 쓴다(`spec::pass_face_lock`).
    - `EmitVelocityRandom`: 구 전체에서 고르게 뽑은 방향 × 속도 곡선(이미터 위상, ±variance)을 생성 속도에 더한다. CPU 시뮬레이션에 이것이 없어 불꽃이 한 점에 겹쳐 떨어졌다.
    - hitForks의 알파: `ALPHA_ExtraDecay`가 PixelTmp1.y에 감쇠를 쓰고 `LIGHTNING_Main`이 알파에서 뺀다. smoothstep 중심이 uv.y라 번개가 길이 방향으로 드러난다. 처음에 안 보이는 것은 그래프의 의도다.
    - 작은 효과는 `CONE_DISTANCE=300`으로 가까이서 본다.
11. **리본 체인(ball_lightning `bolt_Ribbons`, `group_size` 4).**
    - 한 번 태어날 때 그룹 전체가 태어난다. 멤버는 크기의 배수 슬롯부터 나란히 놓이고 첫 멤버의 수명을 함께 쓴다(`ComputeParticleLifetimeStateBroadcast`).
    - `ChainToTrail`은 그룹당 메시 하나를 그리지 않는다. 각 입자가 자기→다음 멤버 구간을 Hermite 스플라인으로 그리고, 정점은 WorldTransform 단계에서 그래프가 직접 놓는다. 입자당 인스턴스 하나인 기존 그리기 그대로 맞는다.
    - 렌더 그래프 순서: face → render_transform → `render_group_N`(N은 2의 거듭제곱으로 올림). 매크로는 `PARTICLE_GROUP_SIZE:4` 형식이라 `#define 이름 값`으로 바꿔 써야 한다.
    - `particles_data_read`(엔진 `ParticleData`, 112바이트)를 풀이 `advance`에서 쓴다. `UnpackHalf`는 상위 16비트를 읽는다. 플래그는 `velocity.y`의 하위 16비트이고 커스텀 플래그는 0x1000부터다.
    - `Condition_ParticleGroupID`(Min/Max 기본 0)는 멤버 0에 커스텀 플래그를 켠다. ball_lightning에서는 이 플래그 1을 읽는 그래프가 없다.
    - 보이는 차이는 `CUSTOM_Release`에서 온다. CustomData에 이미터 이동 거리를 쌓는다. 그 거리가 `id/(size-1) × lerp(75, 250, hash(group))`를 넘을 때까지 플래그 0이 꺼져 있고, 꺼진 동안 `IsCulledThisFrame`(그 입자를 이번 프레임 그리지 않음, render_default가 읽음)이 켜진다. 공이 날아가며 멤버가 차례로 드러나는 연출이다(아직 미구현).

## 참고한 오픈소스

- [immo0815/immo-poe](https://github.com/immo0815/immo-poe) (MIT, C#)
  - GPU 파티클을 엔진 셰이더로 컴파일해 그린다.
  - 업데이트 상수를 메모리에서 쟀다([PR #186](https://github.com/immo0815/immo-poe/pull/186)).
  - 모든 패스가 `base.fxgraph`에서 시작한다([PR #187](https://github.com/immo0815/immo-poe/pull/187)).
  - `bone_group`으로 본을 찾는다([PR #190](https://github.com/immo0815/immo-poe/pull/190)).
  - face lock과 스케일 잠금은 다루지 않는다.
- [adamthedash/poe_data_tools](https://github.com/adamthedash/poe_data_tools) (MIT/Apache, Rust)
  - `.pet`, `.trl`, `.epk`, `.mat`, `.amd` 등을 파싱한다.
  - `.epk`의 `ChildAttachedObject { from_bones, to_bones }` 등 붙이기 구조가 참고할 만하다.
- [imm0r/PoEformance2](https://github.com/imm0r/PoEformance2) (MIT, C#)
  - `.fxgraph`/`.mat`으로 정적 메시의 색을 계산한다([PR #448](https://github.com/imm0r/PoEformance2/pull/448)).
  - 파티클은 다루지 않는다.
