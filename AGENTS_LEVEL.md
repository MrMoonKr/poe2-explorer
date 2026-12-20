# PoE 2 레벨 렌더링: 데이터, 에셋, 로딩 과정

레벨(방·지형) 파일이 어디에 있고 서로 어떻게 참조하는지, 탐색기가 이 파일들을 어떤 순서로 읽어 그리는지 정리합니다.
확장자별 개수와 형식은 [AGENTS_ASSETS.md](AGENTS_ASSETS.md)의 "월드(방·지형)" 표에 있습니다.

- 경로 분포는 2026-12-19에 로컬 Steam 설치본 인덱스(파일 5,025,086개, 스트리밍 텍스처 포함)를 `ggpk-explorer export-data --ls <PREFIX>`로 뽑아 셌습니다.
- 파일 내용 예시는 `ggpk-explorer export-data --cat <PATH>`로 읽었습니다.
- CLI 서브커맨드는 `export-data`입니다. 서브커맨드 없이, 또는 모르는 이름으로 실행하면 GUI가 뜹니다.

## 현재 그릴 수 있는 것

| 파일 | 화면 | 코드 |
|---|---|---|
| `.dgr` | 2D 던전 그래프(노드·엣지). "Graph \| 3D" 전환으로 레벨 전체를 3D로 | [parsers/level.rs](src/parsers/level.rs), [ui/level_viewer.rs](src/ui/level_viewer.rs), [ui/hideout_viewer/world.rs](src/ui/hideout_viewer/world.rs) |
| `.arm` | 2D 방 평면도(슬롯, 지면, 두대드, 데칼, 구역, POI) | [parsers/arm.rs](src/parsers/arm.rs), [ui/room_viewer.rs](src/ui/room_viewer.rs) |
| `.hideout` | 3D: 은신처 방 하나를 타일로 채운 지면 | [ui/hideout_viewer.rs](src/ui/hideout_viewer.rs) |
| `.tdt` | 3D: 타일 하나 | [parsers/tdt.rs](src/parsers/tdt.rs), [ui/hideout_viewer.rs](src/ui/hideout_viewer.rs) |
| `.tmd` | 타일 자신의 물체(모델, 두대드) | [parsers/text_formats/tmd.rs](src/parsers/text_formats/tmd.rs), [ui/hideout_viewer.rs](src/ui/hideout_viewer.rs)(`TileObjects`) |

아직 없는 것:

- 레벨 3D의 땅 종류별 블렌딩, 스트리밍, 레이캐스트 풀(`GrassMeshWorld`는 숨김). 아래 "레벨 3D 빌드"의 남은 것을 보세요.
- `.arm` 구역의 3D 배치. 2D 평면도에만 나옵니다. 데칼은 은신처 미리보기에서 지면에 투영합니다(아래 "5. 데칼"). 두대드는 은신처 미리보기에서 지면 위에 정지 모델로 놓습니다(`Hideout::place_doodads`, 자세한 것은 [AGENTS_SHADER.md](AGENTS_SHADER.md)의 3단계).
- `.tgt`를 여러 개 쓰는 조각 타일. `Unbuilt::Pieces`로 건너뛰고 "Left out"에 적습니다. 예: `Prison_Hideout_MetaTile.tdt`(v15, 17×21, `.tgt` 34개)는 헤더 뒤의 하위 타일 기록에 조각 배치를 담는데, 이 인코딩을 아직 모릅니다.
- 지면 머티리얼 블렌딩. `ground.ffx`는 엔진이 실행 중에 만드는 블렌드 아틀라스를 읽으므로 파일만으로는 바로 재현되지 않습니다.

## 에셋 위치

생성기 정의는 `Metadata/Terrain/`, 그래픽은 `Art/Models/Terrain/` 아래에 있습니다.
두 쪽은 파일 안의 따옴표 경로로 이어지고, `Metadata` → `Art`로 넘어가는 지점은 `.tdt`의 `.tgt` 참조입니다.

