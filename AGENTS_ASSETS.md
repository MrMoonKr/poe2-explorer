# PoE 2 에셋 종류 (확장자별)

PoE 2 번들 인덱스(`_.index.bin`)에 들어 있는 파일을 종류와 확장자별로 정리합니다.
기준은 패치 1.0.0.5.3(2026-12-18)입니다. 받는 방법은 [AGENTS_CDN.md](AGENTS_CDN.md)에 있습니다.

- 숫자는 `.cache/cdn/poe2/1.0.0.5.3/assets.json`(파일 4,915,200개)에서 셌습니다.
- 크기는 압축을 푼 크기이고 단위는 GB(10^9)입니다.
  파일 크기의 합은 169.1 GB로, 번들 크기의 합(151.6 GB)보다 큽니다. 여러 파일이 번들 안의 같은 바이트를 가리키기 때문으로 보입니다.
- 종류는 대체로 [src/ui/file_kind.rs](src/ui/file_kind.rs)의 분류를 따릅니다.
- `metadata/` 아래 텍스트 형식은 대부분 UTF-16LE 텍스트이고, 맨 앞에 `version N` 줄이 있습니다.
- "뷰어" 열은 탐색기에서 그 파일을 열었을 때 보이는 전용 화면입니다. 비어 있으면 텍스트나 hex로 보입니다.

## 한눈에 보기

| 종류 | 파일 수 | 크기 | 주요 확장자 |
|---|---|---|---|
| 셰이더 캐시 | 3,866,094 | 91.2 GB | `shadercache*/` (확장자 없음) |
| 모델 | 245,333 | 50.0 GB | `tgm` `smd` `fmt` `ast` `sm` |
| 텍스처 | 217,567 | 15.1 GB | `dds` `dds.header` |
| 머티리얼·이펙트 | 314,776 | 6.0 GB | `mat` `pet` `fxgraph` `trl` |
| 오디오 | 68,973 | 3.2 GB | `ogg` |
| 데이터 테이블 | 7,809 | 2.6 GB | `datc64` `datcl64` `csd` |
| 월드(방·지형) | 81,578 | 0.5 GB | `arm` `tdt` `tgt` |
| 게임 오브젝트 | 109,254 | 0.4 GB | `ao` `ot` `epk` |
| 텍스트·셰이더 소스 | 408 | 0.01 GB | `hlsl` `ui` `txt` |

- 셰이더 캐시가 파일 수의 79%, 크기의 54%를 차지합니다. 게임 데이터만 필요하면 빼고 받습니다([AGENTS_CDN_USELESS.md](AGENTS_CDN_USELESS.md)).
- 모델 크기의 대부분(33.5 GB)은 지형 타일 메시 `tgm`입니다.

## 셰이더 캐시

경로가 `shadercache<플랫폼>/<해시>` 형식이고 확장자가 없습니다. 탐색기의 테이블 판별에서도 제외합니다(`is_table`).

| 최상위 폴더 | 플랫폼 | 파일 수 | 크기 |
|---|---|---|---|
| `shadercachevulkan/` | Vulkan | 644,158 | 27.3 GB |
| `shadercachemetal/` | macOS | 652,426 | 16.2 GB |
| `shadercached3d11/` | DirectX 11 | 644,149 | 14.0 GB |
| `shadercached3d12_xs/` | Xbox Series (CDN에 없음) | 644,158 | 13.0 GB |
| `shadercached3d12/` | DirectX 12 | 644,158 | 10.9 GB |
| `shadercacheagc/` | PS5 (CDN에 없음) | 637,045 | 9.8 GB |

- 이 밖에 `cachedhlslshaders/<플랫폼>/<해시>`(확장자 없음) 3,260개, 36.6 MB가 있습니다.

## 텍스처

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `dds` | 54,208 | 14.8 GB | DDS 텍스처(전체 해상도로 메인 인덱스에 들어 있는 것) | 이미지 |
| `dds.header` | 163,293 | 0.27 GB | 스트리밍 텍스처의 스텁(약 1.5 KB, 가장 작은 밉만) | 이미지 |
| `bmp` | 46 | 2.4 MB | 커서 등 | 이미지 |
| `png` / `jpg` | 18 / 2 | 2.7 MB | 룩업 마스크, 설치 프로그램 배경 | 이미지 |

