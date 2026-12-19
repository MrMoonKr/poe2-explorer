# PC에서 받을 필요가 없는 CDN 번들

PoE 2 번들 인덱스(`_.index.bin`)에는 모든 플랫폼의 셰이더 캐시가 들어 있습니다.
Windows PC에서는 아래 번들을 받지 않아도 됩니다.
기준은 패치 1.0.0.5.3(2026-12-18)이며, 받는 방법은 [AGENTS_CDN.md](AGENTS_CDN.md)에 정리했습니다.

크기 열의 값은 `bundles.json`에 기록된 압축 해제 크기와, 실제로 받은 경우의 디스크 사용량(압축 상태)입니다.

## 1. CDN에 없음 (404): 받을 수 없음

`tools/download_bundles.py`가 기본값으로 제외합니다(`--skip ShadersAGC ShadersXS`).

| 최상위 폴더 | 플랫폼 | 번들 수 | 압축 해제 크기 | 번들 이름 |
|---|---|---|---|---|
| `ShadersAGC/` | PlayStation 5 (AGC) | 509 | 7.9 GB | `ShadersAGC/Folders/<00..ff>/shadercacheagc[.1]` |
| `ShadersXS/` | Xbox Series X/S | 513 | 10.2 GB | `ShadersXS/Folders/<00..ff>/shadercached3d12_xs[.1]` |

- 1.0.0.5.3에서는 이 1,022개가 모두 404를 반환했고, 다른 404는 없었습니다.
- 인덱스에 이름은 있으므로, 이 경로를 여는 에셋은 PC 데이터만으로는 읽을 수 없습니다.

## 2. CDN에 있지만 Windows에서는 필요 없음

| 최상위 폴더 | 용도 | 번들 수 | 압축 해제 크기 | 디스크(압축) |
|---|---|---|---|---|
| `ShadersMetal/` | macOS (Metal) | 766 | 13.5 GB | 6.1 GB |

- 1.0.0.5.3에서는 받았습니다. 받지 않으려면 `--skip ShadersAGC ShadersXS ShadersMetal`을 쓰면 됩니다.

## 3. 쓰는 렌더러에 따라 필요 없음

게임 클라이언트는 이 중 하나만 씁니다. 다만 탐색기에서 셰이더를 비교하거나 볼 때는 모두 필요할 수 있습니다.

| 최상위 폴더 | 렌더러 | 번들 수 | 압축 해제 크기 | 디스크(압축) |
|---|---|---|---|---|
| `ShadersDX11/` | DirectX 11 | 256 | 12.1 GB | 2.5 GB |
| `ShadersDX12/` | DirectX 12 | 513 | 8.8 GB | 4.5 GB |
| `ShadersVulkan/` | Vulkan | 512 | 23.2 GB | 6.4 GB |

## 모든 셰이더 캐시를 빼고 받기

게임 데이터(dat, 텍스처, 메시, 오디오 등)만 필요하면 `tools/fetch_index.py`를 `--shader-cache` 없이 실행합니다.
그러면 `shadercache*` 에셋과 그 번들이 목록에서 빠집니다. 셰이더 캐시는 인덱스 항목의 약 2/3입니다.
또는 `--skip`에 `Shaders*` 폴더를 모두 지정해도 됩니다.

## 다음 패치에서 다시 확인하는 방법

다운로드가 끝나면 `FAIL 404` 줄을 최상위 폴더별로 셉니다. 1번 목록에 없는 폴더가 나오면 이 문서를 고칩니다.

```sh
grep "^FAIL 404" download.log | awk '{print $3}' | cut -d/ -f1 | sort | uniq -c
```