| 확장자 | 개수 | 주 위치(상위 3단계, 파일 수) |
|---|---|---|
| `dgr` | 1,438 | `metadata/terrain/gallows` 730, `maps` 535, `hideouts` 84, `missions` 45 |
| `arm` | 18,524 | `metadata/terrain/gallows` 10,594, `maps` 6,923, `worldmaps` 586, `hideouts` 106 |
| `tsi` | 612 | `metadata/terrain/gallows` 272, `maps` 206, `hideouts` 62, `missions` 45 |
| `rs` | 553 | `metadata/terrain/gallows` 250, `maps` 178, `hideouts` 55, `missions` 45 |
| `tst` | 519 | `metadata/terrain/gallows` 235, `maps` 168, `hideouts` 52, `missions` 45 |
| `gft` `mtd` `tmo` | 각 약 500 | `tsi`와 같은 폴더들 |
| `tdt` | 30,520 | 지역별: `metadata/terrain/maps` 5,869, `islands` 3,731, `woods` 3,396, `oriath` 3,386 |
| `et` | 1,938 | 지역별(`oriath`, `gallows`, `maps`, `woods`…), 공용 `metadata/terrain/wildcard.et` |
| `gt` | 933 | 지역별(`gallows`, `oriath`, `maps`, `islands`…) |
| `hideout` | 93 | `metadata/terrain/hideouts/*/decoration.hideout` 48, `metadata/terrain/missions` 45 |
| `tgt` | 19,945 | `art/models/terrain` 19,918 |
| `tgm` | 20,506 | `art/models/terrain` 19,603, `art/models/interface` 872 |
| `mat` / `dds` | 16,151 / 27,134 | `art/models/terrain/**/textures/` (지형 폴더 안의 개수) |
| `ao`(두대드) | 25,115 | `metadata/terrain/doodads`, 은신처 장식은 `metadata/terrain/hideoutdecorations` 2,974 |
| `atlas`(데칼) | 72 | `metadata/decals` |

- `art/models/terrain/` 아래 하위 폴더의 파일 수: oriath 26,107, jungle 23,029, islands 22,172, doodads 15,915, desert 15,719, hideout 15,021, maps 14,048, leagues 11,806, woods 9,797.
- 인덱스 목록은 소문자 경로이고, 파일 안 참조는 대소문자가 섞여 있습니다(`Art/Models/...`). 조회는 대소문자를 구분하지 않습니다.

### 예시: `arcaneisle` 은신처

생성기 파일은 은신처 폴더 하나에 모여 있습니다.

```
metadata/terrain/hideouts/arcaneisle/
├─ decoration.hideout            진입점(UTF-8 JSON, hideout_name)
├─ master.tsi                    아래 파일들의 이름
├─ generate.rs                   RoomSet
├─ tiles.tst                     TileSet
├─ random_fill_tiles.gft         FillTiles
├─ materials.mtd                 MaterialsList
├─ material_overrides.tmo        TileMaterialOverrides
├─ subscene_*.tsi/.rs/.tst/...   하위 장면용 한 벌 더
├─ rooms/hideout.arm, hideout_upper.arm, subscene_bottom.arm
├─ graphs/*.dgr
├─ objects/*.ot
└─ tiles/*.tdt, *.tmd, sky_abyss.gt
```

`master.tsi`(version 3)는 폴더 기준의 상대 경로로 나머지를 가리킵니다.

```
StoreyHeight	36
RoomUnitSize	3
OuterGroundType "Metadata/Terrain/Hideouts/ArcaneIsle/Tiles/sky_abyss.gt"
RoomSet			"generate.rs"
FillTiles		"random_fill_tiles.gft"
TileSet			"tiles.tst"
MaterialsList	"materials.mtd"
TileMaterialOverrides   "material_overrides.tmo"
```

타일 하나에서 텍스처까지의 참조:

```
metadata/terrain/hideouts/arcaneisle/tiles/wizard_tower_01.tdt
  tag TowerTop, edge Metadata/Terrain/wildcard.et, ground sky_abyss.gt, Wizard_Tower_01.tmd
  → Art/Models/Terrain/Hideout/ArcaneIsle/Wizard_Tower_01.tgt
      version 3, Size 15 15
      TileMeshRoot "Art/Models/Terrain/Hideout/ArcaneIsle/Wizard_Tower_01"
        → art/models/terrain/hideout/arcaneisle/wizard_tower_01.tgm   (셀 파일 없이 하나)
      NormalMaterials 17
        → Art/Models/Terrain/Hideout/ArcaneIsle/Textures/WoodBeams01c.mat
            → WoodBeams01_colour.dds, WoodBeams01_normal.dds
        → Art/Models/Terrain/General/WoodKit/Textures/Standard/*.mat
        → Art/Models/Terrain/Oriath/Tiles/Slums/Textures/Architecture/*.mat
```