- 전체 해상도 텍스처는 메인 인덱스에 없고 `_.index.high.bin` / `_.index.low.bin`에 있습니다.
  앱은 스텁 경로에서 `.header`를 뗀 이름으로 짝을 맞춥니다([AGENTS_CDN.md](AGENTS_CDN.md)의 "고해상도 텍스처").
- 메인 인덱스의 텍스처 스텁 163,293개 중 1.0.0.5.3에서 짝이 맞은 것은 109,886개입니다.

## 모델

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `tgm` | 20,506 | 33.5 GB | 지형 타일 메시(주 메시 + 지면 메시) | 3D 미리보기 |
| `smd` | 35,115 | 7.7 GB | 스킨드 메시 데이터 | 3D 미리보기 |
| `fmt` | 33,175 | 6.5 GB | 고정(스태틱) 메시 | 3D 미리보기 |
| `ast` | 19,903 | 2.1 GB | 스켈레톤: 본 계층, 조명, 애니메이션 트랙 | 3D 미리보기 |
| `sm` | 35,295 | 31 MB | `smd`를 감싸는 텍스트: 셰이프별 `mat`, 바운딩 박스, 본 그룹 | 스킨드 메시 |
| `amd` | 19,573 | 35 MB | 애니메이션 메타데이터: 단계, 타이밍 곡선, 본 회전 | 구조화 텍스트 |
| `tmd` | 13,476 | 44 MB | UTF-16 텍스트 | 링크 텍스트 |
| `smd.header` / `fmt.header` | 35,115 / 33,175 | 57 MB | 메시마다 하나씩 있는 헤더. `dds.header`처럼 스트리밍 스텁으로 보임(확인 안 함) | |

- `fmt`(v9+), `tgm`(v9+), `smd`(v3+)는 같은 `DOLm` 지오메트리 블록을 씁니다([src/parsers/model/dolm.rs](src/parsers/model/dolm.rs)).
- 레이아웃은 poe_data_tools에서 옮겼습니다([src/parsers/model/](src/parsers/model/)).

## 머티리얼·이펙트

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `mat` | 251,630 | 4.4 GB | 머티리얼. `version` 줄 뒤가 JSON. 쓰는 텍스처와 fxgraph 인스턴스 | 머티리얼 |
| `pet` | 42,464 | 0.81 GB | 파티클 이미터(JSON 또는 키워드 형식) | 곡선 / 이펙트 |
| `fxgraph` | 13,149 | 0.72 GB | 셰이더 노드 그래프 | fxgraph |
| `trl` | 6,500 | 32 MB | 트레일. 키워드 형식 곡선 | 곡선 |
| `atl` | 1,005 | 62 MB | 애니메이션 타임라인: 애니메이션별 클라이언트 이벤트(이펙트·사운드) | 타임라인 |
| `ffx` | 28 | 2.8 MB | 렌더러 셰이더 소스(`shaders/renderer/`) | 텍스트 |

- 이펙트를 본 그룹에 붙이는 팩은 `epk`입니다(게임 오브젝트 참고).
- `data/mat_table.dat`는 이름과 달리 DAT 테이블이 아닙니다. 셰이더 재컴파일을 줄이는 머티리얼 표입니다([src/parsers/mat_table.rs](src/parsers/mat_table.rs)).

## 게임 오브젝트

GGG의 오브젝트 정의 DSL입니다. `version`/`extends` 헤더 뒤에 이름 붙은 컴포넌트 블록(`key = value`)이 옵니다([src/parsers/object_dsl.rs](src/parsers/object_dsl.rs)).

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `ao` | 86,423 | 414 MB | 애니메이션 오브젝트(몬스터, 캐릭터, 두대드 등) | 오브젝트 / 애니메이션 오브젝트 |
| `ot` | 10,397 | 16 MB | 오브젝트 타입 | 오브젝트 |
| `epk` | 9,901 | 7.9 MB | 이펙트 팩: `pet`/`trl`을 본 그룹에 붙임 | 오브젝트 |
| `act` | 2,224 | 7.1 MB | 액션 | 오브젝트 |
| `it` | 309 | 0.1 MB | 아이템 정의(`metadata/items/`) | 오브젝트 |

