<img src="assets/icon/linux/rub-128.png" width="64" align="right" alt="RUB">

# RUB 베타

Windows와 Linux에서 같은 Rust 웹뷰를 쓰는 RUB 실험판입니다. 탭, 주소창과 팝업을 RUB가 관리하고 웹페이지는 [Servo 0.9](https://servo.org/)가 그립니다. 이 브랜치의 실행 파일은 WebView2와 WebKitGTK를 사용하지 않습니다. Servo의 렌더링·네트워크·미디어·DOM 코드는 RUB에 맞게 수정했습니다. JavaScript에는 SpiderMonkey, 미디어에는 GStreamer 등 네이티브 라이브러리도 사용합니다.

[안정판 다운로드](https://github.com/cailet0422/RUB/releases/latest) · [v0.5.0-beta.1 다운로드](https://github.com/cailet0422/RUB/releases/tag/v0.5.0-beta.1) · [표준 비교](docs/benchmarks/standards/README.md) · [메모리 측정](docs/memory.md) · [렌더링 호환성](docs/compatibility.md) · [코덱 검사](docs/media.md) · [페이지 도구](docs/engine-tools.md) · [확장앱 호환성](docs/extensions.md)

## 안정판에서 베타로 전환하기

1. RUB v0.4.7 이상에서 **설정 → 시스템 → 업데이트 채널**을 엽니다. 주소창에 `rub://settings#system`을 입력해도 됩니다.
2. **베타**를 선택한 뒤 표시되는 버전과 변경 사항을 확인합니다. 채널을 바꾸면 사용 가능한 최신 베타를 확인합니다.
3. **다운로드**를 누릅니다. 새 실행 파일 검사가 끝나면 **다시 시작**을 누릅니다. 같은 방법으로 **안정판**을 선택하면 v0.4.7 이상으로 복귀합니다.

안정판 사용자는 기본적으로 계속 안정판을 받습니다. 새 베타 실행 파일을 직접 쓰는 새 프로필의 기본값은 베타입니다. 기존 프로필에서 이미 선택한 채널은 유지됩니다. 채널 전환은 다운로드와 재시작을 직접 요청해야 합니다. 같은 채널에서 자동 업데이트를 켜면 시작 후와 이후 6시간마다 새 버전을 확인하고 준비된 업데이트를 종료 시 적용합니다.

**전환 전에 중요한 데이터를 백업하세요.** 같은 RUB 프로필에서는 설정, 북마크, 방문 기록, 탭 목록 등을 공유합니다. 엔진별 쿠키와 사이트 저장소는 분리되어 있으므로 웹사이트에 다시 로그인해야 할 수 있습니다. 페이지의 입력 내용과 재생 위치는 복구되지 않을 수 있습니다. 별도 환경에서만 시험하려면 포터블 버전을 새 폴더에 푸세요.

## 설치 파일

[GitHub Releases](https://github.com/cailet0422/RUB/releases)에서 `Pre-release` 표시와 `-beta.N`이 있는 버전을 고르세요.

| 운영체제 | 설치형 | 포터블 | 자동 업데이트용 파일 |
| --- | --- | --- | --- |
| Windows x64 | `RUB-Setup-v…-windows-x64.exe` | `RUB-v…-portable-windows-x64.zip` | `rub-beta.exe` |
| Linux x64 | `rub_…-beta.N_amd64.deb` | `RUB-v…-portable-linux-x64.tar.gz` | `rub-beta-linux-x64` |

- Windows 10·11 x64용 단일 파일에는 엔진, ANGLE과 GStreamer가 들어 있습니다. 처음 실행할 때 `%LOCALAPPDATA%\RUB-runtime`에 검증한 런타임을 풀기 때문에 추가 디스크 공간이 필요합니다. [Windows 패키지 구조와 캐시](packaging/windows/launcher/README.md)를 참고하세요.
- Linux 베타 빌드는 Debian 13 x64에서 검사합니다. 다운로드 폴더에서 `sudo apt install ./rub_…_amd64.deb`로 실제 파일을 지정하세요. 포터블과 단일 실행 파일도 [런타임 의존성](packaging/linux/control)이 필요합니다. AV1 재생을 위해 libdav1d7을 설치하세요. H.266은 GStreamer 1.26 이상과 VVC 디코더가 포함된 libav 플러그인이 필요합니다.
- 포터블은 압축을 풀고 Windows에서 `RUB\rub.exe`, Linux에서 `RUB/rub`를 실행하세요. 실행 파일 옆의 `RUB-portable.txt`가 있으면 해당 폴더의 `Data`에 프로필을 저장합니다. 일반 설치에서는 Windows `%LOCALAPPDATA%\RUB`, Linux `~/.local/share/RUB`를 사용합니다.
- 업데이트는 GitHub 릴리스의 태그와 채널, 플랫폼별 파일명, 크기와 SHA-256을 검사하고 새 프로그램이 지정된 버전으로 실행되는지 확인합니다. 쓰기 권한이 없는 설치 위치에서는 릴리스 페이지를 이용하세요. `.deb` 사용자는 패키지 관리자로 업데이트해야 합니다. 이전 버전으로 돌아갈 때는 패키지 관리자에서 버전 변경 안내를 확인하세요.

## 브라우저 기능

| 기능 | 베타에서의 동작 |
| --- | --- |
| 브라우징 | 탭·창, 시크릿 창, 세션 복원, 뒤로·앞으로 목록, 사이트별 배율, 주소창 검색, 북마크 폴더, 방문 기록, 테마와 다크 모드 |
| 파일 | 다운로드 분류·검색, 페이지에서 만든 Blob·data 파일 저장, PDF와 오피스 문서 뷰어, 화면·영역·전체 페이지 캡처, 동영상 저장 및 외부 도구 연동 |
| 페이지 도구 | 페이지 찾기, 현재 HTML 확인과 저장, PDF 인쇄, 읽기 전용 DOM 검사기, 프로세스 메모리와 탭 상태를 보여 주는 작업 관리자 |
| 차단과 확장 | Rust 광고 차단, EasyList·EasyPrivacy 갱신, 선택한 사이트에 제한된 확장앱 권한과 설치 파일 무결성 검사 |
| 그래픽 | WebRender, Windows ANGLE, WebGL 2, WebGPU와 WGSL 연산, 오프스크린 캔버스, 소프트웨어 렌더링 경로 |
| 웹 API | WebAssembly SIMD, Web Crypto, IndexedDB, Web Workers, Web Audio, WebSocket, URLPattern, 압축 스트림, 선택적으로 WebRTC 데이터 채널 |
| 페이지 표시 | 가변 글꼴, AVIF, SVG, CSS `aspect-ratio`와 `backdrop-filter`, 컨테이너 쿼리, 서브그리드, 다단 편집, 스크롤 스냅, CSS Typed OM, `@function`과 `if()` 등 [엔진별 지원 범위](docs/compatibility.md) |
| 미디어 | AV1, H.265, H.266, H.264, VP8·VP9 등 HTML 미디어 재생, 제한된 WebCodecs 디코더, MediaCapabilities, MSE와 HLS VOD |
| 메모리 | 같은 창의 탭이 WebRender와 렌더 타깃을 공유합니다. 뷰포트에 맞춘 텍스처 크기, 백그라운드 탭 절전·해제, 지연 복원과 미디어 버퍼 제한을 사용합니다. |

[기기별 검사 페이지](docs/device/README.md)에서 AV1·H.265·H.266 샘플과 WebGL 2, WebGPU 등 실제 실행 결과를 점검할 수 있습니다. 포터블 패키지에도 `docs/device`를 포함합니다.

`rub://about`에서 **연산 테스트**를 누르면 어댑터를 요청하고 실제 WGSL 계산 결과를 읽습니다. 정상 결과는 `7, 14, 21, 28`입니다. 소프트웨어 어댑터에서도 실행될 수 있습니다. 일반 창에서 영상을 재생한 뒤에는 최근 프레임을 출력한 디코더와 픽셀 형식을 같은 화면에서 확인할 수 있습니다. 명령행 `--media-info`는 코덱별 디코더 후보를 보여 줍니다. 하드웨어 가속을 끄거나 `--no-hw-accel`로 실행하면 GPU 경로의 차이를 확인할 수 있습니다.

## 베타에서 주의할 점

- Servo의 웹 표준 구현은 개발 중입니다. 복잡한 사이트는 레이아웃·입력·재생 동작이 달라질 수 있습니다. 확장앱은 Manifest V2·V3의 일부 API를 지원합니다. 이전 확장앱을 별도 폴더로 가져와 꺼 둡니다. [권한 검토와 활성화](docs/extensions.md)는 채널별로 관리됩니다.
- WebGPU와 가속 디코딩은 드라이버에 따라 다릅니다. 코덱별 프로필·비트 심도·컨테이너·하드웨어 조합을 모두 보장하지 않습니다. Linux에서는 종료 중 충돌을 피하기 위해 Servo의 VA/VA-API 제외 설정을 유지합니다. DRM 콘텐츠, 라이브 HLS와 자동 화질 전환은 지원하지 않습니다. [세부 미디어 지원 범위](docs/media.md)를 확인하세요.
- Windows에서는 HTTPS 로그인 화면에서 주소창의 열쇠 버튼을 누르고 저장된 계정을 선택하면 비밀번호를 입력합니다. 베타에서 자동 입력은 중지되며 안정판의 자동 입력 설정은 유지됩니다. Linux 베타는 Windows의 비밀번호 저장소를 사용하지 않습니다.
- 기본 실행은 프로세스를 공유합니다. 프로세스별 보안 격리가 필요한 업무나 민감한 사이트에는 안정판을 권장합니다. 서비스 워커와 카메라·마이크 등 기기 접근은 비활성화되어 있습니다. WebRTC 데이터 채널은 사용자가 켠 경우에만 사용할 수 있으며 시크릿 창이나 프록시를 사용하는 환경에서는 차단됩니다.
- Windows는 명시한 시스템 프록시나 PAC 주소를, Linux는 환경 변수 기반 시스템 프록시를 사용합니다. 직접 연결과 수동 HTTP·HTTPS·SOCKS 설정도 지원합니다. 설정을 변경하면 재시작하세요. 잘못된 수동 구성은 연결을 차단합니다. 외부 도구의 네트워크 설정은 각 프로그램에서 확인하세요.

## 직접 빌드하기

안정판 소스는 [main](https://github.com/cailet0422/RUB/tree/main), 이 버전의 소스는 [rust-webview](https://github.com/cailet0422/RUB/tree/rust-webview)에 있습니다. 최신 안정 Rust 툴체인을 사용하세요. 배포본과 같은 H.266 디코더를 포함하려면 [VVdeC 빌드 방법](docs/media.md#h266-소프트웨어-디코더)에 따라 `fast-vvc`를 켭니다. Linux와 Windows 모두 릴리스 빌드에 상당한 디스크 공간이 필요합니다.

### Linux

Debian 13 x64에서 시스템 의존성과 테스트 도구를 설치합니다. 아래 테스트는 독립적인 가상 X11 화면과 임시 프로필을 사용합니다.

```sh
sudo bash packaging/linux/dependencies.sh --tests
cargo build --release --locked
cargo test --release --locked
bash packaging/linux/smoke.sh
bash packaging/linux/package.sh
```

### Windows

Visual Studio 2022의 x64 C++ 개발 환경, Windows SDK, LLVM과 같은 버전의 libclang, Rust MSVC x64, GStreamer 1.26.11 MSVC x86_64 전체 런타임·개발 패키지를 준비하세요. Visual Studio x64 개발자 PowerShell에서 실행합니다.

```powershell
./packaging/windows/build.ps1 -RunTests
./packaging/windows/bundle.ps1
python -B tests/platform/packaged.py target/release/rub-beta.exe
./packaging/windows/package.ps1
```

개발 프로필은 `RUB_DATA_DIR`로 분리할 수 있습니다. 이 경로를 재정의한 경우와 디버그 빌드에서는 일반 자동 업데이트가 비활성화됩니다. 빌드와 별도로 `RUB_UI_DIR`을 지정하면 개발 중인 화면 리소스를 사용합니다.

## 단축키

| 키 | 동작 |
|----|------|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | 새 탭 / 탭 닫기 / 마지막으로 닫은 탭(원래 위치) 또는 창 다시 열기 |
| Ctrl+N / Ctrl+Shift+N / Ctrl+Shift+W | 새 창 / 새 시크릿 창 / 현재 창 닫기 |
| Ctrl+Shift+A | 열린 탭 검색 |
| Ctrl+Tab, Ctrl+PgUp/PgDn, Ctrl+1~9 | 탭 이동 (Ctrl+Shift+PgUp/PgDn으로 현재 탭 좌우 이동) |
| Ctrl+L, Alt+D, F6, Ctrl+E, Ctrl+K | 주소창 포커스 (`Ctrl+Enter`로 `www.<입력>.com` 자동 완성) |
| Ctrl+F / F3, Shift+F3 / Ctrl+G | 페이지 내 검색 / 다음·이전 일치 항목 |
| F5, Ctrl+R / Ctrl+Shift+R, Ctrl+F5 | 새로고침 / 캐시 무시 강력 새로고침(Shift+클릭) |
| Ctrl+S / Ctrl+U / Ctrl+P | 페이지 저장(HTML) / 현재 HTML 보기 / PDF로 인쇄 |
| Ctrl+D / Ctrl+Shift+D / Ctrl+Shift+B / Ctrl+Shift+O | 북마크 추가 / 모든 탭 북마크 / 북마크바 / 북마크 관리 |
| Ctrl+J / Ctrl+H / Ctrl+Shift+Delete | 다운로드 정리함 / 방문 기록(최근에 닫은 탭 포함) / 인터넷 사용 기록 삭제 |
| F12, Ctrl+Shift+I / Shift+Esc | 읽기 전용 DOM 검사기 / 작업 관리자 |
| Alt+F, Alt+E | 브라우저 메뉴 열기 |
| Ctrl+O / Ctrl+Shift+S / F11 | 파일 열기(문서 뷰어) / 영역 캡처 / 전체 화면 |

Windows에서는 웹페이지에서 마우스 오른쪽 버튼을 누른 채 드래그한 뒤 놓으면 제스처가 실행됩니다. ←/→는 뒤로/앞으로, ↑/↓는 페이지 맨 위/맨 아래, ↑↓는 새로고침, ↓→는 탭 닫기, ↓↑는 새 탭, →←는 닫은 탭 다시 열기, ←↑/→↑는 이전/다음 탭입니다.

웨일에서 내보낸 북마크 파일은 `Ctrl+Shift+O` → 가져오기 → 파일에서 (HTML / JSON)로 불러올 수 있습니다. 가져온 북마크는 기본적으로 북마크바로 바로 불러오며, 이미 북마크가 있는 경우에는 덮어씌우기 또는 기존 북마크에 추가를 선택할 수 있습니다.

`Ctrl+T`나 탭 바의 ＋ 버튼으로 새 탭을 열면 주소창이 바로 입력을 받습니다. Ctrl+휠로 조절한 배율은 같은 사이트에 다시 방문할 때 적용됩니다. 주소창 옆 배율을 클릭하면 100%로 돌아갑니다.

Windows에서 외부 앱의 링크를 RUB로 열려면 RUB의 설정 → 시스템에서 기본 브라우저 등록을 누른 뒤 Windows 기본 앱에서 RUB를 HTTP와 HTTPS에 연결하세요. 단일 실행 파일을 옮긴 경우에는 새 위치에서 RUB를 한 번 열어 등록 경로를 갱신하세요.

## 소스와 라이선스

`src/engine/`에 웹뷰, 합성, 입력, 페이지 권한, 미디어와 탐색 제어가 있습니다. `vendor/`에는 수정한 Servo 구성 요소, [selectors 0.43.0](vendor/selectors/RUB-PATCH.md), Stylo 0.25.0([Mozilla Public License 2.0](vendor/servo-paint/LICENSE)), Taffy 0.16.1([MIT](vendor/taffy/LICENSE))이 있습니다. [렌더링 라이브러리 고지](docs/render-licenses.md)에서 AVIF 파서와 관련 의존성도 확인할 수 있습니다. 배포된 버전에 해당하는 태그에서 전체 수정 소스를 받을 수 있습니다. 8비트와 10비트 영상의 픽셀 변환에는 [yuv 0.8.23](docs/yuv-license.md)을 사용합니다. H.266 재생을 위해 배포본에 [VVdeC 3.3.0](docs/vvdec-licenses.md)을 포함합니다. Windows 미디어 라이브러리와 배포 조건은 [NOTICE](packaging/windows/launcher/NOTICE.txt)와 함께 제공하는 라이선스 파일을 확인하세요.