- 머티리얼은 지역 폴더를 넘나듭니다(`General/WoodKit`, `Oriath/Tiles/Slums`). 텍스처는 폴더 단위가 아니라 경로마다 찾아야 합니다.
- 15×15 타일인데 `_c{c}r{r}.tgm` 셀 파일이 없고 `{root}.tgm` 하나만 있습니다. `tgm` v15는 셀 전부를 한 파일에 담습니다.

## 2D 뷰어 로딩

[content_view.rs](src/ui/content_view.rs)가 파일을 텍스트로 디코드해 파싱하고, 결과를 해시별로 `level_cache` / `room_cache`에 `Arc`로 둡니다. 추가 에셋은 읽지 않습니다.

- `.dgr`: [parse_dgr](src/parsers/level.rs)
  - 헤더 `version`, `Size: W H`, `MasterFile:`, `Nodes:`, `Edges:`를 읽고 `Default%` 줄 뒤부터 노드를 읽습니다.
  - version 25는 `Default%` 뒤에 카운터 줄이 하나 더 있고, version 21에는 없습니다.
  - 노드: 좌표 `x y`, tile ref 개수와 목록, 이름(따옴표), 회전(`FR270`, `I`, `(any)` 등)
  - 엣지: `from to`와 `/`가 들어간 첫 따옴표 경로(`.et` 룸셋)
  - 노드 좌표는 `12 + 23·i`입니다. 뷰어는 `CELL_PITCH = 23`으로 나눠 격자에 놓습니다.
- `.arm`: `RoomViewer`가 슬롯 그리드(`k` `f` `s` `o` `n`)를 서브타일 좌표(y가 위로 증가, SW가 왼쪽 아래)로 그립니다. 그 위에 코너 지면(`.gt`), ground override, 구역, 데칼, 두대드, POI를 그립니다. 두대드나 데칼을 클릭하면 그 `.ao` / `.atlas`가 열립니다.

## 3D 빌드(`.hideout`, `.tdt`)

### 스레드와 파일 접근

`ensure_hideout`([content_view.rs](src/ui/content_view.rs))이 하는 일:

1. `std::thread::spawn`으로 빌드를 시작하고, 결과 `Hideout`을 `mpsc` 채널로 돌려받습니다.
2. UI는 `HideoutSlot::Loading`인 동안 50 ms마다 `try_recv`로 확인하고, 그동안 "Placing tiles" 스피너를 보여줍니다.
3. 메시가 수백만 삼각형까지 가므로 최근 두 개만 보관합니다.

빌드 코드는 `Files`의 두 함수로 파일을 읽습니다.

- `one`: `find_file_info_by_path` + `extract_bundle_file_sync`. 파일 하나를 읽고, 이름 스캔으로 폴백합니다.
- `many`: [extract_many](src/bundles/extract.rs). 경로 해시로만 찾고, 번들마다 한 번 압축을 풀며, 번들을 rayon으로 병렬 처리합니다.

### 1. 방과 타일 후보: `Hideout::load` → `room_and_tiles`

1. `.hideout` JSON의 `hideout_name`. 없으면 파일 이름을 씁니다.
2. 같은 폴더의 `master.tsi`에서 `RoomSet`, `TileSet` 값을 찾습니다.
3. `RoomSet`(`.rs`)의 첫 방 `.arm`을 파싱합니다.
4. `TileSet`(`.tst`)에서 시작해 include를 큐로 따라가며 `.tdt` 항목과 가중치를 모읍니다(`seen`으로 중복 방지).
5. 모든 `.tdt`를 `many`로 한 번에 읽고, [read_tile](src/parsers/tdt.rs)로 헤더를 만듭니다.
   - 다른 타일을 복사하는 타일은 base를 최대 4단계까지 따라갑니다.
   - `.tgt`가 비면 base의 그래픽을 씁니다.
   - size가 `[0,0]`이면 base의 tag, size, edge를 씁니다.