- PoE 1에 있던 `aoc`/`otc`(클라이언트 쪽 절반)는 PoE 2 1.0.0.5.3 인덱스에 없습니다.

## 데이터 테이블

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `datc64` | 3,475 | 1.05 GB | DAT 테이블(64비트) | 테이블 |
| `datcl64` | 3,475 | 1.47 GB | `datc64`과 이름이 같은 짝. 모든 `datc64` 옆에 하나씩 있음 | 테이블 |
| `dat` | 2 | 12 MB | `data/balance/languages.dat`, `data/mat_table.dat`(테이블 아님) | |
| `csd` | 849 | 69 MB | 스탯 설명(`data/statdescriptions/`). `include`로 다른 `csd`를 불러옴 | 스탯 설명 |
| `psg` | 6 | 0.3 MB | 패시브 스킬 그래프 | |
| `pjd` | 1 | 0.1 MB | `data/passivejeweldistancelist.pjd` | |
| `slg` | 1 | 0.0 MB | `metadata/sentinel/sentinellinksgraph.slg` | |

- 두 형식 모두 `data/balance/`에 1,105개씩, 언어 폴더 11개(`data/balance/<언어>/`, `korean` 포함)에 237개씩 있습니다.
- 테이블 스키마와 읽기는 [src/dat/](src/dat/)에 있습니다.

## 월드(방·지형)

레벨 생성기가 쓰는 파일입니다. 대부분 `metadata/terrain/` 아래에 있고, 서로 경로로 참조합니다.

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `tdt` | 30,520 | 102 MB | 타일 데이터: 타일의 `tgt`, 태그, 크기 | 3D 타일 |
| `tgt` | 19,945 | 51 MB | 타일 그래픽: `tgm` 메시, 지면 마스크, 서브타일별 머티리얼 | 구조화 텍스트 |
| `arm` | 18,524 | 271 MB | 방 레이아웃: 타일 슬롯 그리드, 두대드, 데칼, 구역 | 방 |
| `et` | 1,938 | 0.6 MB | 엣지 타입: 엣지가 가르는 두 `gt` | 구조화 텍스트 |
| `mtp` | 1,887 | 7.3 MB | `minimap/` 아래 파일 | |
| `dgr` | 1,438 | 7.6 MB | 던전 그래프: 방 노드와 연결 | 레벨 |
| `env` | 1,068 | 5.2 MB | 환경 설정(`metadata/environmentsettings/`). `version` 줄 뒤가 JSON | 구조화 텍스트 |
| `gt` | 933 | 0.1 MB | 지면 타입: 이름, 이동 가능 여부, 지면 머티리얼 | 구조화 텍스트 |
| `tsi` | 612 | 0.5 MB | 타일셋 인덱스: 레벨의 다른 생성기 파일 이름 | 구조화 텍스트 |
| `rs` | 553 | 2.7 MB | 룸셋: 생성기가 고르는 `arm`과 허용 회전 | 구조화 텍스트 |
| `tmo` | 523 | 18 MB | 타일 머티리얼 교체: `mat` 쌍 | 구조화 텍스트 |
| `tst` | 519 | 9.5 MB | 타일셋: 포함할 `tst`와 배치할 `tdt` | 구조화 텍스트 |
| `mtd` | 508 | 2.0 MB | 지면 타입별 `mat` 목록과 블렌드 가중치 | 구조화 텍스트 |
| `gft` | 507 | 1.2 MB | 랜덤 채우기 타일: 지면 타입별 `tdt`/`arm` | 구조화 텍스트 |
| `ecf` | 338 | 0.8 MB | 엣지 조합: 타일 모서리에서 만날 수 있는 `et` | 구조화 텍스트 |
| `cht` | 312 | 0.2 MB | 상자 스폰 | 구조화 텍스트 |
| `ddt` | 273 | 0.5 MB | 두대드 배치: 가중치가 붙은 `ao` | 구조화 텍스트 |
| `clt` | 260 | 0.1 MB | 크리터 스폰 | 구조화 텍스트 |
| `toy` | 243 | 0.3 MB | 타일 오버레이: 가중치가 붙은 `arm` | 구조화 텍스트 |
| `dlp` | 224 | 0.6 MB | 두대드 레이어 프리셋: 흩뿌릴 `fmt` 모델 | 구조화 텍스트 |
| `dct` | 197 | 0.1 MB | 데칼 배치 | 구조화 텍스트 |
| `tgr` | 145 | 0.9 MB | 지형 그래프(`graphs/`) | 링크 텍스트 |
| `hideout` | 93 | 1.0 MB | 은신처 장식(`decoration.hideout`) | 은신처 3D |
| `fgp` | 18 | 0.1 MB | 파일 그룹(`filegroups.fgp`). `file_kind.rs`는 머티리얼로 분류 | 링크 텍스트 |

