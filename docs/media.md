# RUB 미디어 재생

RUB의 HTML `<video>`·`<audio>`는 Servo의 미디어 백엔드와 시스템 GStreamer를 이용합니다. Rust 코드가 재생 요청, 코덱 검사, 버퍼 설정과 화면 표시를 연결합니다. 실제 디코딩에는 설치된 네이티브 플러그인과 장치 드라이버가 필요합니다.

## 이 컴퓨터에서 확인하기

RUB를 실행하는 환경에서 다음 명령을 사용하세요. 첫 번째 명령은 가속을 허용하며 두 번째 명령은 하드웨어로 분류된 동영상 디코더를 제외합니다.

```sh
rub --media-info
rub --media-info --no-hw-accel
```

Windows에서 콘솔 출력이 보이지 않으면 PowerShell에서 `.\rub.exe --media-info --output media.json`으로 저장한 뒤 `Get-Content .\media.json`으로 확인하세요. 이미 있는 파일을 덮어쓰지 않으므로 새 파일 이름을 지정합니다. 이 명령은 저장된 설정을 바꾸지 않습니다. 앱의 하드웨어 가속 설정을 바꾸면 모든 RUB 창을 닫고 다시 실행하세요.

- `optionalFeatures.mediaSource`와 `optionalFeatures.webCodecs`는 컴파일된 웹 API를 표시합니다. 특정 사이트나 미디어 파일의 재생 성공 여부는 별도로 확인하세요.
- `version`은 GStreamer 런타임 버전입니다. `missingElements`에 표시된 구성 요소가 없으면 해당 형식의 재생이 실패할 수 있습니다.
- `codecs[].decoders`에는 등록된 디코더, 플러그인 이름, 하드웨어 분류와 우선순위가 표시됩니다. `parsers`는 비트스트림을 분석하는 후보 목록입니다.
- `types[].canPlayType`은 실제 웹뷰와 같은 MIME 검사의 결과입니다. `probably`는 해당 형식의 디코더와 필요한 컨테이너 처리가 등록된 경우, `maybe`는 코덱을 지정하지 않은 형식을 인식한 경우에 표시됩니다. 빈 문자열은 해당 형식을 지원한다고 응답할 수 없다는 뜻입니다. 파일의 프로필·비트 심도·해상도와 드라이버 작동 여부는 실제 재생으로 확인해야 합니다.

| 형식 | 검사한 컨테이너 및 코덱 표기 | 필요한 구성 요소 예시 |
| --- | --- | --- |
| AV1 | WebM·MP4 `av01` | `matroskademux` 또는 `qtdemux`, `av1parse`, `av1dec` 또는 `dav1ddec` |
| HEVC / H.265 | MP4 `hvc1`, `hev1` | `qtdemux`, `h265parse`, `avdec_h265` 또는 `libde265dec` |
| VVC / H.266 | MP4 `vvc1`, `vvi1` | 1.26 이상 `qtdemux`, `h266parse`, VVC 지원 `avdec_h266` |
| AVC / H.264 + AAC | MP4 `avc1`, `mp4a.40.2` | `qtdemux`, `h264parse`, `avdec_h264`, `avdec_aac` |
| VP9 + Opus | WebM `vp09`, `opus` | `matroskademux`, `vp9dec`, `opusdec` |

VVC는 GStreamer의 **플러그인**도 1.26 이상이어야 하며, libav 플러그인을 빌드한 FFmpeg에 VVC 디코더가 있어야 합니다. 일부 배포판은 특정 코덱을 제외합니다. 다음 세 명령으로 VVC 구성 요소를 각각 점검할 수 있습니다.

```sh
gst-inspect-1.0 qtdemux
gst-inspect-1.0 h266parse
gst-inspect-1.0 avdec_h266
```

## 설치