`.tdt`를 직접 열면(`Hideout::tile`) 이 단계 없이 타일 하나를 `[0,0]`에 놓습니다.

### 2. 배치: `place`

`.arm`의 `K` 슬롯마다:

1. 후보는 슬롯 tag와 타일 tag가 같은 것(대소문자 무시)입니다.
2. 8가지 `Lie`(미러 여부 × 시계 방향 4회전) 중 크기가 슬롯의 `width×height`에 맞는 것만 봅니다.
3. 네 변의 `.et`를 파일 이름으로 비교해 맞는 변을 셉니다. `wildcard.et`는 무엇과도 맞습니다. 그다음 타일 자신의 모서리 층(`TdtHeader::corners`, 놓인 방향으로 돌림)이 슬롯 모서리 높이와 같은 모양으로 오르는지 봅니다. 점수는 맞는 변 × 2 + 층이 맞으면 1이고, 가장 높은 후보만 남깁니다. 층을 보지 않으면 변이 같은 언덕 타일이 엉뚱한 방향이나 변형으로 놓여, 이웃 타일 사이에 층 높이만큼 틈이 납니다.
4. 남은 타일 중 하나를 (col, row) 해시와 가중치로 고릅니다. 같은 슬롯에서는 항상 같은 결과가 나옵니다.
5. 미러는 미러 없는 Lie가 하나도 없을 때만 씁니다.
6. 슬롯 위치는 `origin`(NE/SE/NW/SW)이 가리키는 모서리 기준이므로, 남서 모서리로 바꿔 둡니다(`corner`).

맞는 타일이 없는 슬롯 수는 `left_out`에 적습니다.

### 3. 메시: `read_cells`, `cells_of`, `lay`, `assemble`

1. 쓰인 타일마다 `.tgt`를 파싱합니다.
   - V1: `tile_mesh` 하나
   - V3: `Size W H`와 `TileMeshRoot`로 `{root}_c{c}r{r}.tgm` 셀 목록을 만듭니다. 셀 (c, r)은 북서 모서리에서 동쪽으로 c−1, 남쪽으로 r 타일 떨어져 있습니다.
2. 모든 셀 경로를 정렬·중복 제거해 `many`로 읽습니다.
3. 없는 `_c1r1.tgm`은 `{root}.tgm`으로 다시 찾습니다. 찾으면 그 타일의 셀 오프셋을 모두 `[0,0]`으로 둡니다(한 파일이 타일 전체를 남서 모서리부터 담음).
4. 각 파일을 `parse_model` → `mesh_preview::extract`로 `MeshData`로 만듭니다(rayon 병렬).
   - `.tgm`은 `mesh_preview::extract_tile`로 풉니다(V8, V9, V15. V15 shape의 `first_index`는 상대값일 때도 절대값일 때도 있습니다).
   - 셀의 주 메시 shape 머티리얼: `.tgt`의 `SubTileMaterialIndices`(셀마다, 남서부터 행 우선)는 (NormalMaterials 번호, 개수) 쌍 목록이고, 셀의 주 메시 shape에 차례로 붙입니다(shape 수 7, 29, 51, 1인 셀로 확인). V1 `.tgt`는 `normal_materials`(머티리얼, 개수)입니다.
   - 지면 shape는 타일셋 `MaterialsList`(`.mtd`)의 기본 그룹(이름 없는 것, 없으면 첫 그룹)의 첫 머티리얼을 받습니다.
   - 같은 메시는 `CellRef`의 키(`tgm|tgt`)로 한 번만 읽습니다. 같은 `.tgm`이라도 `.tgt`가 다르면 머티리얼이 다르기 때문입니다.