- 파서는 [src/parsers/text_formats/](src/parsers/text_formats/), `arm`/`dgr`/`tdt`는 [src/parsers/](src/parsers/)에 있습니다.
- `gcf`(지면 조합) 파서도 있지만 1.0.0.5.3 인덱스에는 `gcf` 파일이 없습니다.

## 오디오

| 확장자 | 파일 수 | 크기 | 내용 | 뷰어 |
|---|---|---|---|---|
| `ogg` | 68,841 | 3.09 GB | 대사·효과음(`audio/`) | 재생 |
| `wav` | 132 | 61 MB | 일부 NPC 대사 | 재생 |

- FMOD `.bank` 파서가 있지만([src/parsers/fmod_bank.rs](src/parsers/fmod_bank.rs)), 1.0.0.5.3 메인 인덱스에는 `.bank` 파일이 없습니다. 영상(`bk2`, `mp4`)도 없습니다.

## 텍스트·셰이더 소스·기타

| 확장자 | 파일 수 | 크기 | 내용 |
|---|---|---|---|
| `hlsl` / `h` / `inc` | 145 / 23 / 2 | 1.5 MB | 셰이더 소스(`shaders/`) |
| `ui` | 128 | 1.4 MB | UI 레이아웃(`metadata/ui/`) |
| `atlas` | 76 | 작음 | `metadata/decals/` 아래 파일 |
| `geal` | 115 | 0.2 MB | `metadata/monsters/` 아래 UTF-16 텍스트 |
| `ttf` | 28 | 75 MB | 글꼴(`art/2dart/fonts/`) |
| `xml` | 19 | 0.3 MB | UI 설정 |
| `txt` | 10 | 10.5 MB | `art/uiimages1.txt` 등 |
| `json` | 4 | 0.2 MB | `metadata/alternateskillgraphs/`의 패시브 그래프 |
| `filter` | 1 | 작음 | 기본 아이템 필터 |
| `bin` | 1 | 0.3 MB | 지형 레벨 데이터 하나 |
| 경로 없음 | 3 | 작음 | 인덱스에서 경로를 찾지 못한 항목 |

## 파일 포맷 요약

탐색기의 파서를 기준으로, 각 형식이 어떻게 생겼는지 요약합니다. 필드 이름과 순서는 링크한 코드가 정본입니다.
바이너리 형식은 ImHex 패턴으로도 확인할 수 있습니다([spec/README.md](spec/README.md)).

- 바이너리는 모두 리틀 엔디언입니다.
- 텍스트 형식은 BOM이 붙은 UTF-16LE이고(`.hideout`은 UTF-8 JSON), 대부분 `version N` 줄로 시작합니다. 다른 파일은 따옴표로 묶은 경로로 참조합니다.
- 표의 "v"는 각 파일 맨 앞의 버전 값입니다. 버전에 따라 레이아웃이 다른 형식은 파서가 버전별로 나눠 읽습니다.

### 컨테이너: 번들과 인덱스

| 파일 | 구조 | 코드 |
|---|---|---|
| `*.bundle.bin` | 60바이트 헤더(압축 해제 크기, 페이로드 크기, 블록 수, 청크 크기 등) → 블록별 압축 크기 `u32[]` → Oodle(ooz) 압축 블록들. 블록을 차례로 풀어 이으면 원본이 됨 | [src/bundles/bundle.rs](src/bundles/bundle.rs) |
| `_.index.bin` | 파일 전체가 번들 형식(압축됨). 풀면 번들 목록(`i32` 개수, 항목마다 `i32` 길이 + 이름 + `u32` 크기) → 파일 목록(`u64` 경로 해시, `u32` 번들 번호, `u32` 오프셋, `u32` 크기) → 디렉터리 목록(`u64` 해시, `u32` 오프셋/크기/재귀 크기) → 경로 정보가 든 번들 | [src/bundles/index.rs](src/bundles/index.rs) |
| `_.index.high.bin` / `_.index.low.bin` | 번들 목록과 파일 목록만 있고 경로는 없음 | 같은 파일의 `read_streamed_index` |