- Windows x64에서는 [GStreamer 다운로드](https://gstreamer.freedesktop.org/download/)에서 MSVC x86_64 런타임을 설치하고 플러그인을 포함하는 전체 설치를 선택합니다. 실행 환경에서 같은 설치의 `bin` 디렉터리를 찾을 수 있어야 합니다. 직접 빌드할 때는 같은 버전과 아키텍처의 개발 패키지도 필요합니다.
- Debian 계열에서 사용할 수 있는 패키지 예시는 다음과 같습니다. 실제 제공 버전과 플러그인은 배포판마다 다릅니다.

```sh
apt install gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-gl
# 소스 빌드에 필요한 GStreamer 개발 패키지
apt install libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev
```

Windows 설치와 RUB가 같은 GStreamer를 사용하는지 검사하려면 저장소 루트에서 아래와 같이 실행합니다. 다음 예시는 MSVC x64 1.26.11을 대상으로 합니다. 실제 설치한 버전에 맞추거나 `--expect-version`을 생략해 RUB가 보고한 버전과 비교하세요. Python 3과 같은 설치의 `gst-inspect-1.0`, `gst-launch-1.0`이 필요합니다. 이 스크립트는 플러그인 버전과 샘플 파일의 소프트웨어 디코딩을 확인합니다.

```powershell
python packaging/media/verify_runtime.py target\release\rub.exe --expect-version 1.26.11
```

## 가속과 메모리

가속을 켜면 GStreamer가 자동 선택할 수 있는 하드웨어 동영상 디코더의 우선순위를 높입니다. 소프트웨어 디코더는 그대로 두므로 장치가 스트림을 받지 못할 때 대체 후보가 남습니다. 재생 중 드라이버 오류까지 자동 복구하지는 않습니다. `GST_PLUGIN_FEATURE_RANK` 환경 변수가 설정돼 있으면 가속 모드에서 사용자의 순위를 유지합니다. 비활성화된 플러그인을 강제로 켜지 않습니다.

Linux에서는 종료 중 충돌을 일으킬 수 있는 `va`와 `vaapi` 플러그인을 제외하는 [Servo의 우회 조치](https://github.com/servo/servo/issues/42395)를 유지합니다. GPU 화면 합성, WebGPU와 비디오 디코더는 각각 별도 기능입니다. 실제 GPU를 사용했는지 확인하려면 해당 장치에서 재생 중 디코더 선택 로그와 GPU 사용량을 함께 확인하세요.

플레이어의 버퍼링 목표는 16 MiB·2초이며, 입력 대기열은 8 MiB부터 데이터를 충분히 받았다는 신호를 보냅니다. 서버가 저장을 금지한 미디어 응답은 조건이 맞으면 네트워크 스레드가 이미 전달한 데이터를 끝까지 복사해 두지 않습니다. 무결성 검사, 사전 로드와 캐시가 필요한 응답은 기존 처리 방식을 유지합니다. 이 설정은 브라우저 전체의 메모리 상한이 아닙니다.

## 재현 방법

저장소 루트에서 실행합니다. 아래 검사는 전체 디코더가 필요하므로 일반 `cargo test`에서는 건너뜁니다. Servo는 프로세스 전역 서비스를 사용하므로 웹뷰 검사를 별도 명령으로 실행하세요.

```sh
cargo test decode_media_fixtures -- --ignored --nocapture
cargo test inline_media_and_fragmented_mp4 -- --ignored --nocapture
cargo test inline_hls_vod_and_request_policy -- --ignored --nocapture
```

1. 파일별 동영상 디코딩 결과에서 160×96 크기의 BGRA 프레임 12개가 나오고 화상이 바뀌는지 확인합니다. 음성 트랙과 오디오 전용 파일은 PCM 데이터에 실제 신호가 있는지 검사합니다.
2. Python 3과 FFmpeg 7.1 이상으로 루프백 서버를 열어 Servo 웹뷰에서 영상 8개와 오디오 5개를 재생하고 분할 MP4 3종의 화면 픽셀 변화를 확인합니다.
3. HLS VOD 재생과 다른 출처·리디렉션·암호화·페이지 보안 정책에 따른 차단을 확인합니다. Python 실행 파일을 지정하려면 `PYTHON` 환경 변수를 사용하세요.

직접 RUB 창에서 확인하려면 다음 중 하나를 사용하세요.

- `python3 -m http.server --bind 127.0.0.1 --directory tests/media 8765` 실행 후 [기본 재생 검사](http://127.0.0.1:8765/?autoplay=1)를 엽니다. `<source type>` 선택, 재생 시작, 크기, 재생 시간과 종료 이벤트를 확인합니다. 성공하면 제목에 `RUB media PASS`가 표시됩니다. 같은 서버에서 [오디오 검사](http://127.0.0.1:8765/?audio=1&autoplay=1)를 열면 AAC, Opus, Vorbis, MP3, FLAC을 확인합니다.
- `python3 tests/media/stream.py --once` 실행 후 [분할 MP4 검사](http://127.0.0.1:8766/)를 엽니다. 서버는 6초 분량의 영상 중 3초만 먼저 보내고 웹뷰가 재생 진행을 알려야 나머지를 보냅니다. AV1·HEVC·VVC가 모두 끝까지 재생되면 제목이 `RUB stream PASS`로 바뀌고 서버가 종료 코드 0을 반환합니다.
- `python3 tests/media/hls.py --once` 실행 후 [HLS 검사](http://127.0.0.1:8767/)를 엽니다. 정상 재생과 차단 검사가 모두 통과하면 제목에 `RUB HLS PASS`가 표시됩니다.

샘플은 [generate.sh](../tests/media/generate.sh)로 합성한 영상과 440 Hz 테스트 음입니다. 재생에는 인코더가 필요 없습니다. 다시 만들 때는 FFmpeg의 libaom, libx264, libx265, libvpx, libopus, libvorbis, libmp3lame과 VVenC의 `vvencapp`이 필요합니다.

Linux에서 `python3 tests/media/stream_memory.py target/debug/rub`를 실행하면 별도 프로필과 Xvfb에서 64 Mbit/s의 9초짜리 합성 MP4를 재생합니다. FFmpeg의 libx264, Xvfb, xauth, xdotool과 `/proc` 읽기 권한이 필요합니다. 영상 전송 중 약 150 ms 간격으로 RUB 프로세스와 자식 프로세스의 메모리를 합산합니다. PSS는 공유 영역을 사용하는 프로세스 간에 분배하며 RSS 합계에는 중복이 있을 수 있습니다. 같은 환경과 빌드 설정을 사용해 비교하세요.

## Media Source Extensions 실험 기능

현재 베타 빌드는 `mse`와 `webcodecs` 기능을 기본으로 켭니다. 두 API를 제외하려면 `cargo build --no-default-features`를, WebCodecs만 포함하려면 `cargo build --no-default-features --features webcodecs`를 사용하세요.

`mse` 기능이 있는 빌드에서는 창의 JavaScript에서 `MediaSource`, `SourceBuffer`, `SourceBufferList`를 사용할 수 있습니다. 네이티브 GStreamer 디먹서가 압축된 영상과 음성 샘플을 추출합니다. Rust 코드가 샘플의 시간과 메모리를 관리하고 기존 플레이어의 같은 시계에 맞춰 재생합니다. 별도 `gstreamer-mse` 라이브러리는 필요 없습니다.

Windows와 Linux에서 GStreamer 전체 설치와 FFmpeg 7.1 이상, Python 3을 준비하세요. `gst-inspect-1.0 volume`, `gst-inspect-1.0 appsrc`, `gst-inspect-1.0 qtdemux`, `gst-inspect-1.0 matroskademux`가 모두 성공해야 합니다. 위의 설치 검사 스크립트는 RUB의 선택 기능에 맞춰 추가 플러그인도 검사합니다.

```sh
cargo build --features mse
cargo test --features mse inline_media_source -- --ignored --nocapture
```

직접 검사하려면 `python3 -B tests/media/mse.py --once`를 실행하고 이 기능을 켠 RUB에서 [MediaSource 검사](http://127.0.0.1:8768/)를 엽니다. 이 페이지는 기존 Blob URL 읽기와 객체 URL 취소, 부분 입력, 버퍼 중단 및 제거, 시간 오프셋과 입력 구간, AV1 영상과 별도 AAC 음성, HEVC와 VVC의 분할 MP4, VP9·Opus WebM, 탐색 및 페이지의 `media-src` 차단 정책을 검사합니다. 성공하면 제목이 `RUB MSE PASS`로 바뀝니다.

- 이 기능은 같은 문서의 객체 URL 또는 `srcObject`로 연결한 암호화되지 않은 분할 MP4와 WebM을 대상으로 합니다. JavaScript가 미디어 조각을 요청하며 네트워크에는 기존 Fetch 정책이 적용됩니다. 전용 워커 생성, 다른 문서로 핸들 전달, DRM, 자동 화질 선택은 구현하지 않았습니다.
- 한 번에 하나의 영상 트랙과 하나의 음성 트랙을 처리합니다. 첫 초기화 조각을 보내기 전에 필요한 소스 버퍼를 모두 추가하세요. 플레이어가 트랙을 연결한 뒤에는 이 소스에서 다른 버퍼를 추가할 수 없습니다. `abort()` 또는 `changeType()` 다음에는 초기화 조각부터 다시 보내세요. 재생 중 코덱을 바꾸는 경우, 이미 디코더에 전달된 구간을 제거하는 경우, 스트림이 끝난 뒤 다시 데이터를 추가하는 경우에는 동작이 제한될 수 있습니다.
- 한 번의 입력은 최대 16 MiB입니다. 연결된 소스 한 개당 압축 샘플 메모리 48 MiB, 샘플 65,536개, 소스 버퍼 2개로 제한합니다. 동시에 연결할 수 있는 소스는 프로세스당 8개입니다. 긴 방송에서는 재생이 끝난 구간을 `SourceBuffer.remove()`로 해제해야 할 수 있습니다. 디코더와 화면 버퍼는 이 용량에 포함되지 않습니다.
- 하드웨어 가속과 Windows용 플러그인은 실제 장치에서 따로 확인해야 합니다. 이 검사는 암호화된 스트리밍 서비스나 모든 MPEG-DASH 플레이어의 호환성을 보장하지 않습니다.

## 지원 범위

- 위 검사는 암호화되지 않은 파일과 HTTP 분할 MP4의 순차 재생을 확인합니다. 재생 시간이나 탐색 색인이 없는 분할 MP4는 임의 위치로 이동하지 못할 수 있습니다.
- HTML 미디어 요소에서 현재 문서와 출처가 같은 HTTP(S) `.m3u8`을 열면 암호화되지 않은 HLS VOD의 MPEG-TS 또는 분할 MP4를 순서대로 재생합니다. 마스터 재생목록은 첫 번째 자체 완결형 스트림을 사용합니다. 각 요청에 Servo의 Fetch 정책이 적용되며 다른 출처의 조각과 리디렉션을 허용하지 않습니다. 재생목록은 512 KiB, 각 조각은 16 MiB, 재생목록당 4,096개로 제한합니다. 조각 길이는 0.1~120초 범위입니다.
- HLS 라이브·자동 화질 전환·별도 오디오 트랙·바이트 범위·불연속 구간과 EME 기반 DRM은 지원하지 않습니다. 위 검사로 Media Source Extensions나 WebCodecs를 사용하는 사이트 또는 MPEG-DASH의 호환성을 판단할 수 없습니다.
- 별도 다운로드 기능은 사용자가 미디어 목록을 열 때 HLS 정보를 조회합니다. 일반 탭에서 현재 문서와 출처가 같은 대상에 한해 쿠키 경로를 확인합니다. 리디렉션이 다른 출처로 넘어가면 인증 정보를 전달하지 않으며 시크릿 탭에서는 일반 프로필 쿠키를 읽지 않습니다.
- GStreamer 1.26.2에서 재생 준비 중 바로 창을 닫거나 탐색이 진행 중일 때는 종료 처리와 관련한 경고가 기록될 수 있습니다.