5. `lay`가 배치의 회전·미러 행렬과 오프셋(타일 단위 × `WORLD_UNITS_PER_TILE`)을 셀마다 계산합니다.
   - 타일은 자기 모서리의 층을 메시에 직접 모델링합니다. `.tdt`(v14, v15)의 크기 2바이트와 모서리 지면 종류 4개(u32) 뒤의 4바이트가 남서·남동·북동·북서 모서리의 층입니다(`TdtHeader::corners`). 예: `CcM_CcM_01`은 `00 01 01 01`이고, 메시의 동·북 변이 정확히 −125(한 층 위)에 있습니다. 복사 타일은 바탕 타일의 값을 씁니다.
   - 올리는 양 = 슬롯 모서리 높이(`Placement::corners`) − 놓인 방향으로 돌린 타일 자신의 모서리 층. 네 값이 같으면 그만큼 통째로 올리고, 다르면 차이만큼 셀 메시를 쌍선형으로 휘어 사본을 만듭니다(`mesh_preview::lifted`, `Bent`에 캐시). 1_11에서 휘는 셀은 528개 중 26개이고, 모두 기울어진 슬롯에 놓인 평평한 채움 타일입니다.
   - 층 하나 = `StoreyHeight` × 타일/32 월드 단위(`STOREY_UNIT`). 타일 메시로 확인했습니다: woods(16)에서 125, bluff(32)에서 250, Aggorat(10)에서 두 층에 156.
6. 은신처: [assemble](src/ui/mesh_preview.rs)이 모두를 메시 하나로 합칩니다. shape는 (이름, 머티리얼)별로 묶입니다. 레벨은 합치지 않고 인스턴싱합니다(아래 "레벨 3D 빌드").

### 4. 머티리얼과 텍스처(지연 로드)

1. `MeshPreview::show`가 그리면서 아직 없는 머티리얼 경로를 `wanted`에 모읍니다.
2. `ensure_mesh_textures`가 별도 스레드에서 `fetch_mesh_textures`를 돌립니다.
   - `.mat` JSON에서 colour, surface(normal/gloss/AO 패킹), glow(텍스처, 마스크, 색)를 읽습니다.
   - DDS를 디코드합니다. PoE 2는 일부 텍스처를 가장 작은 밉만 든 `.dds.header` 스텁으로만 두므로 그것으로 폴백합니다.
   - opaque 머티리얼은 colour 알파를 255로 채웁니다. shadow-only 머티리얼은 숨깁니다.
3. 결과는 `mesh_textures.cache`에 들어가고 다음 프레임부터 입혀집니다. 처음에는 지오메트리만 보이다가 텍스처가 채워집니다.

### 5. 데칼: `place_decals`

1. `.arm`의 데칼마다 `.atlas`를 한 번씩 읽습니다(`parse_atlas`). 형식: `version 2`, 따옴표 친 머티리얼, `너비 높이`, 그다음 `이름 x y 크기` 줄(정사각 조각).
2. 데칼의 tag와 이름이 같은 조각 중 하나를 데칼 순번 해시로 고릅니다. 같은 방은 항상 같은 조각입니다.
3. 머티리얼 `.mat`에 `ForceMultiply`가 있으면 곱하기, `DisableLighting`이 없으면 빛을 받습니다(`decal_blend`).
4. 상자(`decal_matrix`): 가운데는 (x, y)와 그 자리 지면 높이, 가로세로는 `scale`, 위 축 둘레 회전 `rotation`, 위아래로 `DECAL_DEPTH`(40).
5. 읽지 못한 아틀라스와 tag에 맞는 조각이 없는 데칼 수는 "Left out"에 적습니다.

가정: `scale`은 데칼의 한 변 길이(월드 단위), `rotation`은 라디안입니다. 실제 데이터(데칼이 있는 은신처 7곳, 174개)에서 너비 75~250(중앙값 153, 타일 하나가 250), 회전 -3.05~3.14라서 맞아 보이지만 게임 화면과는 아직 비교하지 않았습니다. 107개가 곱하기, 67개가 빛을 받습니다.

### 6. 빛: `light`

1. `.hideout`의 `hideout_hash`로 `WorldAreas`(`HASH16`) → `Environments` → `Base_ENVFile`을 따라 `.env`를 찾습니다(`parsers::env::environment_path`). 스키마(`Files::schema`)가 없으면 `metadata/environmentsettings/hideout{폴더}.env`, `{폴더}hideout.env`, `{폴더}.env` 순으로 찾습니다.
2. `.env`와 그것이 가리키는 확산·스페큘러 큐브를 읽어 `Hideout::lighting`에 둡니다(`mesh_preview::lighting::Lighting`). 그리는 쪽은 [AGENTS_SHADER.md](AGENTS_SHADER.md)의 7단계에 있습니다.
3. 찾지 못하거나 큐브를 못 읽으면 "Left out"에 적고 미리보기 빛으로 그립니다.