- 경로 해시는 루트 디렉터리 해시로 판별합니다. `0xF42A94E69CFF42FE`이면 Murmur64A, `0x07E47507B4A92E53`이면 FNV-1a입니다.

### 텍스처

| 형식 | 구조 | 코드 |
|---|---|---|
| `dds` | 표준 DDS. 앞에 몇 바이트 접두사가 붙은 파일이 있어서, 처음 64바이트 안에서 `DDS ` 매직을 찾아 그 위치부터 읽음 | [src/pob_tree/dds.rs](src/pob_tree/dds.rs) |
| `dds.header` | 짧은 스트리밍 접두사 + DDS 헤더 + 가장 작은 밉들. 큰 밉은 스트리밍 인덱스의 같은 이름 파일에 있음 | [src/ui/content_view.rs](src/ui/content_view.rs)의 `dds_payload` |

### 메시 공통: DOLm 블록

`fmt`(v9+), `tgm`(v9+), `smd`(v3+)는 지오메트리를 같은 `DOLm` 블록에 담습니다([src/parsers/model/dolm.rs](src/parsers/model/dolm.rs)).

```
"DOLm"  u16 format  u8 lod_count  u16 shape_count  u32 vertex_format
[u32 triangles, u32 vertices] × lod_count
LOD마다: shape 범위 [u32 start, u32 count] × shape_count
        인덱스 (정점이 65,536개 미만이면 u16, 아니면 u32) × triangles×3
        정점 × vertices
        (format 5+) shape별 36바이트(vertex_format bit 6일 때), u32 n + 8바이트 × n
        (format 6+) f32 표면적
```

정점은 `f32×3` 위치, `i8×4` 노멀, `i8×4` 탄젠트 뒤에 `vertex_format` 비트에 따라 다음 값이 붙습니다.

| 비트 | 추가 필드 |
|---|---|
| 3 | UV0 `f16×2` |
| 2 | 스킨 본 `u8×4` + 가중치 `u8×4` |
| 1 | 스킨 추가 값 `u8×4` |
| 0 | UV1 `f16×2` |
| 6 | 추가 `u8×4` |

### 모델

| 형식 | 구조 | 코드 |
|---|---|---|
| `fmt` | `u8` v, shape 수, 하위 구성 수, 바운딩 박스 `f32×6`. v9+는 DOLm, v8 이하는 자체 정점 버퍼. 그 뒤 shape마다 이름과 머티리얼(UTF-16 문자열 테이블 오프셋), 하위 구성, 버전별 폭의 추가 레코드, 맨 끝에 문자열 테이블 | [fmt.rs](src/parsers/model/fmt.rs) |
| `smd` | `u8` v. v3+는 정점 형식, shape 수, 바운딩 박스, DOLm, shape 이름(UTF-16). 그 뒤 물리 꼬리(`u32` 꼬리 버전 2~4): 충돌용 타원체, 구, 구 연결, 스킨 정점 | [smd.rs](src/parsers/model/smd.rs) |
| `tgm` | `u8` v. v8 이하는 자체 메시, v9~14는 바운딩 박스 + 주 메시/지면 메시 DOLm, v15는 셀 그리드(`u16` 가로, 세로, 메시 수) + 셀마다 주/지면 조각 + `u8` 플래그가 붙은 DOLm 목록 | [tgm.rs](src/parsers/model/tgm.rs) |
| `ast` | `u8` v, 본 수, 애니메이션 수, 조명 수. 본마다 형제/자식 번호(`u8`, 255는 없음), 4×4 행렬, 이름. 그 뒤 조명과 애니메이션 머리말. v8+는 트랙 데이터가 파일 끝에 들어 있는 번들(ooz 압축) 안에 있음. 트랙은 본마다 스케일/회전/위치 키 | [ast.rs](src/parsers/model/ast.rs) |
| `sm` | UTF-16 텍스트. 감쌀 `smd`, 머티리얼마다 `mat` 경로와 그 머티리얼을 쓰는 연속 shape 수, 바운딩 박스(v5+), 본 그룹(v6+) | [sm.rs](src/parsers/sm.rs) |
| `amd` | UTF-16 텍스트. 애니메이션마다 단계, 타이밍 곡선, 본 회전 | [amd.rs](src/parsers/text_formats/amd.rs) |
| `smd.header` / `fmt.header` | 파서 없음 | |

