# PoE 2 바이너리 에셋 ImHex 패턴

[ImHex](https://imhex.werwolv.net/)에서 PoE 2 바이너리 에셋의 구조를 확인하는 패턴입니다.
필드를 나누어 보여 주기만 하고 값은 검증하지 않습니다. 형식 설명은 [AGENTS_ASSETS.md](../AGENTS_ASSETS.md)의 "파일 포맷 요약"에 있습니다.

## 구성

에셋 형식 하나에 패턴 파일 하나입니다. 다른 패턴 파일을 import하지 않고 ImHex 기본 라이브러리(`std`, `type`)만 씁니다.

| 파일 | 대상 |
|---|---|
| `imhex/fmt.hexpat` `smd.hexpat` `tgm.hexpat` | 메시 |
| `imhex/ast.hexpat` | 스켈레톤, 애니메이션 |
| `imhex/tdt.hexpat` | 타일 헤더 |
| `imhex/psg.hexpat` | 패시브 그래프 |
| `imhex/dds.hexpat` | `.dds`, `.dds.header` |
| `imhex/dat64.hexpat` | `.datc64`, `.datcl64` |
| `imhex/bundle.hexpat` `index.hexpat` | 번들, 인덱스 |

여러 형식에 같은 구조가 들어 있으면, 각 파일에 같은 이름과 같은 내용으로 정의합니다.

| 정의 | 들어 있는 파일 |
|---|---|
| `BBox`, `DolmVertex`, `DolmLodSize`, `DolmShape`, `DolmLod`, `Dolm` | `fmt`, `smd`, `tgm` |
| `Bundle`, `BundleBlock` | `ast`, `bundle`, `index` |

이 정의를 고치면 들어 있는 파일 모두에서 똑같이 고칩니다.

## 쓰는 법

패턴은 번들에서 꺼낸 개별 파일에 적용합니다. 번들 안의 파일은 압축되어 있으므로 탐색기에서 원본 그대로 내보낸 파일을 씁니다.

- **GUI**: 파일을 열고 Pattern Editor에서 패턴 파일을 불러옵니다. 패턴 목록에 항상 보이게 하려면 ImHex의 `patterns` 폴더에 복사합니다.
- **CLI**:

```sh
imhex --pl format -i rig.smd -p spec/imhex/smd.hexpat -o rig.json -f json
```

## 확인한 범위 (1.0.0.5.3)

ImHex 1.38.1에서, 실제 파일이 끝 바이트까지 남김없이 읽히는지 확인했습니다.

| 패턴 | 확인한 버전 | 제한 |
|---|---|---|
| `fmt` | v4, v6, v7, v9 (DOLm format 2, 3, 4, 6) | |
| `smd` | v1, v2, v3 (DOLm format 2~6) | 물리 꼬리의 `unk` 필드는 의미를 모름 |
| `tgm` | v14, v15 | v8 이하는 다루지 않음 |
| `ast` | v6~v12 | v8+의 트랙 데이터는 Oodle로 압축된 상태로 보임 |
| `tdt` | v14, v15 | 헤더만 읽음. 그 뒤 서브타일 레코드는 `body` 바이트 |
| `psg` | PoE 2 그래프 5개 | PoE 1 레이아웃은 다루지 않음 |
| `dds` | `.dds`, `.dds.header` | `.dds.header` 접두사의 `unk1`/`unk2`는 의미를 모름 |
| `dat64` | `datc64` | 열 구성은 스키마에 있어서 행은 바이트로만 보임 |
| `bundle` | `*.bundle.bin`, 압축된 `_.index.high.bin` | 블록은 압축된 상태로 보임 |
| `index` | 압축을 푼 `_.index.bin`, `_.index.high.bin`, `_.index.low.bin` | 메인 인덱스는 CLI에서 약 15초 걸림 |

## 패턴을 고칠 때 주의할 점 (ImHex 1.38.1)

- 개수가 0이고 파일 끝에 있는 배열의 원소 구조체에 `[[static]]`을 붙이면, ImHex가 데이터 끝을 넘어 읽으려다 실패합니다.
  `[[static]]`은 항상 개수가 있는 배열(DOLm 정점 등)에만 씁니다.
- 다른 필드가 참조하는 개수 필드를 `if`/`else`의 여러 갈래에서 같은 이름으로 선언하면 참조가 엉킵니다. 개수 필드는 한 번만 선언합니다(`smd`의 `SmdTail2`/`SmdTail34`).
- `from`은 예약어라 변수 이름으로 쓸 수 없습니다.
