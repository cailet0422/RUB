# RUB 미디어 재생

RUB의 HTML `<video>`·`<audio>`는 Servo의 미디어 백엔드와 GStreamer를 이용합니다. Windows용 베타 배포본에는 GStreamer 런타임이 포함됩니다. Linux에서는 시스템 런타임을 사용합니다. Rust 코드가 재생 요청, 코덱 검사, 버퍼 설정과 화면 표시를 연결합니다. 실제 디코딩에는 설치된 네이티브 플러그인과 장치 드라이버가 필요합니다.

## 이 컴퓨터에서 확인하기

일반 창에서 동영상을 재생한 뒤 `rub://about`의 **설치된 디코더**를 펼치면 **최근 영상 출력**에 마지막으로 첫 프레임을 내보낸 디코더, GStreamer 하드웨어 분류와 픽셀 형식이 표시됩니다. 정보를 갱신하려면 목록을 다시 여세요. 같은 프로세스에서 재생한 HTML 영상과 MSE가 대상입니다. 시크릿 창이나 별도 프로세스, WebCodecs의 결과는 수집하지 않습니다. GPU 사용률과 특정 탭의 현재 재생 상태를 나타내는 값은 아닙니다.

RUB를 실행하는 환경에서 다음 명령을 사용하세요. 첫 번째 명령은 가속을 허용하며 두 번째 명령은 하드웨어로 분류된 동영상 디코더를 제외합니다.

```sh
rub --media-info
rub --media-info --no-hw-accel
```

Windows에서 콘솔 출력이 보이지 않으면 PowerShell에서 `.\rub.exe --media-info --output media.json`으로 저장한 뒤 `Get-Content .\media.json`으로 확인하세요. 이미 있는 파일을 덮어쓰지 않으므로 새 파일 이름을 지정합니다. 이 명령은 저장된 설정을 바꾸지 않습니다. 앱의 하드웨어 가속 설정을 바꾸면 모든 RUB 창을 닫고 다시 실행하세요.

- `optionalFeatures.mediaSource`와 `optionalFeatures.webCodecs`는 컴파일된 웹 API를 표시합니다. 특정 사이트나 미디어 파일의 재생 성공 여부는 별도로 확인하세요.
- `version`은 GStreamer 런타임 버전입니다. `missingElements`에 표시된 구성 요소가 없으면 해당 형식의 재생이 실패할 수 있습니다.
- `hardwareAcceleration`과 `decoderPolicy.hardwareAllowed`는 이 실행에서 하드웨어 디코더를 허용했는지 표시합니다. `decoderPolicy.hardwareVideoCandidateCount`는 자동 선택 대상인 동영상 하드웨어 디코더의 수이며 `excludedPlugins`에는 안정성을 위해 제외한 플러그인이 나옵니다. 허용 상태에서도 후보가 0개일 수 있습니다.
- `codecs[].decoders`에는 등록된 디코더, 플러그인 이름, 하드웨어 분류와 우선순위가 표시됩니다. `hardwareCandidate`와 `softwareCandidate`는 해당 코덱에 선택 가능한 후보가 있는지 나타냅니다. `systemMemoryVideoOutput`은 동영상 디코더가 시스템 메모리의 원시 영상을 출력할 수 있다고 등록했는지 표시합니다. 정보가 불확실하거나 음성 디코더면 `null`입니다. `parsers`는 비트스트림을 분석하는 후보 목록입니다.
- `types[].canPlayType`은 실제 웹뷰와 같은 MIME 검사의 결과입니다. `probably`는 해당 형식의 디코더와 필요한 컨테이너 처리가 등록된 경우, `maybe`는 코덱을 지정하지 않은 형식을 인식한 경우에 표시됩니다. 빈 문자열은 해당 형식을 지원한다고 응답할 수 없다는 뜻입니다. 파일의 프로필·비트 심도·해상도와 드라이버 작동 여부는 실제 재생으로 확인해야 합니다.