### 레벨 3D 빌드(`.dgr`): `Hideout::level`

[world.rs](src/ui/hideout_viewer/world.rs)가 던전 그래프 하나를 방 여러 개로 조립합니다. 레벨을 여는 데 약 40초 걸립니다(1_11 기준).

1. 키트: `.dgr`의 마스터 파일로 `.tsi`를 읽고(`Kit::read`), 타일셋 폴더, 방 목록(`.rs`), 타일 후보, 층 높이(`StoreyHeight`)와 지면 머티리얼(`Kit::terrain`)을 얻습니다.
2. 빛: `Topologies.DGRFile` → `WorldAreas`(`Topologies`/`TopologiesKeys`) → `Environment` → `Base_ENVFile`(`parsers::env::level_environment_path`). 못 찾으면 폴더 이름으로 찾습니다.
3. 격자: 노드 칸 = `round((x−12)/23)`, y는 북쪽입니다. 엣지는 칸에서 칸으로, 꺾이는 점을 거쳐 그리는 선입니다(원문 "from to 개수 x y …"). 선은 직선 가까이 머무는 4방향 계단으로 칸을 지납니다(`walk`). 테두리 칸에서 끝나는 선은 테두리 밖으로 늘립니다. 칸 간격은 RoomUnitSize − RoomOverlap(7 − 1 = 6) 타일이고, n칸짜리 방은 n·6+1 타일입니다.
4. 높이: 높이를 올리는 선은 데이터에서 찾습니다. 어떤 방의 한 변이 그 선이고 그 변의 두 모서리 높이가 다르면 올리는 선입니다(1_11에서는 `woods_ledge`, `woodscliff_height`). 선의 진행 방향 오른쪽 모서리가 한 층 위이고, 모서리 격자를 따라 BFS로 높이를 퍼뜨립니다.
5. 방 고르기: 방의 루트 슬롯 K가 네 변(S, E, N, W)을 지나는 선과 모서리 높이(SW, SE, NE, NW)를 줍니다.
   - 이름 있는 노드는 그 태그의 방을, 빈 칸은 태그 없는 1×1 방을 맞는 정도로 고릅니다. 변이 맞으면 +2, 틀리면 −3, 상대 모서리 높이가 맞으면 +3, 그래프가 적은 자세면 +1000입니다. 같은 점수 중에서는 가중치와 칸 해시로 고릅니다(`choose`).
   - 그래프의 자세 이름: `R90`은 시계 방향, `F`+`Rk`는 돌린 뒤 거울상 = `Lie{mirrored:true, turns:(4−k)%4}`. 1_11의 이름 있는 노드 8개가 모두 그래프가 적은 자세를 고릅니다.
   - 맞는 방이 없는 칸 수는 "Left out"에 적습니다.