### 데이터 테이블

| 형식 | 구조 | 코드 |
|---|---|---|
| `datc64` / `datcl64` | `u32` 행 수 → 고정 길이 행들 → 구분자 `0xBB × 8` → 가변 데이터 영역. 행 길이는 (구분자 위치 − 4) ÷ 행 수. 문자열, 배열은 가변 영역을 가리키는 `u64` 오프셋(배열은 `u64` 길이 + `u64` 오프셋). 다른 테이블 참조는 `u128`이고 `0xFE`로 채워져 있으면 null. 열 구성은 파일에 없어서 스키마로 알아냄 | [src/dat/reader.rs](src/dat/reader.rs), [schema.rs](src/dat/schema.rs) |
| `csd` | UTF-16 텍스트. `description` 블록마다 스탯 ID 목록, 변형 수, 변형마다 값 범위 + `"문장"` + 값 변환 핸들러. 언어 줄로 다른 언어 문장이 이어지고 `include`로 다른 `csd`를 불러옴 | [src/dat/csd.rs](src/dat/csd.rs) |
| `psg` | 바이너리. `u8` 버전, 그래프 종류, 궤도별 노드 수 → 루트 목록 → 그룹마다 `f32` x, y, 배경 값, 노드 목록(패시브 행 번호, 궤도, 위치, 연결). PoE 2는 루트와 연결에 곡률 `i32`가 더 붙음 | [src/dat/psg.rs](src/dat/psg.rs) |
| `mat_table.dat` | DAT 테이블이 아님. 머티리얼 → 그래프 조합 → 셰이더 파라미터 | [mat_table.rs](src/parsers/mat_table.rs) |

### 게임 오브젝트 (`ao` `ot` `it` `act` `epk`)

UTF-16 텍스트 DSL입니다([src/parsers/object_dsl.rs](src/parsers/object_dsl.rs)).

```
version 2
extends "Metadata/Parent"          ← 여러 줄이면 다중 상속
ComponentName                      ← 이름 뒤에 단어가 붙을 수 있음 (animated_object "x.ao")
{
    key = value
    animations = '[ ... ]'         ← 작은따옴표 안은 JSON
}
RenderPasses { "passes": ... }     ← 본문이 JSON인 블록
```

- 블록 밖에도 `ParticleEffect "blade" "x.pet"` 같은 한 줄 명령이 올 수 있습니다.
- `epk`는 이 형식으로 `pet`/`trl`을 본 그룹에 붙입니다.

### 머티리얼·이펙트

| 형식 | 구조 | 코드 |
|---|---|---|
| `mat` `env` `atl` | `version N` 헤더 줄 뒤에 JSON 문서. `mat`은 `graphinstances`로 fxgraph와 파라미터, 텍스처를 지정 | [translate.rs](src/parsers/translate.rs) (`JsonBody`) |
| `fxgraph` | UTF-16 JSON. `nodes`(편집기 위치 포함)와 `links`. 링크는 배열 위치가 아니라 `(type, index)` 쌍으로 노드를 가리킴 | [fxgraph.rs](src/parsers/fxgraph.rs) |
| `pet` | v5 이상 일부는 JSON 본문. 나머지는 키워드 형식: `PointEmitter`, `CylinderEmitter` 같은 단어로 여는 `{ … }` 블록에 속성과 곡선 | [effects/](src/parsers/effects/), [curves.rs](src/parsers/curves.rs) |
| `trl` | 키워드 형식 `{ … }` 블록. 트레일 속성과 곡선 | 같은 곳 |

