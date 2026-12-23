# PoE 2 환경 파일과 DAT 연결 구조

기준은 2026-12-23에 확인한 PoE 2 Steam 패치 `1.0.0.5.3`이다. [통합 JSON Schema](spec/environment.schema.json)는 실제 `.env` 파일 1,068개에서 관찰한 구조를 합친 것이다. 게임사가 배포한 명세는 아니며, [DAT 스키마](#dat)는 별도로 관리한다.

## 먼저 확인할 사항

- **특정 지역의 기본 조명**은 `WorldAreas.Environment → Environments.Base_ENVFile`로 찾는다. 예를 들어 `G1_town`은 이 패치에서 `Environments[1350]`을 거쳐 `Metadata/EnvironmentSettings/Gallows/1_town.env`로 이어진다.
- **장비 외형의 기준 조명**은 [EquipmentPreviewScene](#equipment)에서 찾는다. Characters의 환경 검색창에 `microtransactionequipscene`을 입력하면 7개 파일을 비교할 수 있다. 배경 오브젝트 `AOFile`은 별도 에셋이다.
- **모든 환경 탐색**은 파일 인덱스에서 시작한다. `Environments`의 기본·타락 경로만 모으면 설치본의 204개가 빠진다. 반대로 테이블에 적힌 경로가 설치본에 항상 존재하지는 않는다.
- **파일 선택과 렌더링은 별개다.** 1,068개 모두 파싱에 성공했고, 618개가 확산광·반사용 큐브맵 경로를 모두 명시했다. 이 수는 두 DDS의 디코딩 성공 건수가 아니다.

## 파일 형식과 통합 원칙

이번 표본은 모두 `Metadata/EnvironmentSettings/` 아래에 있고 UTF-16LE BOM(`FF FE`)으로 시작했다. 모두 첫 JSON 객체 앞에 별도 헤더가 없었다. 다른 버전에서 헤더가 있을 수 있어 [공통 유틸리티](src/parsers/utils.rs)의 `decode_text_lossy`와 `split_json_body`를 사용한다.

1. 바이트를 디코딩하고 헤더와 JSON 본문을 분리한다. JSON Schema의 입력은 디코딩한 **본문 객체**다.
2. 먼저 표준 JSON으로 파싱한다. 1,066개가 바로 읽혔다. 아래 2개는 객체 마지막 쉼표를 정리한 후 읽혔다. 원본은 그대로 유지한다.
   - `Gallows/Act4_Intermission/P3_3_Boss_Blizzard.env`
   - `Gallows/Leagues/Incursion_Main_AtziriBoss.env`
3. [JSON Schema](spec/environment.schema.json)로 타입과 RGB 배열 길이를 검사한다. 최상위 섹션 16개, 섹션의 직접 필드 175개를 모두 선택적으로 둔다. 부분 환경이나 새 패치의 알 수 없는 키를 보존한다. 숫자의 관측 범위를 강제하거나 누락값을 임의로 채우지 않는다.
4. 원본 값과 렌더러가 계산한 값을 분리한다. 예를 들어 `directional_light.colour`와 `multiplier`를 각각 보관하고 렌더링할 때만 곱한다. 명시적인 `0`, `false`, 빈 문자열, 필드 누락을 구분한다.
5. 에셋 검색은 슬래시를 통일하고 대소문자를 무시한 전체 경로로 한다. 원래 문자열과 JSON 키 이름은 보존한다. `colour`와 `color`, `ground_scroll_speedX`와 `ground_scroll_speedY` 등의 원래 표기를 유지한다.

<a id="dat"></a>
## DAT 스키마와 참조 방향

`%APPDATA%\ggpk-explorer\schema.min.json`의 PoE 2 적용 컬럼과 `tables\1.0.0.5.3`의 보관된 `.datc64.zst`를 함께 확인했다. 행 번호는 0부터 시작하며 패치마다 달라질 수 있다. 구현에서는 [RelationalReader](src/dat/relational.rs)의 이름 기반 조회와 `deref`를 사용한다.

| 테이블 | 행 수 | 환경과의 관계 |
|---|---:|---|
| `WorldAreas` | 558 | `Environment`가 `Environments`를 참조한다. 유효한 참조 551행 중 546행의 기본 경로가 실제 파일과 일치했다. |
| `Environments` | 2,143 | 환경 ID, 기본 파일, 타락 변형, 퀘스트 조건과 전환을 연결한다. |
| `EnvironmentTransitions` | 6 | `Environment[]`가 다시 `Environments`를 참조한다. 순환 참조에 주의한다. |
| `EquipmentPreviewScene` | 7 | 장비 미리보기용 환경과 배경 `.ao`를 연결한다. |
| `LoginAreas` | 6 | `WorldArea`와 `Environment`를 별도 참조한다. 6행 모두 `G1_0_login`, `Gallows/1_0_login.env`를 가리킨다. |
| `RitualRuneTypes` | 14 | `EnvironmentsKey`로 환경을 참조한다. |
| `EnvironmentFootprints` | 180 | `FootstepAudio`, 미확인 `i32`, `AOFile[]`로 구성된다. `Environments` 직접 참조는 없다. |
| `HeistAreas`, `HellscapeFactions` | 각 0 | 스키마에는 환경 참조가 있으나 해당 패치의 보관 데이터에는 행이 없다. |

### Environments

이 패치의 행 크기는 117바이트다. 아래 오프셋은 검증용이며 버전 독립적인 상수로 사용하지 않는다.

| 바이트 오프셋 | 컬럼 | DAT 타입 | 의미와 관측 결과 |
|---:|---|---|---|
| 0 | `Id` | `string` | 고유 환경 식별자 |
| 8 | `Base_ENVFile` | `string` | 기본 `.env` 경로. 빈 값 71행 |
| 16 | `Corrupted_ENVFiles` | `string[]` | 109행에 총 113개 경로 |
| 32 | `QuestFlag1` | `foreignrow[] → QuestFlags` | 비어 있지 않은 행 0개 |
| 48 | `QuestFlag2` | `foreignrow[] → QuestFlags` | 비어 있지 않은 행 3개 |
| 64 | 이름 미확인 | `i32[]` | 비어 있지 않은 행 78개 |
| 80 | `EnvironmentTransitionsKey` | `foreignrow → EnvironmentTransitions` | 103행에서 0~5번 행 참조 |
| 96 | `PreloadGroup` | `foreignrow → PreloadGroups` | 사전 로딩 그룹 |
| 112 | 이름 미확인 | `bool` | 의미 미확인 |
| 113 | 이름 미확인 | `f32` | 의미 미확인 |

기본 경로는 공백을 제외한 고유 경로 1,994개 중 777개가 파일 인덱스와 일치했고, 타락 경로는 104개 중 89개가 일치했다. 두 집합의 공통 파일 2개를 빼면 **864개**다. 하나의 경로에 여러 환경 ID와 지역이 연결될 수 있으므로 역색인은 목록으로 보관한다. 파일이 없는 레코드도 별도 진단 대상으로 남긴다.

`EnvironmentTransitions`의 컬럼 순서는 `Id: string`, `OTFiles: string[]`, 이름 미확인 `i32`, `Environment: foreignrow[]`, 이름 미확인 `string[]`, 이름 미확인 `f32`다. 퀘스트 플래그의 조합 규칙, 전환 우선순위, 타락 변형 선택 조건은 확인되지 않았다. 배열 길이만 보고 일대일 대응을 가정하지 않는다.

`.dgr`에서 역으로 찾을 때는 `Topologies.DGRFile`을 비교하고 해당 행을 `WorldAreas.Topologies[]`에 포함하는 지역을 찾는다. [기존 환경 탐색 코드](src/parsers/env.rs)는 은신처에서 `HASH16`을 우선 사용하고 실패하면 폴더명 기반 후보를 찾는다. [Levels](src/ui/world/levels_page.rs)와 [Hideouts](src/ui/world/hideouts_page.rs)는 지역의 기본 환경 경로를 읽는다.

<a id="equipment"></a>
### EquipmentPreviewScene

`Id: string`, `Environment: foreignrow → Environments`, `AOFile: string`으로 구성된다. 표의 파일명은 실제 DAT의 대소문자를 보존했다. ENV 경로 앞에는 `Metadata/EnvironmentSettings/`, AO 경로 앞에는 `Metadata/Terrain/Doodads/Mtx/`가 붙는다.

| Id | 환경 행 | ENV 파일 | AO 파일 | 노출 | 환경 밝기 |
|---|---:|---|---|---:|---:|
| Act1 | 1712 | `MicrotransactionEquipScene_Act1.env` | `equip_preview_backdrop_act1.ao` | 1.0 | 0.75 |
| Act2 | 1713 | `MicrotransactionEquipScene_Act2.env` | `equip_preview_backdrop_act2.ao` | 1.0 | 0.69998 |
| Act3 | 1714 | `MicrotransactionEquipScene_Act3.env` | `equip_preview_backdrop_act3.ao` | 1.0 | 1.6 |
| Act4 | 1715 | `MicrotransactionEquipScene_Act4.env` | `equip_preview_backdrop_act4.ao` | 1.0 | 0.4 |
| Act5 | 1716 | `MicrotransactionEquipScene_Act5.env` | `equip_preview_backdrop_act5.ao` | 1.0 | 1.2 |
| Act6 | 1717 | `MicrotransactionEquipScene_Act6.env` | `equip_preview_backdrop_act6.ao` | 1.0 | 0.15 |
| Mobile | 1722 | `MicrotransactionEquipScene_PoEM.env` | `equip_preview_backdrop_PoEM.ao` | 1.36099 | 0.0 |

두 수치는 각각 `camera.exposure`와 `environment_mapping.env_brightness`의 원본 값이다. `Mobile`의 밝기 0도 명시된 값이다. 같은 모델을 비교할 때는 카메라와 애니메이션을 고정하고 Act3과 Act6부터 전환해 보면 환경 밝기 차이를 확인하기 쉽다.

## 렌더러별 해석

| 항목 | [캐릭터·NPC / WGPU](src/parsers/env.rs) | [World / OpenGL](src/parsers/world_env.rs) |
|---|---|---|
| JSON 구문 | 공통 파서에서 표준 파싱 실패 시 마지막 쉼표 보정 | 같은 공통 파서 사용 |
| 태양광 | 블록이 없으면 검정, 블록이 있고 색만 없으면 흰색 | 색이 없으면 흰색 |
| `phi`, `theta` 기본값 | 0, 0 | 약 2.35619, 5.49779 라디안 |
| 그림자 기본값 | 꺼짐 | 켜짐 |
| 노출 기본값 | 1.0 | 0.99 |
| 환경 회전 | 수평각과 수직각 | 수평각과 수직각 |
| 추가 해석 | 플레이어 광원, AO 강도, 블룸, DOF, 비와 전역 파티클 | 지면, 오디오, 월드 안개 오브젝트 |

두 파서 모두 광원 방향을 `[sin(phi) × cos(theta), sin(phi) × sin(theta), cos(phi)]`로 구한다. 게임의 위쪽은 −Z다. `env_brightness`의 기본값은 1이고 `direct_light_env_ratio`의 기본값은 0이다. WGPU의 `bloom_intensity()`는 `exposure × 0.3`을 사용한다. 원본 `hdr_bloom_intensity`와 구분한다.

[캐릭터·NPC 선택기](src/ui/content_view/environments.rs)는 전체 경로를 검색하며 두 탭에서 선택을 공유한다. `Auto`는 몬스터 카탈로그의 공통 환경이 있으면 사용하고 없으면 스튜디오 조명을 쓴다. `Studio`는 환경을 해제한다. [조명 로더](src/ui/mesh_preview/lighting.rs)는 두 종류의 큐브맵을 개별 디코딩한다. [WGPU 뷰](src/ui/mesh_preview/wgpu_view.rs)는 두 맵이 모두 있을 때 환경 큐브를 바인딩한다. `GPU`, `-Z up`, `Lit`, `Env`를 확인하고 배경 표시 여부는 `Sky`로 비교한다.

### WGPU 환경 미리보기

캐릭터나 NPC에서 ENV를 고른 뒤 **Environment Inspector**를 펼친다. 변경값은 현재 프리뷰에만 적용한다. **Reset to file**로 원래 값을 복구한다. 장비 프리뷰는 DAT의 환경 참조가 선택한 파일과 일치하면 `AOFile`의 정적 메시를 원점에 배치한다. 배경을 별도로 애니메이션하지 않는다.

- [공통 파서](src/parsers/env.rs)가 헤더와 JSON을 처리한다. [World 설정](src/parsers/world_env.rs)에서 공통 필드를 읽고 캐릭터 조명에 필요한 기본값을 적용한다.
- [최종 합성](src/render/shaders/present.wgsl)은 깊이로 초점과 안개를 계산하고 블룸과 노출을 적용한다. 색 보정은 밝은 부분의 강도를 분리해 3D LUT를 조회한 후 복원한다. 테이블을 읽지 못하면 색 보정을 건너뛴다.
- [구름 그림자](src/render/shaders/shadow_lookup.wgsl)는 World와 같은 `muddle_double.dds`의 알파를 태양 방향으로 투영한다. 비는 절차적으로 그린다. 안개는 화면 깊이에 기반하며 World의 지형 높이와 안개 재질을 이용하는 레이마칭과 차이가 있다. 캐릭터의 전역 `.pet`은 기존 파티클 시뮬레이터에서 루트 본에 연결한다.
- [물과 바람](src/render/shaders/mesh.wgsl)은 물 재질의 법선, 색, 반사율과 바람 그래프의 UV를 조정한다. 굴절이나 식생의 정점 변형은 지원하지 않는다.
- `ggpk-explorer levels poe2 --wgpu`와 `ggpk-explorer hideouts poe2 --wgpu`는 World의 정적 메시와 환경을 WGPU로 그린다. 편집 오버레이, 움직이는 오브젝트, 지역 점광원과 게임 전용 셰이더가 필요하면 기본 OpenGL 창을 사용한다.

## 통합 필드 사전

**파일 수**는 전체 1,068개 중 해당 키가 실제로 기록된 파일 수다. 각 섹션의 제목에 해당 객체를 포함하는 파일 수를 표시한다. **관측값**은 숫자의 최솟값~최댓값, 불리언의 참·거짓 횟수, 문자열의 고유 값 수, 배열의 길이를 나타낸다. 허용 범위나 엔진 기본값과 구분한다.

**파서**는 `양쪽`, `WGPU`, `World`로 구분한다. `—`는 두 Rust 환경 파서 모두 해당 키를 직접 읽지 않는다는 뜻이다. 파서가 읽어도 최종 화면에 반영되는지는 셰이더와 뷰 설정에 따라 달라진다. `RGB`는 숫자 3개 배열이며 색 공간과 0~1 범위를 강제하지 않는다.

### `directional_light` · 태양광 방향, 색과 그림자 (839개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `box_light` | `boolean` | 140 | 참 133, 거짓 7 | — |
| `cam_extra_z` | `number` | 546 | 0.0 ~ 7000.0 | — |
| `cam_far_percent` | `number` | 45 | 0.375 ~ 1.156 | — |
| `cam_max_offset` | `number` | 535 | 0.0 ~ 11000.0 | — |
| `cam_min_offset` | `number` | 541 | -4000.0 ~ 0.0 | — |
| `cam_near_percent` | `number` | 46 | 0.0 ~ 1.0 | — |
| `cinematic_mode` | `boolean` | 16 | 참 14, 거짓 2 | — |
| `colour` | `RGB` | 665 | 길이 3 | 양쪽 |
| `desaturation` | `number` | 18 | 0.0 ~ 5.0 | — |
| `follow_camera_position` | `boolean` | 28 | 참 28, 거짓 0 | — |
| `inherit_player_height` | `boolean` | 29 | 참 0, 거짓 29 | — |
| `multiplier` | `number` | 759 | 0.0 ~ 30.0 | 양쪽 |
| `penumbra_dist` | `number` | 501 | 0.0 ~ 1.0 | — |
| `penumbra_radius` | `number` | 503 | 0.82599 ~ 75.0 | — |
| `phi` | `number` | 606 | -3.14159 ~ 3.14159 | 양쪽 |
| `range_max` | `number` | 119 | 1000.0 ~ 8000.0 | — |
| `range_min` | `number` | 110 | -5000.0 ~ -250.0 | — |
| `shadows_enabled` | `boolean` | 550 | 참 545, 거짓 5 | 양쪽 |
| `size_x` | `number` | 136 | 3500.0 ~ 38000.0 | — |
| `size_y` | `number` | 139 | 2500.0 ~ 19000.0 | — |
| `theta` | `number` | 606 | -3.14159 ~ 6.28318 | 양쪽 |

### `player_light` · 플레이어 주변광 (780개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `colour` | `RGB` | 726 | 길이 3 | WGPU |
| `intensity` | `number` | 463 | 0.0 ~ 3.66661 | WGPU |
| `penumbra` | `number` | 76 | 0.0 ~ 5.0 | — |
| `shadows_enabled` | `boolean` | 18 | 참 0, 거짓 18 | — |

### `environment_mapping` · 환경 큐브맵과 반사 (792개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `diffuse_cube` | `string` | 618 | 고유 206개 | 양쪽 |
| `direct_light_env_ratio` | `number` | 458 | 0.0 ~ 3.0 | 양쪽 |
| `env_brightness` | `number` | 788 | 0.0 ~ 5.0 | 양쪽 |
| `gi_additional_env_light` | `number` | 614 | 0.0 ~ 0.55098 | — |
| `hor_angle` | `number` | 613 | -3.14159 ~ 3.14159 | 양쪽 |
| `solid_specular_attenuation` | `number` | 84 | 0.0 ~ 1.72131 | — |
| `specular_cube` | `string` | 618 | 고유 209개 | 양쪽 |
| `vert_angle` | `number` | 515 | -1.57079 ~ 1.57079 | 양쪽 |
| `water_specular_attenuation` | `number` | 83 | 0.0 ~ 9.10052 | — |

### `camera` · 노출, 회전과 투영 (687개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `exposure` | `number` | 608 | 0.00999 ~ 5.91495 | 양쪽 |
| `far_plane` | `number` | 677 | 2480.0 ~ 237500.0 | — |
| `far_plane_zoomed` | `number` | 108 | 3000.0 ~ 20000.0 | — |
| `near_plane` | `number` | 575 | -10000.0 ~ 400.0 | — |
| `orthographic_scale` | `number` | 13 | 0.12099 ~ 1.0 | — |
| `z_rotation` | `number` | 5 | -1.623 ~ 1.7 | 양쪽 |

### `global_illumination` · 간접광과 차폐 (594개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `ambient_occlusion_power` | `number` | 7 | 1.88399 ~ 3.131 | WGPU |
| `gi_env_occlusion` | `number` | 87 | 0.0 ~ 1.0 | — |
| `gi_multiplier` | `number` | 555 | 0.0 ~ 15.0 | — |
| `gi_self_lighting` | `boolean` | 10 | 참 7, 거짓 3 | — |
| `indirect_light_area` | `number` | 7 | 1.56298 ~ 6.0 | — |
| `indirect_light_rampup` | `number` | 7 | 0.00999 ~ 2.0 | — |
| `thickness_angle` | `number` | 571 | 0.0 ~ 1000.0 | — |
| `use_forced_screenspace_shadows` | `boolean` | 2 | 참 2, 거짓 0 | — |

### `post_transform` · 색 보정 텍스처 (632개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `texture` | `string` | 632 | 고유 194개 | 양쪽 |

### `post_processing` · 블룸과 피사계 심도 (26개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `bloom_cutoff` | `number` | 4 | 0.14 ~ 0.375 | — |
| `bloom_intensity` | `number` | 4 | 0.56497 ~ 1.0 | — |
| `dof_blur_foreground_scale` | `number` | 7 | 0.0 ~ 100.0 | WGPU |
| `dof_blur_scale` | `number` | 7 | 0.0 ~ 47.561 | WGPU |
| `dof_enabled` | `boolean` | 5 | 참 4, 거짓 1 | WGPU |
| `dof_focus_distance` | `number` | 7 | 216.285 ~ 3902.43896 | WGPU |
| `dof_focus_range` | `number` | 7 | 0.0 ~ 1282.44299 | WGPU |
| `dof_transition_background` | `number` | 6 | 583.039 ~ 3594.59399 | WGPU |
| `dof_transition_foreground` | `number` | 6 | 159.011 ~ 5000.0 | WGPU |
| `hdr_bloom_cutoff` | `number` | 6 | 0.0 ~ 1.0 | WGPU |
| `hdr_bloom_intensity` | `number` | 14 | 0.0 ~ 2.0 | — |
| `hdr_bloom_radius` | `number` | 9 | 0.2 ~ 3.0 | WGPU |
| `original_intensity` | `number` | 2 | 0.54299 ~ 1.0 | WGPU |

### `clouds` · 구름 그림자 (699개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `clouds_angle` | `number` | 443 | -3.14 ~ 3.14159 | 양쪽 |
| `clouds_fade_radius` | `number` | 220 | 10.0 ~ 1500.0 | — |
| `clouds_intensity` | `number` | 692 | 0.0 ~ 1.0 | 양쪽 |
| `clouds_midpoint` | `number` | 470 | 0.2 ~ 0.89999 | 양쪽 |
| `clouds_post_fade` | `number` | 431 | 0.0 ~ 1.0 | — |
| `clouds_pre_fade` | `number` | 448 | 0.0 ~ 0.34999 | — |
| `clouds_scale` | `number` | 501 | 0.05 ~ 1.0 | 양쪽 |
| `clouds_sharpness` | `number` | 558 | 0.1 ~ 0.89999 | 양쪽 |
| `clouds_speed` | `number` | 464 | 0.0 ~ 278.0 | 양쪽 |

### `screenspace_fog` · 화면 공간 안개 (676개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `ssf_color` | `RGB` | 609 | 길이 3 | 양쪽 |
| `ssf_color_alpha` | `number` | 661 | 0.0 ~ 20.0 | 양쪽 |
| `ssf_disperse_radius` | `number` | 545 | 0.0 ~ 5000.0 | 양쪽 |
| `ssf_feathering` | `number` | 581 | 0.0 ~ 2.0 | 양쪽 |
| `ssf_layer_count` | `number` | 452 | 0.0 ~ 20.0 | 양쪽 |
| `ssf_thickness` | `number` | 438 | 0.0 ~ 1000.0 | 양쪽 |
| `ssf_turbulence` | `number` | 516 | 0.0 ~ 300.0 | 양쪽 |

### `fog` · 선형·지수 안개 (16개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `exp_fog_colour` | `RGB` | 12 | 길이 3 | — |
| `exp_fog_exponent` | `number` | 6 | 1.39698 ~ 10.06799 | — |
| `exp_fog_height` | `number` | 9 | -2000.0 ~ 485.34201 | — |
| `exp_fog_is_enabled` | `boolean` | 9 | 참 9, 거짓 0 | — |
| `exp_fog_length` | `number` | 9 | 1332.5 ~ 4336.55419 | — |
| `exp_fog_post_cam` | `number` | 7 | 0.0 ~ 0.16798 | — |
| `linear_fog_colour` | `RGB` | 9 | 길이 3 | — |
| `linear_fog_height` | `number` | 7 | -20000.0 ~ 917.25 | — |
| `linear_fog_is_enabled` | `boolean` | 7 | 참 6, 거짓 1 | — |
| `linear_fog_length` | `number` | 7 | 850.0 ~ 20000.0 | — |
| `linear_fog_post_cam` | `number` | 3 | 0.0 ~ 0.39175 | — |

### `area` · 지면, 바람과 지역 효과 (718개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `dust_color` | `RGB` | 525 | 길이 3 | — |
| `global_effects` | `object[]` | 1 | 길이 1 | — |
| `global_particle_effect` | `string` | 6 | 고유 3개 | WGPU |
| `ground_scale` | `number` | 624 | 0.0 ~ 0.01799 | 양쪽 |
| `ground_scroll_height` | `number` | 6 | -50.0 | 양쪽 |
| `ground_scroll_speedX` | `number` | 23 | -0.3 ~ 1.2 | 양쪽 |
| `ground_scroll_speedY` | `number` | 9 | 0.0 ~ 1.2 | 양쪽 |
| `lightning` | `boolean` | 3 | 참 2, 거짓 1 | — |
| `player_environment_ao` | `string` | 561 | 고유 230개 | 양쪽 |
| `player_environment_ao2` | `string` | 12 | 고유 8개 | — |
| `roof_fade_circle_dn` | `number` | 10 | 100.0 ~ 700.0 | — |
| `roof_fade_circle_lr` | `number` | 4 | 250.0 ~ 350.0 | — |
| `roof_fade_circle_up` | `number` | 13 | -10.0 ~ 361.20001 | — |
| `rotate_player_env_ao_with_wind_dir` | `boolean` | 34 | 참 34, 거짓 0 | — |
| `wind_direction_angle` | `number` | 376 | -3.14159 ~ 3.14159 | 양쪽 |
| `wind_intensity` | `number` | 544 | 0.0 ~ 4381.1831 | 양쪽 |

### `water` · 물 표면과 흐름 (373개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `caustics_mult` | `number` | 40 | 0.0 ~ 4.0 | — |
| `directionness` | `number` | 24 | 0.0 ~ 1.0 | — |
| `flow_foam` | `number` | 50 | 0.0 ~ 2.0 | — |
| `flow_intensity` | `number` | 79 | 0.0 ~ 5.0 | — |
| `flow_resolution` | `integer` | 54 | 1 ~ 8 | — |
| `flow_turbulence` | `number` | 49 | 0.0 ~ 2.0 | — |
| `flow_wait_init` | `boolean` | 203 | 참 184, 거짓 19 | — |
| `height_offset` | `number` | 143 | -150.0 ~ 1300.0 | — |
| `open_water_color` | `RGB` | 97 | 길이 3 | 양쪽 |
| `open_water_murkiness` | `number` | 76 | 0.001 ~ 3.0 | 양쪽 |
| `reflectiveness` | `number` | 81 | 0.0 ~ 0.88099 | 양쪽 |
| `refraction_index` | `number` | 41 | 1.0 ~ 4.0 | — |
| `shoreline_offset` | `number` | 60 | -300.0 ~ 520.0 | — |
| `shoreline_resolution` | `integer` | 53 | 1 ~ 4 | — |
| `subsurface_scattering` | `number` | 45 | 0.3 ~ 6.0 | — |
| `swell_angle` | `number` | 9 | -0.00039 ~ 0.00023 | — |
| `swell_height` | `number` | 19 | 0.0 ~ 130.0 | — |
| `swell_intensity` | `number` | 72 | -0.25 ~ 1.41998 | — |
| `swell_period` | `number` | 19 | 0.03257 ~ 0.25 | — |
| `terrain_water_color` | `RGB` | 38 | 길이 3 | — |
| `terrain_water_murkiness` | `number` | 46 | 0.001 ~ 0.6 | — |
| `water_splash_ao` | `string` | 26 | 고유 6개 | — |
| `water_wind_direction_angle` | `number` | 21 | -2.79252 ~ 2.9147 | — |
| `water_wind_intensity` | `number` | 2 | 0.034 ~ 1.0 | — |
| `water_wind_speed` | `number` | 19 | 0.2 ~ 0.5 | — |
| `wind_direction_angle` | `number` | 9 | -3.14159 ~ 0.59341 | — |
| `wind_intensity` | `number` | 3 | 2.0 | — |
| `wind_speed` | `number` | 3 | 0.34999 | — |

### `rain` · 비 (51개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `rain_amount` | `number` | 39 | 0.0 ~ 3.0 | WGPU |
| `rain_dist` | `number` | 17 | 0.0 ~ 0.5 | — |
| `rain_hor_angle` | `number` | 19 | 1.57 ~ 6.28283 | WGPU |
| `rain_intensity` | `number` | 51 | 0.0 ~ 2.0 | WGPU |
| `rain_turbulence` | `number` | 38 | 0.0 ~ 2.0 | — |
| `rain_vert_angle` | `number` | 20 | 0.0 ~ 3.141 | — |

### `ship_motion` · 선박과 카메라의 움직임 (3개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `camera_delay` | `number` | 3 | 0.07998 ~ 0.08 | — |
| `camera_enabled` | `boolean` | 2 | 참 2, 거짓 0 | — |
| `camera_heave_amplitude` | `number` | 3 | 2.5 ~ 15.0 | — |
| `camera_pitch_amplitude` | `number` | 3 | 0.12 ~ 0.5 | — |
| `camera_roll_amplitude` | `number` | 3 | 0.15 ~ 0.8 | — |
| `enabled` | `boolean` | 3 | 참 3, 거짓 0 | — |
| `heave_amplitude` | `number` | 3 | 8.0 ~ 25.0 | — |
| `heave_period` | `number` | 3 | 10.0 ~ 11.0 | — |
| `inertia` | `number` | 3 | 0.35 ~ 0.5 | — |
| `ocean_enabled` | `boolean` | 3 | 참 3, 거짓 0 | — |
| `pitch_period` | `number` | 3 | 11.0 ~ 17.0 | — |
| `roll_period` | `number` | 3 | 13.0 ~ 16.0 | — |
| `secondary_weight` | `number` | 2 | 0.18 | — |

### `effect_spawner` · 효과 생성 (4개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `effect_objects` | `string[]` | 4 | 길이 3 | — |
| `spawn_rate` | `number` | 4 | 0.3 ~ 5.0 | — |

### `audio` · 음악, 환경음과 발소리 (886개 파일)

| 필드 | 타입 | 파일 수 | 관측값 | 파서 |
|---|---|---:|---|---|
| `ambient_bank` | `string` | 221 | 고유 15개 | 양쪽 |
| `ambient_sound` | `string` | 636 | 고유 398개 | 양쪽 |
| `ambient_sound2` | `string` | 15 | 고유 6개 | — |
| `audio_environment_ao` | `string` | 525 | 고유 307개 | — |
| `env_bank_name` | `string` | 348 | 고유 2개 | 양쪽 |
| `env_event_always_enabled` | `boolean` | 1 | 참 1, 거짓 0 | — |
| `env_event_name` | `string` | 715 | 고유 415개 | 양쪽 |
| `footstep_materials` | `object[]` | 511 | 길이 0 ~ 58 | — |
| `music` | `string` | 680 | 고유 391개 | 양쪽 |
| `sound_parameters` | `map<string, number>` | 281 | 키 86종, 값 333개 | — |

### 중첩 객체와 동적 키

| 경로 | 값 구조 | 관찰된 사용 방식 |
|---|---|---|
| `area.global_effects[]` | `{name: string, params: string}` | 1개 원소에서 `SurfaceWater` 관측. `params`는 경로와 수치가 섞인 문자열이다. |
| `audio.footstep_materials[]` | `{material: string, audio_id: string}` | 총 7,655개 원소. 두 필드가 모든 원소에 존재했고 명시적 빈 배열도 77개 있었다. |
| `audio.sound_parameters` | `{[name: string]: number}` | 키가 지역·이벤트마다 달라 사전으로 보관한다. 아래는 이번 패치에서 확인된 키 목록이다. |
| `effect_spawner.effect_objects[]` | `string` | 4개 파일 모두 3개씩 기록했다. 이후 패치의 길이를 3으로 제한하지 않는다. |


- `AggoratBleak`, `Amb_A5_Telescope`, `Amb_BellTower`, `ArastasChurch`, `ArenaBelow`
- `ArenaLumerius_Amb`, `Arena_G6_2`, `Arena_G6_5`, `Arena_Ice_G6_2`, `BeachScene`
- `BeastArena`, `BeastTransition`, `Beast_Heartrate`, `BellTower_BossArena`, `BloodOceanAmb`
- `Bluff_Caves`, `BogWitchFight`, `BossArena_Ambience`, `BossArena_G4_4_2`, `Caravan3DMix`
- `CaravanStop`, `CharacterSelectAct`, `Cisterns_RatSwarm`, `DeliriumHub_Darkness`, `DeliriumSimulacrum`
- `DreamIntro`, `EndgameBeach`, `Entrance_Area_G5_16`, `EnvHeartMute`, `EssieRoom`
- `EstatesIndoor`, `ExpeditionBossArea`, `Footsteps_Reverb`, `FourMusicFade`, `FrostcoreStinger`
- `G4_5_1_Chains`, `G4_5_2_Arena_Entrance`, `G5_6_RareEncounter_Mute`, `G6_6_2_Vista`, `GreenhouseArena`
- `HarbourOnBoat`, `Height_PrecursorTowers`, `HideawaySequence`, `HideoutBird_Top`, `HideoutChaos_BossArena`
- `HinekorasEntrance`, `HinekorasReset`, `InEncounter`, `In_KingsmarchCity`, `Indoors`
- `Indoors_G5_13`, `Indoors_G6_5`, `Indoors_KalguurDungeons`, `Indoors_PrecursorTowers`, `InsideCave`
- `InsideHouse`, `InsideRitualHub`, `InsideRitualHubAmb`, `InsideTemple`, `InsideTempleAudio`
- `InsideTowers`, `IntroSequence_Crux`, `Locusts`, `ManorDescent`, `MapChasm_Water`
- `MapOpen`, `MapUniqueMegalith_Weather`, `Master_Mute`, `MuteSkippedCutscene`, `Occlusion_InsideBuilding`
- `OrianaGarden`, `PrecursorArena`, `Prison_FloodWaves`, `RedValeTransition`, `RooftopsEntrance`
- `SandstormActive`, `ScatterersDevourerAudio`, `Ship_Onboard`, `SinkHoleAudio`, `StabSequence`
- `SwampTower_Apex`, `TavakaiAltRoom`, `TheBeastMute`, `WeatherIntensity_KalguuranShip`, `WhiteBeastBoss`
- `in_water`

## 패치 갱신 시 검증

저장소 루트에서 해당 게임을 열어 설치 경로와 패치를 확인한 뒤 새 출력 폴더를 사용한다. 아래는 PowerShell 예시다.

```powershell
cargo build --release --bin ggpk-explorer
.\target\release\ggpk-explorer.exe export metadata/environmentsettings --poe2 --out target/env-schema-scan
cargo test --bin ggpk-explorer environments_real_data -- --ignored --nocapture
cargo test --bin ggpk-explorer installed_environment_catalog_loads_cube_maps -- --ignored --nocapture
cargo test --bin ggpk-explorer area_colour_tables_real_data -- --ignored --nocapture
cargo test --bin ggpk-explorer an_area_lights_by_its_cube_and_exposure -- --ignored --nocapture
cargo test --bin ggpk-explorer a_world_hideout_draws_with_wgpu -- --ignored --nocapture
```

- [전체 파서 검사](src/parsers/env.rs)와 [카탈로그 검사](src/ui/content_view/environments.rs)의 파일 수를 비교한다. 후자는 모든 파일의 파싱과 적어도 한 환경의 두 큐브맵 로드를 검사한다.
- 새 파일의 키 경로와 타입을 별도로 집계한다. JSON Schema가 추가 속성을 허용하므로 검증 성공만으로 신규 필드가 없다고 결론낼 수 없다. 특히 `audio.sound_parameters`의 동적 키는 고정 필드와 분리한다.
- DAT와 파일 인덱스의 패치를 일치시킨 후 기본·타락 경로의 교집합, 파일 누락, 참조되지 않는 파일 수를 다시 센다. 장비 미리보기는 `Id`로 찾아 외래 키와 경로를 새로 확인한다.
- 이번 패치에서 정규화한 1,068개 본문은 모두 Draft 2020-12 스키마 검증을 통과했다. 런타임에서 이 스키마를 자동 적용하지는 않는다.

관련 문서는 [에셋](AGENTS_ASSETS.md), [레벨](AGENTS_LEVEL.md), [셰이더](AGENTS_SHADER.md)에서 확인할 수 있다.
