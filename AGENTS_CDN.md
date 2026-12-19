# CDN에서 PoE 2 번들 받기

PoE 2 패치 CDN에서 게임 데이터를 받는 방법과, 2026-12-18에 패치 1.0.0.5.3을 받아 본 결과를 정리합니다.
PC에서 받을 필요가 없는 에셋은 [AGENTS_CDN_USELESS.md](AGENTS_CDN_USELESS.md)에 정리했습니다.

## GGPK는 CDN에 없음

- CDN(`https://patch-poe2.poecdn.com/<version>/`)은 개별 번들 파일만 제공합니다.
  경로는 `Bundles2/_.index.bin`, `Bundles2/<name>.bundle.bin`이고, 패치 루트에 `PathOfExile.exe`가 있습니다.
- `Content.ggpk`는 standalone 클라이언트의 패처가 로컬에서 만드는 파일입니다. CDN에서 받을 수 없습니다.
- Steam 설치본은 GGPK 없이 `Bundles2/` 폴더만 씁니다.
  따라서 CDN에서 받은 번들을 `<설치 폴더>/Bundles2/`에 넣으면 Steam 설치본과 같은 구조가 됩니다.

## URL 규칙

```
{web_root}Bundles2/{bundle name}.bundle.bin
예: https://patch-poe2.poecdn.com/1.0.0.5.3/Bundles2/Streaming/Content/data/balance/worldareas/g1_4.vworld.bundle.bin
```

- 인덱스(`_.index.bin`)에 기록된 번들 이름에는 확장자가 없습니다. URL을 만들 때 `.bundle.bin`을 붙여야 합니다.
- 버전은 패치 서버에 물어 확인합니다(`tools/fetch_version.py`, `src/patch_server.rs`).
  클라이언트 로그의 `Web root:` 줄에서도 확인할 수 있습니다.
- 받은 번들은 압축된 상태 그대로 저장합니다. 압축은 탐색기가 읽을 때 풉니다(ooz).

## 받는 순서

```sh
# 1. 인덱스를 받아 번들 목록을 만든다 (.cache/cdn/poe2/<version>/bundles.json)
python tools/fetch_index.py --shader-cache --compact

# 2. 번들을 설치 폴더 아래 Bundles2/에 받는다
python tools/download_bundles.py .cache/cdn/poe2/<version>/bundles.json \
    "D:/SteamLibrary/steamapps/common/PoE2" https://patch-poe2.poecdn.com/<version>/
```

- `--shader-cache`를 빼면 셰이더 캐시 번들은 목록에서 빠집니다. 셰이더 캐시는 인덱스 항목의 약 2/3를 차지합니다.
- `download_bundles.py`는 같은 명령으로 다시 실행하면 이어 받습니다.
  - 이미 받은 파일은 건너뜁니다.
  - 받는 중인 파일은 끝날 때까지 `.part`로만 둡니다.
  - 404는 재시도하지 않고 바로 실패로 기록합니다.
  - 기본값으로 `ShadersAGC`, `ShadersXS`를 제외합니다(`--skip`으로 변경할 수 있음).

## 1.0.0.5.3 결과 (2026-12-18)

| 항목 | 값 |
|---|---|
| 인덱스 크기 | `_.index.bin` 142 MB |
| 번들 수 | 28,333개 (파일 4,915,200개) |
| 압축을 푼 전체 크기 | 151.6 GB (`bundles.json`의 `size` 합계) |
| 받은 번들 | 27,312개 + 인덱스 |
| 디스크 사용량 | 46 GB (압축된 상태 그대로) |
| 404 | 1,022개. 모두 `ShadersAGC`(509개)와 `ShadersXS`(513개) |
| 그 밖의 실패 | 0개 |
| 속도 | 동시 8~16개 연결로 약 80~105 MB/s |

받은 폴더별 디스크 사용량(압축된 상태):