6. 겹침: 이웃 방은 한 타일씩 겹칩니다. 타일 자리는 먼저 놓인 방의 것이고, 다른 방이 가진 자리의 타일·두대드·데칼은 건너뜁니다.
7. 방마다(`build_rooms` → `Builder::arm`): 임시 `Hideout`에서 은신처와 같은 `place` → `read_cells` → `lay`를 하고, 높이를 위해 임시 지면을 합친 뒤 두대드(`stand_doodads`)와 데칼(`lay_decals`)을 월드 행렬로 옮겨 놓습니다.
8. 채움(`FillTiles`의 `.gft`): 섹션은 지면 종류(`.gt`의 이름 필드) 이름이고(`default`, `WoodsCliff`, `Graves` …), 줄마다 가중치와 `.tdt`(`Kit::fills`) 또는 `.arm` 채움 방(`Kit::fill_rooms`, `FillRoom`)입니다. 채움 타일은 후보 목록 끝에 `FILL_TAG`를 달고 붙이므로 일반 슬롯은 고르지 않습니다.
   - 섹션 고르기(`fill_section`, `Builder::section_of`): 이름 있는 `F` 슬롯은 그 이름입니다. `forcedblank`는 `default`의 `Blank*` 타일만 쓰고 채움 방은 놓지 않습니다(1_11 `Entrance_Graveyard`의 3×3, 그 위에 기다리는 영혼 사슴이 섭니다). `s` 슬롯과 이름 없는 `F`는 이웃 K 슬롯 모서리의 지면 `.gt` 이름입니다. 그 섹션이 `.gft`에 없으면 `default`입니다.
   - 채움 방(`fill_with_rooms`): 남서부터 자리마다 섹션의 타일 가중치 합 + 방 가중치로 굴려 방이 나오면, 남서 모서리를 그 자리에 두고 이름에 적힌 회전(없으면 8가지) 중 발자국이 모두 빈 자리이고 한 층에 서는 것으로 놓습니다. 한 층은 발자국 둘레의 알려진 모서리 높이가 모두 같다는 뜻입니다. 나머지 자리는 타일(`fill`)로 덮습니다. 채움 방은 방처럼 짓되(`Builder::fill_room`) 부모 방의 행렬에 자기 회전과 자리를 곱해 놓고, 그 안의 `s`/`F`는 타일만 씁니다. 두대드·데칼도 함께 놓입니다.
   - void 칸과 바깥(`Builder::outside`): 방이 갖지 않은 모든 타일 자리를, 방 범위에서 `OuterBufferSize`(1_11은 7) 타일 바깥까지 덮습니다. 그래프 격자 안(void 칸)은 가장 가까운 방 모서리의 지면 섹션이고, 격자 밖은 `OuterGroundType`의 섹션(`WoodsCliff`)입니다. 높이는 가장 가까운 방의 층입니다(BFS). 타일은 남서부터 놓고, 방 자리를 밟지 않게 뒤로 밀며, 다른 채움 타일과는 달리 안 될 때만 겹칩니다(`fill`).
   - 은신처(`Hideout::load` → `fill_hideout`): 방 하나에 같은 `fill_slots`를 씁니다. 채움 타일은 방의 배치에 더하고, 채움 방은 따로 지어 그 조각(`Part`)을 방 지면에 합칩니다(`build`의 `extra`). 채움 방의 두대드·데칼은 채움 방 자신의 지면(`FillBuilt::ground`, 채움 방 단위)에서 높이를 찾은 뒤 방으로 옮깁니다. 93개 은신처 전체가 계속 빌드되고(87개 지면, 93개 환경), 삼각형 103.54M → 103.89M, 두대드 4838 → 4863, 데칼 174 → 180입니다. Entombed 은신처(`arenagraveyardtrio`)는 타일 201개와 채움 방 9개(교회 폐허, 무덤)로 투기장 둘레의 빈 땅이 채워집니다.
   - 결과: 1_11(huntinggroundse_n)은 채움 타일 328개, 채움 방 0개입니다(방 세트의 `s` 방이 이 그래프에 안 놓이고 void 4칸은 절벽 옆이라 `WoodsCliff`). 1_7 graveyard_e_n은 타일 2047개, 채움 방 124개, 두대드가 311 → 916개입니다. 비어 있던 풀밭에 무덤, 마른 나무, 묘 담장이 섭니다.