| 형식 | 검사한 컨테이너 및 코덱 표기 | 필요한 구성 요소 예시 |
| --- | --- | --- |
| AV1 | WebM·MP4 `av01` | `matroskademux` 또는 `qtdemux`, `av1parse`, `av1dec` 또는 `dav1ddec` |
| HEVC / H.265 | MP4 `hvc1`, `hev1` | `qtdemux`, `h265parse`, `avdec_h265` 또는 `libde265dec` |
| VVC / H.266 | MP4 `vvc1`, `vvi1` | 1.26 이상 `qtdemux`, `h266parse`, `vvdec` 또는 VVC 지원 `avdec_h266` |
| AVC / H.264 + AAC | MP4 `avc1`, `mp4a.40.2` | `qtdemux`, `h264parse`, `avdec_h264`, `avdec_aac` |
| VP9 + Opus | WebM `vp09`, `opus` | `matroskademux`, `vp9dec`, `opusdec` |

VVC는 GStreamer **플러그인**도 1.26 이상이어야 합니다. 보조 디코더인 `avdec_h266`은 VVC를 지원하는 FFmpeg로 빌드된 libav 플러그인에 포함됩니다. 일부 배포판은 특정 코덱을 제외합니다. 다음 세 명령으로 VVC 구성 요소를 각각 점검할 수 있습니다.

```sh
gst-inspect-1.0 qtdemux
gst-inspect-1.0 h266parse
gst-inspect-1.0 avdec_h266
```

## 설치