| 폴더 | 번들 수 | 디스크 | 압축을 풀면 |
|---|---|---|---|
| Streaming | 23,132 | 24 GB | 64.6 GB |
| Content | 1,728 | 1.9 GB | 3.0 GB |
| Folders | 368 | 277 MB | 2.8 GB |
| ShadersVulkan | 512 | 6.4 GB | 23.2 GB |
| ShadersMetal | 766 | 6.1 GB | 13.5 GB |
| ShadersDX12 | 513 | 4.5 GB | 8.8 GB |
| ShadersDX11 | 256 | 2.5 GB | 12.1 GB |
| Shared, Tiny.* | 각 1 | 작음 | |

## 고해상도 텍스처 (스트리밍 인덱스)

PoE 2 1.0부터 메인 인덱스(`_.index.bin`)에는 텍스처가 `.dds.header` 스텁으로만 들어 있습니다.
스텁은 약 1.5 KB이고 가장 작은 밉만 담고 있습니다. 그래서 메인 인덱스의 번들만 받으면 텍스처가 흐리게 보입니다.
전체 해상도 텍스처는 따로 있는 스트리밍 인덱스 두 개에 들어 있습니다.

| 인덱스 | 번들 경로 | 번들 수 | 텍스처 수 | 압축 해제 크기 | 다운로드 크기 (1.0.0.5.3) |
|---|---|---|---|---|---|
| `_.index.high.bin` (1.8 MB) | `HighQ/Streaming/...` | 32,827 | 111,970 | 138.8 GB | 87.2 GB, 실패 0 |
| `_.index.low.bin` (1.6 MB) | `LowQ/Streaming/...` | 15,660 | 111,970 | 38.7 GB | 받지 않음 |

- 두 인덱스에는 경로가 기록되어 있지 않습니다.
  앱은 `.dds.header` 스텁 경로에서 `.header`를 뗀 이름을 해시해 텍스처와 짝을 맞춥니다(`src/bundles/index.rs`의 `name_streamed_textures`).
- 앱은 high → low 순서로 확인합니다. 인덱스 파일이 있고 그 인덱스의 첫 번들이 디스크에 있으면 그것을 씁니다.
  따라서 high를 받았다면 low는 필요 없습니다.
- Steam 폴더를 열 때는 인덱스를 매번 새로 만들기 때문에, 받은 직후 다시 열기만 하면 바로 반영됩니다.
  1.0.0.5.3에서는 로그에 `Added 109886 streamed textures from Bundles2/_.index.high.bin`이 찍혔습니다.
- `tools/fetch_index.py`는 메인 인덱스만 다룹니다.
  스트리밍 번들 목록은 `_.index.high.bin`을 받아 ooz로 압축을 풀고, 앞부분의 번들 목록을 읽어 만들면 됩니다.
  번들 목록 형식은 메인 인덱스와 같습니다(`i32` 개수, 각 항목은 `i32` 길이 + 이름 + `u32` 크기).
  그 목록을 `{"bundles":[{"name","size"}]}` 형식으로 저장해 `download_bundles.py`에 넘깁니다.

설치 폴더의 전체 디스크 사용량은 메인 46 GB와 HighQ 87 GB를 더해 약 133 GB입니다.

## 겪은 문제

- 메인 인덱스의 번들만 받았더니 텍스처가 흐리게 보였습니다. 원인은 위에서 설명한 스트리밍 인덱스였습니다.

- 처음에는 동시 연결 제한 때문에 실패한다고 생각했지만, 원인은 404였습니다.
  인덱스에는 모든 플랫폼의 셰이더가 들어 있는데, PC용 CDN에는 콘솔 셰이더가 없습니다.
- 처음 쓴 스크립트는 404도 5회 재시도하며 매번 대기했습니다. 그래서 파일 하나에 약 30초가 걸려 다운로드가 멈춘 것처럼 보였습니다.
  지금 스크립트는 404를 바로 실패로 처리합니다.
- 다운로드 중에 `du`로 폴더 크기를 재면, 이름이 바뀌는 `.part` 파일 때문에 에러가 날 수 있습니다. 다운로드 자체에는 영향이 없습니다.