곡선은 두 가지 형식으로 씁니다.
- 키프레임: `color_r 2 0 1 Linear 1 1 Linear`. 개수 뒤에 `시간 값 보간`이 반복됩니다. 보간에는 `Linear`, `Constant`, `Smooth`, `Ease*`, `Bezier`, `Spline` 등이 있습니다.
- 균등 샘플: `opacity 0 0.5 0.38 0.26 0`.

### 월드

| 형식 | 구조 | 코드 |
|---|---|---|
| `tdt` | **바이너리**. `u32` v(5~7을 읽음), `u32` 길이 + UTF-16 문자열 테이블, 그 뒤 문자열 참조(테이블 안 UTF-16 단위 오프셋)로 `tgt`(`;`로 여러 개), 슬롯 태그, 네 변의 `et`, `u8×2` 크기. 다른 `tdt`를 복사하는 타일은 기반 경로 + 플래그 바이트(1: 그래픽 교체, 8: 태그·엣지·크기 교체) | [tdt.rs](src/parsers/tdt.rs) |
| `arm` | UTF-16 텍스트. `version N` → 문자열 수와 문자열 목록 → 크기 → 개수 줄 → 태그 → 플래그 줄 → 루트 슬롯 → 슬롯 그리드 → 두대드, 데칼, 구역 등. 슬롯 종류는 `k`(타일: 크기, 네 변, 태그), `n`, `f`(채우기), `s`, `o` | [arm.rs](src/parsers/arm.rs) |
| `dgr` | UTF-16 텍스트. `Size W H` 그리드의 방 노드와, 연결마다 쓸 `et` 룸셋 | [level.rs](src/parsers/level.rs) |
| `tgt` `tst` `tsi` `rs` `gt` `et` `ecf` `gcf` `gft` `mtd` `tmo` `toy` `cht` `clt` `ddt` `dct` `dlp` | 줄 단위 UTF-16 텍스트. 대부분 `version N` 뒤에 개수와 `"경로" 가중치` 같은 항목이 이어짐. 각 형식의 내용은 위 "월드(방·지형)" 표 참고 | [text_formats/](src/parsers/text_formats/) |
| `hideout` | UTF-8 JSON. `hideout_name`과 장식 목록 | JSON 트리 |

### 오디오

| 형식 | 구조 | 코드 |
|---|---|---|
| `ogg` / `wav` | 표준 Ogg Vorbis / WAV. 그대로 재생하거나 저장 | |
| `bank` (현재 인덱스에는 없음) | FMOD Studio RIFF/FEV 컨테이너. `SND ` 청크 안에 FSB5 샘플 뱅크. Vorbis 헤더가 빠져 있어서 setup 헤더의 CRC32로 [assets/fsb5_vorbis_headers.bin](assets/fsb5_vorbis_headers.bin) 표에서 찾아 헤더를 다시 만든 뒤 디코딩 | [fmod_bank.rs](src/parsers/fmod_bank.rs) |

### 파서가 없는 것

셰이더 캐시, `cachedhlslshaders`, `tmd`, `geal`, `mtp`, `tgr`, `fgp`, `pjd`, `slg`, `smd.header`/`fmt.header`는 구조를 해석하지 않습니다.
이 중 `tmd`, `geal`, `tgr`, `fgp`는 UTF-16 텍스트로 열리고, 나머지는 hex로 보입니다.

## 다음 패치에서 다시 세는 방법

[poe2-downloader-rs](https://github.com/MrMoonKr/poe2-downloader-rs)로 파일 목록을 만든 뒤, 확장자별로 셉니다.

```sh
poe2-downloader list --shader-cache --textures none > files.tsv
```

```python
import collections
count, size = collections.Counter(), collections.Counter()
for line in open("files.tsv", encoding="utf-8"):
    bytes_, p = line.rstrip("\n").lower().split("\t")
    name = p.rsplit("/", 1)[-1]
    ext = ("shadercache" if p.startswith("shadercache")
           else "dds.header" if name.endswith(".dds.header")
           else name.rsplit(".", 1)[1] if "." in name else "(none)")
    count[ext] += 1
    size[ext] += int(bytes_)
for ext, n in count.most_common():
    print(f"{ext}\t{n}\t{size[ext] / 1e6:.1f} MB")
```

새 확장자가 나오면 이 문서와 [src/ui/file_kind.rs](src/ui/file_kind.rs)를 함께 고칩니다.