- Windows 베타 실행 파일은 별도 설치가 필요 없습니다. 개발자가 Windows x64에서 소스 코드를 직접 빌드할 때는 [GStreamer 다운로드](https://gstreamer.freedesktop.org/download/)에서 MSVC x86_64 런타임을 설치하고 플러그인을 포함하는 전체 설치를 선택합니다. 실행 환경에서 같은 설치의 `bin` 디렉터리를 찾을 수 있어야 합니다. 같은 버전과 아키텍처의 개발 패키지도 필요합니다.
- Debian 계열에서 사용할 수 있는 패키지 예시는 다음과 같습니다. 실제 제공 버전과 플러그인은 배포판마다 다릅니다.

```sh
apt install libdav1d7 gstreamer1.0-tools gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad gstreamer1.0-libav gstreamer1.0-gl
# 소스 빌드에 필요한 GStreamer 개발 패키지
apt install libdav1d-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev
```

Windows 설치와 RUB가 같은 GStreamer를 사용하는지 검사하려면 저장소 루트에서 아래와 같이 실행합니다. 다음 예시는 MSVC x64 1.26.11을 대상으로 합니다. 실제 설치한 버전에 맞추거나 `--expect-version`을 생략해 RUB가 보고한 버전과 비교하세요. Python 3과 같은 설치의 `gst-inspect-1.0`, `gst-launch-1.0`이 필요합니다. 이 스크립트는 플러그인 버전과 샘플 파일의 소프트웨어 디코딩을 확인합니다.

```powershell
python packaging/media/verify_runtime.py target\release\rub.exe --expect-version 1.26.11
```

## H.266 소프트웨어 디코더

Windows와 Linux 베타 배포본에서는 `fast-vvc` 기능을 켜고 [VVdeC 3.3.0](vvdec-licenses.md)을 정적으로 연결합니다.
출력 형식이 맞는 하드웨어 디코더를 우선합니다. 소프트웨어 디코더 중에서는 `vvdec`의 우선순위를 `avdec_h266`보다 높입니다. 장치와 스트림 형식에 따라 실제 선택이 달라질 수 있습니다. 재생 중 오류가 발생했을 때 다른 디코더로 자동 전환되지는 않습니다.
다운로드한 브라우저에서 `rub --media-info --no-hw-accel`을 실행하면 VVC 디코더 목록을 볼 수 있습니다. `gst-inspect-1.0`은 시스템에 설치된 플러그인만 표시합니다.

탭별 영상과 WebCodecs가 동시에 CPU를 과점하지 않도록 VVdeC의 자동 스레드 수는 사용 가능한 논리 CPU 수와 8 중 작은 값으로 설정합니다. 사용자가 지정한 수는 유지합니다. `GST_PLUGIN_FEATURE_RANK=avdec_h266:300`으로 실행하면 libav를 우선하도록 시험할 수 있습니다. 드라이버나 CPU 성능에 따라 4K 10비트 영상에서 프레임이 빠질 수 있습니다.

직접 빌드할 때 `fast-vvc`를 생략하면 시스템 GStreamer의 디코더를 사용합니다. 배포본과 같은 기능을 켜려면 Python 3.12 이상과 CMake, Linux에서는 Ninja를 준비합니다. 아래 스크립트는 고정한 소스 압축 파일의 SHA-256을 확인하고 빈 디렉터리에 라이브러리를 설치합니다. 이미 설치한 디렉터리는 다음 빌드에서 그대로 사용할 수 있습니다.

```sh
python3 -B packaging/media/build-vvdec.py "$PWD/target/rub-vvdec"
export PKG_CONFIG_PATH="$PWD/target/rub-vvdec/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
cargo build --locked --release --features fast-vvc
```

Windows에서는 Visual Studio 2022 x64 개발자 PowerShell을 사용하세요.

```powershell
$env:RUB_VVDEC_ROOT = Join-Path $PWD 'target\rub-vvdec'
python -B packaging/media/build-vvdec.py $env:RUB_VVDEC_ROOT
./packaging/windows/build.ps1 -RunTests
```

라이브러리의 소스 코드 라이선스에는 코덱 특허 사용권이 포함되지 않습니다. 재배포 시 적용되는 조건을 확인하세요.

## 가속과 메모리

AV1 소프트웨어 재생에 dav1d를 사용할 수 있습니다. Windows 설치 파일은 디코더와 플러그인을 포함합니다. Linux에서는 시스템에 `dav1ddec`가 없을 때 [RUB에 포함된 Rust 플러그인](dav1d-licenses.md)을 등록합니다. 이 플러그인은 시스템의 libdav1d 1.3 이상을 사용합니다.

가속을 켜면 시스템 메모리로 원시 영상을 출력할 수 있는 하드웨어 디코더의 우선순위를 높입니다. 소프트웨어 후보를 유지하며 출력 능력을 확인할 수 없으면 플러그인 기본 순위를 따릅니다. `GST_PLUGIN_FEATURE_RANK` 환경 변수가 설정돼 있으면 가속 모드에서 사용자의 순위를 유지합니다. 비활성화된 플러그인을 강제로 켜지 않습니다.

Windows에서는 GStreamer가 장치에 맞게 등록한 Direct3D 12·11 디코더를 사용할 수 있습니다. 두 디코더의 NV12·P010 출력은 시스템 메모리를 거쳐 일반 재생과 MSE에서는 BGRA, WebCodecs에서는 RGBA로 변환됩니다. Windows 기본 순위에서 GPU 전용 표면만 출력하는 디코더는 제외합니다. Direct3D 텍스처를 화면에 직접 전달하는 경로는 지원하지 않습니다.

일반 재생과 MSE는 GStreamer의 [decodebin3](https://github.com/GStreamer/gstreamer/blob/1.26.11/subprojects/gst-plugins-base/gst/playback/gstdecodebin3.c)가 디코더 생성, 초기화 또는 입력 형식 확인에 실패하면 다음 후보를 시도합니다. WebCodecs의 자동 선택 모드에서는 하드웨어 디코더가 첫 프레임 출력 전에 실패하면 소프트웨어 후보로 한 번 다시 시도합니다. 이때 초기 입력은 최대 16개, 합계 16 MiB까지만 참조합니다. 하드웨어 또는 소프트웨어를 명시적으로 요청하면 해당 종류만 사용합니다. 재생 중 장치 오류는 자동 복구하지 않습니다.

Linux에서는 종료 중 충돌을 일으킬 수 있는 `va`와 `vaapi` 플러그인을 제외하는 [Servo의 우회 조치](https://github.com/servo/servo/pull/46489)를 유지합니다. [기존 충돌 보고](https://github.com/servo/servo/issues/42395)에는 최신 계열인 `libgstva.so`도 포함됩니다. GPU 화면 합성, WebGPU와 비디오 디코더는 각각 별도 기능입니다.

실제 디코더를 확인하려면 표준 오류를 볼 수 있는 환경에서 `RUB_LOG=1`을 설정한 뒤 RUB를 실행하고 영상을 재생하세요. 일반 재생과 MSE는 첫 프레임을 출력한 시점에 `RUB media first frame`과 디코더 이름을, WebCodecs는 `RUB WebCodecs first sample`과 디코더 이름을 기록합니다. 하드웨어 분류는 플러그인의 등록 정보에 따르며 실제 장치 사용량은 해당 시스템에서 따로 확인하세요.

플레이어의 버퍼링 목표는 16 MiB·2초이며, 입력 대기열은 8 MiB부터 데이터를 충분히 받았다는 신호를 보냅니다. 일반적인 오디오·비디오 범위 요청에서는 응답의 `Content-Length`가 8 MiB를 초과하거나 저장이 금지된 경우 재생 중 HTTP 캐시에 사본을 쌓지 않습니다. 개발자 도구 빌드, 무결성 검사, 사전 로드와 스크립트 요청은 이 최적화 대상에서 제외합니다. 이 설정은 브라우저 전체의 메모리 상한이 아닙니다.

일반 재생과 MSE에서 시스템 메모리로 들어오는 8비트 I420·NV12와 10비트 I420·P010 영상을 Rust의 [yuv](yuv-license.md)로 BGRA에 직접 변환합니다. 색상 행렬과 범위, 각 평면의 행 간격을 읽으며 인터레이스와 미지원 형식은 GStreamer 변환기를 거칩니다. 이 경로는 8비트 화면 출력을 위한 것으로 HDR 명암과 색역을 보존하는 출력은 지원하지 않습니다. 원시 프레임을 복사하거나 변환한 뒤에는 디코더 버퍼를 즉시 반환하고, 외부 텍스처를 쓸 때만 원본을 유지합니다. 표시 대기열은 두 프레임으로 제한하며, 출력 시각을 50ms 넘게 지난 프레임은 건너뛸 수 있습니다.

[기기별 검사 페이지](device/README.md)에서 동영상과 디코더를 확인할 수 있습니다. `video.getVideoPlaybackQuality()`는 디코더, 필터와 출력 단계에서 집계한 전체·누락 프레임 수를 반환합니다. 플러그인이 보고하지 않는 누락이나 운영체제의 최종 화면 합성 결과는 집계에 포함되지 않을 수 있습니다.

재생 중인 4:2:0 영상의 BGRA 변환에는 플레이어별로 두 개의 프레임 버퍼를 번갈아 사용합니다. 다른 탭, 캔버스, WebGPU, 합성기 등에 참조가 남은 버퍼는 덮어쓰지 않습니다. 재사용을 위해 보관하는 버퍼 용량은 모든 플레이어를 합쳐 최대 64MiB입니다. 이 한도에는 디코더와 화면에 이미 전달된 프레임의 메모리는 포함되지 않습니다. 일시 정지, 버퍼링, 종료나 오류 시 캐시의 참조를 해제합니다. 해상도가 바뀌거나 다른 플레이어가 용량을 사용 중인 경우에는 일반 할당 경로를 사용합니다.

## 재현 방법

[10비트 1080p와 4K 검사](../tests/media/highres/README.md)에서 AV1·H.265·H.266 샘플과 오프라인 검사 페이지를 생성할 수 있습니다.

저장소 루트에서 실행합니다. 아래 검사는 전체 디코더가 필요하므로 일반 `cargo test`에서는 건너뜁니다. Servo는 프로세스 전역 서비스를 사용하므로 웹뷰 검사를 별도 명령으로 실행하세요.

```sh
cargo test decode_media_fixtures -- --ignored --nocapture
cargo test inline_media_and_fragmented_mp4 -- --ignored --nocapture
cargo test inline_hls_vod_and_request_policy -- --ignored --nocapture
cargo test convert_downloaded_video_surfaces -- --ignored --nocapture
cargo test inline_video_playback_quality -- --ignored --nocapture
```

1. 파일별 동영상 디코딩 결과에서 160×96 크기의 BGRA 프레임 12개가 나오고 화상이 바뀌는지 확인합니다. 음성 트랙과 오디오 전용 파일은 PCM 데이터에 실제 신호가 있는지 검사합니다.
2. Python 3과 FFmpeg 7.1 이상으로 루프백 서버를 열어 Servo 웹뷰에서 영상 8개와 오디오 5개를 재생하고 분할 MP4 3종의 화면 픽셀 변화를 확인합니다.
3. HLS VOD 재생과 다른 출처·리디렉션·암호화·페이지 보안 정책에 따른 차단을 확인합니다. Python 실행 파일을 지정하려면 `PYTHON` 환경 변수를 사용하세요.
4. 합성한 8비트 NV12 및 10비트 P010 흑백 영상을 BGRA와 RGBA로 변환하고 픽셀을 확인합니다. 이 검사는 GPU가 없는 환경에서도 실행할 수 있습니다.
5. 12프레임 영상의 일시 정지, 재생 완료, 처음으로 이동, 다시 재생을 확인합니다. 재생이 끝난 뒤 0.75초, 0초, 0.25초로 각각 이동할 때 일시 정지 상태와 프레임 통계를 유지하고 다시 재생하면 새 프레임이 나와야 합니다.

배경 탭의 오디오와 비디오 진행은 [타임라인 검사](../tests/compat/animations/README.md)에서 확인합니다. 16초짜리 Ogg/Opus 파일을 HTTP 구간 요청으로 가져올 때 마지막 패킷이 재생 시작 위치로 잘못 쓰이는 경우도 검사합니다.

직접 RUB 창에서 확인하려면 다음 중 하나를 사용하세요.

- `python3 -m http.server --bind 127.0.0.1 --directory tests/media 8765` 실행 후 [기본 재생 검사](http://127.0.0.1:8765/?autoplay=1)를 엽니다. `<source type>` 선택, 재생 시작, 크기, 재생 시간과 종료 이벤트를 확인합니다. 성공하면 제목에 `RUB media PASS`가 표시됩니다. 같은 서버에서 [오디오 검사](http://127.0.0.1:8765/?audio=1&autoplay=1)를 열면 AAC, Opus, Vorbis, MP3, FLAC을 확인합니다.
- `python3 tests/media/stream.py --once` 실행 후 [분할 MP4 검사](http://127.0.0.1:8766/)를 엽니다. 서버는 6초 분량의 영상 중 3초만 먼저 보내고 웹뷰가 재생 진행을 알려야 나머지를 보냅니다. AV1·HEVC·VVC가 모두 끝까지 재생되면 제목이 `RUB stream PASS`로 바뀌고 서버가 종료 코드 0을 반환합니다.
- `python3 tests/media/hls.py --once` 실행 후 [HLS 검사](http://127.0.0.1:8767/)를 엽니다. MPEG-TS와 분할 MP4의 구간 재생, 범위 요청에 대한 HTTP 206·200 응답 처리와 잘못된 응답 이후 요청 중단을 검사합니다. 재생과 보안 정책 검사가 모두 통과하면 제목에 `RUB HLS PASS`가 표시됩니다.

샘플은 [generate.sh](../tests/media/generate.sh)로 합성한 영상과 440 Hz 테스트 음입니다. 재생에는 인코더가 필요 없습니다. 다시 만들 때는 FFmpeg의 libaom, libx264, libx265, libvpx, libopus, libvorbis, libmp3lame과 VVenC의 `vvencapp`이 필요합니다.

Linux에서 `python3 tests/media/stream_memory.py target/debug/rub`를 실행하면 별도 프로필과 Xvfb에서 64 Mbit/s의 9초짜리 합성 MP4를 재생합니다. FFmpeg의 libx264, Xvfb, xauth, xdotool과 `/proc` 읽기 권한이 필요합니다. 영상 전송 중 약 150 ms 간격으로 RUB 프로세스와 자식 프로세스의 메모리를 합산합니다. PSS는 공유 영역을 사용하는 프로세스 간에 분배하며 RSS 합계에는 중복이 있을 수 있습니다. 같은 환경과 빌드 설정을 사용해 비교하세요.

기본 검사는 길이를 미리 알 수 없는 `no-store` 응답을 보냅니다. 명령 끝에 `--cache-status 200` 또는 `--cache-status 206`을 붙이면 캐시가 허용된 전체 응답 또는 부분 응답을 보내고 길이를 명시합니다. 모든 모드에서 영상 요소를 제거한 뒤 3~5초 사이의 PSS 중앙값도 기록합니다.

### 미디어 메모리 A/B 측정

Debian 13 x86-64, Xvfb, 소프트웨어 렌더링, GStreamer 1.26.2, FFmpeg 7.1.5에서 각 릴리스 빌드에 같은 68.29 MiB 영상을 전송했습니다. A는 커밋 `ceae9b968f216691d297be5c901fc9b55a0e8afa`, B는 여기에 HLS 구간 지원과 HTTP 캐시·미디어 스트리밍 변경을 적용한 시험 빌드입니다. 각 실행에서 요청한 범위는 `bytes=0-`이며 영상 요청 1회로 끝까지 재생했습니다.

| 응답 | 전송 중 최대 PSS A | 전송 중 최대 PSS B | 영상 제거 후 PSS A | 영상 제거 후 PSS B |
| --- | ---: | ---: | ---: | ---: |
| HTTP 200 | 383.6 MiB | 309.7 MiB | 384.7 MiB | 288.5 MiB |
| HTTP 206 | 362.3 MiB | 317.8 MiB | 361.2 MiB | 300.3 MiB |

조합별 1회 측정값입니다. 최대 PSS는 영상 전송 중의 표본만 사용하므로 이후 수치가 더 클 수 있습니다. 프로세스 시작 시점, 공유 메모리와 시스템 부하에 따라 값이 달라집니다. 이 결과로 다른 장치나 사이트의 사용량을 예측할 수 없습니다.

두 실행 파일을 각각 `rub-a`와 `rub-b`로 준비한 뒤 같은 버전의 측정 스크립트로 비교합니다.

```sh
for status in 206 200; do
    for binary in ./rub-b ./rub-a; do
        python3 -B tests/media/stream_memory.py "$binary" --cache-status "$status"
    done
done
```

측정한 실행 파일의 SHA-256은 다음과 같습니다.

- A `b9322ce456fbfa88e76976b1323785ba147a7881115cd9b1d51342a6a52aa218`
- B `517f59d20b8d567fd2479ee17c1a4931e95b2eabd75f86209c32ccf19146457a`

## WebCodecs의 MP4 설정 정보 검사

`python3 -B tests/media/records.py --once`를 실행하고 RUB로 [WebCodecs 검사](http://127.0.0.1:8769/)를 여세요. 여섯 개의 합성 MP4에서 추출한 첫 키 프레임을 디코딩하고 타임스탬프, 크기와 픽셀을 확인합니다. 모두 통과하면 제목에 `RUB records PASS`가 표시됩니다. 검사 서버는 Python 표준 라이브러리와 `records.json`의 파일별 SHA-256·바이트 위치를 사용합니다. 검사 영상을 새로 만들 때만 FFmpeg 7.1 이상의 `ffprobe`로 `python3 -B tests/media/records.py --refresh`를 실행해 인덱스를 갱신하세요.

실행 파일 전체를 검사하려면 Windows에서 `python -B tests/platform/packaged.py target/release/rub-beta.exe`, Linux 데스크톱에서 `python3 -B tests/platform/packaged.py target/release/rub`를 실행하세요. 같은 브라우저와 임시 프로필로 웹 기능, WGSL 계산, WebGL 2 픽셀, 동영상 8개, 오디오 5개, 창과 워커의 WebCodecs, MP4 설정 정보를 차례로 확인합니다. `--software`를 추가하면 WebGPU가 비활성화됐는지도 검사합니다. 기본 모드에서 어댑터를 찾지 못하면 `no_adapter`로 기록합니다.

- HEVC는 `hvcC`와 길이 접두사가 있는 Main 및 Main 10 데이터를 검사합니다. 10비트 하드웨어 후보는 입력 프로필과 시스템 메모리로 내보낼 수 있는 10비트 출력 형식을 확인합니다. 기기별 지원은 실제 드라이버에 따라 다릅니다.
- VVC의 `vvc1`과 `vvi1`은 `vvcC`의 설정 레코드에서 SPS와 PPS를 읽습니다. 검사할 때 영상 데이터에 중복된 매개 변수 세트를 제거하므로 설정 정보가 실제로 필요합니다. 버전과 플래그가 모두 0인 FullBox 본문도 받습니다. 현재 범위는 4:2:0 Main 10 단일 영상이며 모든 VVC 프로필과 코덱 문자열을 해석하지는 않습니다.
- 8비트와 10비트 AV1 Main은 [W3C의 WebCodecs AV1 등록 규격](https://w3c.github.io/webcodecs/av1_codec_registration.html)에 따라 `description`에 넣은 `av1C`를 사용하지 않습니다. 키 프레임에는 시퀀스 헤더가 있어야 합니다. 이 검사에는 헤더를 뺀 입력이 거부되는지도 포함됩니다.
- WebCodecs로 읽어 들인 10비트 영상도 현재 출력은 채널당 8비트인 RGBA입니다. HDR 화면 출력이나 10비트 원본의 보존을 확인하는 검사는 아닙니다.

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
- HLS의 `EXT-X-BYTERANGE`와 분할 MP4의 `EXT-X-MAP` 구간을 지원합니다. 첫 구간과 초기화 정보에는 시작 위치를 명시해야 합니다. 같은 URL의 직전 구간을 바로 이어 읽을 때만 시작 위치를 생략할 수 있습니다. 압축되지 않은 응답의 길이와 요청 범위를 대조합니다. 서버가 범위 요청을 무시하면 길이가 16 MiB 이하로 명시된 전체 응답에서 해당 구간만 사용합니다. 범위나 길이가 틀리면 추가 요청 없이 중단합니다.
- HLS 라이브·자동 화질 전환·별도 오디오 트랙·불연속 구간과 EME 기반 DRM은 지원하지 않습니다. 위 검사로 Media Source Extensions나 WebCodecs를 사용하는 사이트 또는 MPEG-DASH의 호환성을 판단할 수 없습니다.
- 별도 다운로드 기능은 사용자가 미디어 목록을 열 때 HLS 정보를 조회합니다. 일반 탭에서 현재 문서와 출처가 같은 대상에 한해 쿠키 경로를 확인합니다. 리디렉션이 다른 출처로 넘어가면 인증 정보를 전달하지 않으며 시크릿 탭에서는 일반 프로필 쿠키를 읽지 않습니다.
- GStreamer 1.26.2에서 재생 준비 중 바로 창을 닫거나 탐색이 진행 중일 때는 종료 처리와 관련한 경고가 기록될 수 있습니다.