9. 타일 자신의 물체(`.tmd`, `TileObjects::stand`): 타일 메시 루트(`.tgt`의 `TileMeshRoot` 또는 `tile_mesh`) 옆의 `.tmd`와 `.tdt` 옆의 `.tmd`를 읽습니다. 텍스트 `version 8`만 읽습니다(표본 337개 중 310개). `Metadata` 쪽 일부의 바이너리 5/6판은 읽지 않습니다.
   - 줄: 서브타일 x y(타일 밖이면 음수), 정확한 자리 여부, [자리 x y], 높이(위가 음수), 각도, 사원수 x y z w, 플래그, 스케일, `.ao`, 이름, `.fmt`, 스텁, [숫자]. 모델은 `.ao`, 없으면 `.fmt`입니다. 스텁이 `Invisible`인 물체(걷기 막이 등)는 그리지 않습니다.
   - 놓기(`object_matrix`): 물체 자신의 회전·스케일·자리 → 타일의 자세(`Lie::transform`)와 슬롯 자리 → 셀과 같은 높이 올림(슬롯 모서리 − 타일 모서리, 다르면 쌍선형) → 방의 월드 행렬. 레벨 방, 채움 타일, 바깥 채움, 은신처 방, 은신처 채움 방 모두에 씁니다.
   - 타일 지면 메시에는 이 물체가 설 자리가 뚫려 있습니다. 예: `forest_church_ruin_scatter_v03_01`의 지면은 13.9%가 비어 있고, `.tmd`의 `FCRscatteredruins09.fmt`(높이 약 636의 폐허 벽)가 그 자리를 덮습니다. 이것을 놓지 않으면 Entombed 채움 땅에 구멍이 보였습니다.
   - 결과: 93개 은신처의 두대드가 4863 → 약 1.1만 개, 1_11 91 → 92, 1_7 graveyard 916 → 939입니다. 1_11 빌드는 41 → 43초입니다(타일 종류마다 `.tgt`를 한 번 읽고 `.tmd`는 한 번에 가져옵니다).
10. 그리기: 셀 메시는 이름별로 모아 `ground_sets`(`DoodadSet`: `Arc` 메시와 사본 행렬)로 인스턴싱합니다. `ground`는 범위만 잡는 빈 메시(`mesh_preview::span`)입니다. 화면 밖 사본은 CPU에서 거릅니다([AGENTS_SHADER.md](AGENTS_SHADER.md)의 8단계).
11. 땅 그래프(`/GroundGraphs/` 부모) 머티리얼은 위에서 월드 xy / 250으로 텍스처를 깝니다(`Shading::ground_repeat`).

추측과 남은 것:

- 땅 종류별 블렌딩이 없어 지면은 기본 머티리얼 하나입니다. 레이캐스트 풀(`grassmeshworld.fxgraph`)은 숨깁니다(`is_unseen`).
- bluff의 `Abyss_Streambank` 타일은 모서리 층 1이 메시에서 250 아래에 있습니다(다른 타일셋은 위). 물가 타일만의 규칙인지 아직 모릅니다.
- 채움 섹션을 이웃 모서리의 지면으로 고르는 것, `s` 슬롯을 지면 섹션 채움으로 읽는 것, 채움 방을 자리마다 가중치로 굴리는 것은 데이터에서 짐작한 규칙입니다.
- 6_5 Countess의 `CountessUpperGround` 채움 방은 어느 방 모서리 지면에도 없어 놓이지 않습니다. 이 레벨은 방 세트가 맞지 않아(노드 "graph") 원래 구멍이 많습니다.
- Darkwood 은신처는 검은 상자들로 덮여 보입니다. `.tmd` 이전 커밋에서도 같아 다른 원인입니다(아직 모름).
- 1_7의 밝은 초록 사각형은 채움과 무관하게 전부터 있던 방 타일 머티리얼입니다.

### 실데이터 확인

레벨 하나:

```
cargo test --release a_real_level_lays_out -- --ignored --nocapture
cargo test --release a_real_level_draws -- --ignored --nocapture
```

`a_real_level_lays_out`은 `.tsi` 항목, 올리는 선, 이름 있는 노드의 고른 자세와 그래프 자세, 칸 지도("row" 줄)를 출력합니다. `a_real_level_draws`는 레벨을 그려 `%TEMP%\ggpk_wgpu_level_area.png`로 남깁니다. 환경 변수: `LEVEL`(기본 `metadata/terrain/gallows/act1/1_11/graphs/huntinggroundse_n.dgr`), `AT`(범위 안 비율 "x,y"), `YAW`, `PITCH`, `ZOOM`, `OCCLUSION`.

은신처 전체:

```
cargo test --release hideouts_real_data -- --ignored --nocapture
```

설정된 설치본의 `.hideout`을 모두 빌드해 은신처마다 슬롯 수, 삼각형 수, 두대드·데칼 수, 시간, "Left out"을 출력하고, 끝에 데칼 너비·회전 분포와 `.env`를 찾은 은신처 수를 출력합니다(2026-12-19: 93개 모두, 큐브 둘까지). 90% 이상이 지면을 그려야 통과합니다.
