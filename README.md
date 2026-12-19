<img src="assets/icon/linux/rub-128.png" width="64" align="right" alt="RUB">

# RUB — Rust로 만든 가벼운 웹 브라우저

Windows와 Linux용 브라우저입니다. 화면(탭·주소창·메뉴)과 모든 기능은 Rust로 직접 만들었고,
웹페이지를 그리는 엔진은 운영체제에 이미 있는 것을 씁니다 — **Windows는 Microsoft Edge WebView2 런타임,
Linux는 WebKitGTK**. 그래서 브라우저 엔진을 통째로 들고 다니지 않고, 실행 파일 하나(약 5MB)로 동작합니다.

## 기능

| 기능 | 내용 |
|------|------|
| 확장앱 | Chrome 웹 스토어 설치(원래 ID 유지), Firefox 부가기능 설치 시 자동 변환, .crx/.xpi/.zip/폴더 설치, 툴바 고정·팝업·옵션 |
| 문서 뷰어 | PDF, DOCX, PPTX, XLSX, HWPX, HWP(텍스트), TXT·MD·CSV·JSON |
| 캡처 | 영역 선택 / 보이는 화면 / 전체 페이지, 클립보드 복사 (`Ctrl+Shift+S`) |
| 다운로드 정리함 | 종류별 분류, 색 라벨, 즐겨찾기, 검색, 폴더로 정리, 휴지통 삭제 |
| 시작 페이지 | 기본 배경은 라이트 흰색·다크 검은색 단색, 웨일 스타일 배경과 바로가기, 인기 사이트 65개 디자인 버튼, Gemini·ChatGPT·Claude 버튼 |
| 검색 | 기본 Google, NAVER·DuckDuckGo·Bing·Daum 등 선택, 검색어 추천 |
| 페이지 배율 | Ctrl+휠 또는 메뉴로 조절, 주소창 옆에 표시, 사이트별 저장 |
| 페이지 내 검색 | 네이티브 찾기 바(`Ctrl+F`, `F3`/`Shift+F3`, `Ctrl+G`), 일치 개수 표시, 대소문자 구분 |
| 북마크 | 폴더, 북마크바(우클릭 컨텍스트 메뉴 · URL/링크 드래그 추가 · 드래그 순서/폴더 이동), 모든 탭 북마크(`Ctrl+Shift+D`), 웨일·Chrome·Edge 북마크 가져오기, 북마크 HTML 가져오기·내보내기 |
| 광고 차단 | Windows에서 Brave의 Rust 엔진으로 광고·추적 요청을 차단하고 새로 생긴 광고 영역을 숨깁니다. EasyList와 EasyPrivacy는 브라우저와 별도로 갱신됩니다. 주소창 방패에서 사이트별 차단, 목록 업데이트, 이전 목록 복원을 할 수 있습니다. |
| 마우스 제스처 · 링크 | Windows 웹페이지 우클릭 드래그 제스처(←/→/↑/↓/↑↓/↓→/↓↑/→←/←↑/→↑), 링크 호버 주소 미리보기, 휠클릭·Ctrl+클릭 백그라운드 새 탭 열기 |
| 동영상 저장 | 재생 중인 동영상 감지, MP4·HLS(m3u8) 저장, yt-dlp 연동 |
| 비밀번호 관리 | 로그인 시 저장 제안, 자동 입력, `rub://passwords` 관리(검색·편집·약한/재사용 비밀번호 표시·CSV 가져오기/내보내기). Windows 계정으로 암호화, 보기·복사 전 Windows Hello 확인 |
| 창 · 탭 | 새 창 / 시크릿 창 / 모바일 창, 탭 고정(핀)·가로 스크롤·삽입 위치 표시선, 탭 드래그 미리보기·분리·다른 창 합치기, 열린 탭 주소창 전환, 뒤로/앞으로 우클릭 이동 기록 |
| 작업 표시줄 점프 목록 | 자주 방문한 페이지, 최근에 닫은 탭, 새 창·새 시크릿 창·새 모바일 창 |
| 테마 꾸미기 | 프리셋 14종, 강조색(Windows 강조색), 탭 바·툴바 색, 탭 모양 4종, 둥글기, 화면 밀도, 주소창 모양, 글꼴, 탭 바 이미지, Chrome 웹 스토어 테마 가져오기, 테마 코드 공유 |
| 다크 모드 · 언어 | 시스템/라이트/다크, 한국어·English·日本語 |
| 성능 설정 | 하드웨어 가속, 백그라운드 탭 절전·메모리 해제 시간 조정. Windows에서는 메모리가 부족할 때 오래 안 본 탭부터 절전하며, 재생 중인 탭과 절전 예외 사이트는 계속 실행됩니다. |
| 설치한 웹 앱(PWA) | Windows에서 바탕화면 바로가기나 브라우저 메뉴로 같은 앱을 다시 열면 기존 창으로 전환합니다. 최소화된 창도 복원합니다. |
| 외부 도구 | yt-dlp·ffmpeg 경로 지정, 또는 PATH·winget·scoop·chocolatey·`C:\ffmpeg` 등에서 자동 찾기 |
| 자동 업데이트 | GitHub 릴리즈를 6시간마다 확인, 미리 받아 SHA-256 검증 후 다시 시작할 때 교체(탭 복원) |
| 기본 브라우저 | 설정에서 한 번에 등록하고 Windows 기본 앱 설정으로 연결 (http·https, HTML·PDF 등) |

**가벼움**: 브라우저 본체 메모리 약 5MB, 안 보는 탭은 저메모리 → 절전 → 메모리 해제, 세션 복원 시 누른 탭만 불러옴.

## 업데이트 채널

v0.4.7부터 **설정 → 시스템 → 업데이트 채널**에서 안정판과 베타를 선택할 수 있습니다. 안정판의 기본 엔진은 기존과 같습니다. 베타를 선택한 경우에만 실험 중인 [Rust 웹뷰](https://github.com/cailet0422/RUB/tree/rust-webview)가 표시됩니다. 다른 채널로 바꿀 때는 버전을 확인한 뒤 직접 다운로드하고 다시 시작하세요. 베타에서 안정판을 선택하면 v0.4.7 이상으로 돌아올 수 있습니다.

같은 채널의 자동 업데이트를 켜면 시작 직후와 6시간마다 새 버전을 확인합니다. GitHub가 제공한 SHA-256과 파일 길이를 확인한 뒤 새 프로그램을 별도로 실행해 필요한 라이브러리를 검사합니다. 정상 종료하거나 업데이트 후 다시 시작할 때 교체합니다. 쓰기 권한이 없는 설치 폴더에서는 릴리스 페이지를 안내합니다.

웹뷰가 바뀌면 로그인 쿠키, 웹사이트 저장소와 확장 프로그램의 호환성이 달라집니다. 기존 WebView2와 WebKitGTK 프로필은 보존하며 베타 엔진으로 자동 복사하지 않습니다. 북마크와 세션 등 RUB 데이터는 공유합니다. 중요한 자료는 전환 전 백업하세요.

## 설치

[Releases](../../releases)에서 고르세요.

| 파일 | 설명 |
|------|------|
| `RUB-Setup-v…-windows-x64.exe` | **Windows 설치형.** 폴더를 고르지 않으면 `%LOCALAPPDATA%\Programs\RUB`에, 폴더를 고르면 그 안의 `RUB` 폴더에 설치합니다. 시작 메뉴·바탕 화면 바로 가기, "앱 및 기능"에서 제거. 관리자 권한 필요 없음 |
| `RUB-v…-portable-windows-x64.zip` | **Windows 포터블.** 압축을 풀고 `RUB\rub.exe` 실행. 모든 데이터가 `RUB\Data`에 저장되어 폴더째 옮길 수 있음 |
| `rub_…_amd64.deb` | **Linux 설치형**(Ubuntu/Debian). `/opt/RUB`에 설치되고 앱 메뉴에 등록 — `sudo apt install ./rub_…_amd64.deb` |
| `RUB-v…-portable-linux-x64.tar.gz` | **Linux 포터블.** 풀고 `RUB/rub` 실행. 데이터는 `RUB/Data`에 |
| `rub.exe`, `rub-linux-x64` | 실행 파일만(자동 업데이트가 받는 파일). 데이터는 사용자 폴더에 |

- 필요: Windows 10/11 (WebView2 런타임 — Windows 11은 기본 포함) / Linux: WebKitGTK 4.1 (Ubuntu 22.04 이상의 `libwebkit2gtk-4.1-0`)
- 선택: `yt-dlp`, `ffmpeg`가 있으면 동영상 저장 기능이 넓어집니다(설정 → 동영상에서 경로 지정·자동 찾기).
- 새 버전이 나오면 자동으로 업데이트됩니다(설치형·포터블·실행 파일). 쓰기 권한이 없는 곳(Program Files, .deb의 `/opt/RUB`)에서는 릴리즈 페이지로 안내만 합니다 — .deb는 새 .deb로 업데이트하세요.
- 제거: Windows는 설정 → 앱 → RUB(또는 `rub.exe --uninstall`), Linux는 `sudo apt remove rub`.

## 빌드

```powershell
cargo build --release                 # Windows: target\release\rub.exe
.\packaging\windows\package.ps1       # 설치형·포터블·실행 파일을 dist\에
```

```bash
# Linux (Ubuntu): sudo apt install libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev
cargo build --release && bash packaging/linux/package.sh   # .deb·포터블을 dist/에
```

Linux 버전은 GitHub Actions(`.github/workflows/linux.yml`)에서 빌드하고, 가상 화면에서 실행해 확인합니다.

## 단축키

| 키 | 동작 |
|----|------|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | 새 탭 / 탭 닫기 / 마지막으로 닫은 탭(원래 위치) 또는 창 다시 열기 |
| Ctrl+N / Ctrl+Shift+N / Ctrl+Shift+W | 새 창 / 새 시크릿 창 / 현재 창 닫기 |
| Ctrl+Shift+A | 열린 탭 검색 |
| Ctrl+Tab, Ctrl+PgUp/PgDn, Ctrl+1~9 | 탭 이동 (Ctrl+Shift+PgUp/PgDn: 현재 탭 좌/우 이동) |
| Ctrl+L, Alt+D, F6, Ctrl+E, Ctrl+K | 주소창 포커스 (`Ctrl+Enter`: `www.<입력>.com` 자동 완성) |
| Ctrl+F / F3, Shift+F3 / Ctrl+G | 페이지 내 검색 / 다음·이전 일치 항목 |
| F5, Ctrl+R / Ctrl+Shift+R, Ctrl+F5 | 새로고침 / 캐시 무시 강력 새로고침(Shift+클릭) |
| Ctrl+S / Ctrl+U / Ctrl+P | 페이지 저장(`.mhtml`/`.html`) / 페이지 소스 보기 / 인쇄 |
| Ctrl+D / Ctrl+Shift+D / Ctrl+Shift+B / Ctrl+Shift+O | 북마크 추가 / 모든 탭 북마크 / 북마크바 / 북마크 관리 |
| Ctrl+J / Ctrl+H / Ctrl+Shift+Delete | 다운로드 정리함 / 방문 기록(최근에 닫은 탭 포함) / 인터넷 사용 기록 삭제 |
| F12, Ctrl+Shift+I / Shift+Esc | 개발자 도구 / 작업 관리자 |
| Alt+F, Alt+E | 브라우저 메뉴 열기 |
| Ctrl+O / Ctrl+Shift+S / F11 | 파일 열기(문서 뷰어) / 영역 캡처 / 전체 화면 |

Windows에서는 웹페이지에서 마우스 오른쪽 버튼을 누른 채 드래그한 뒤 놓으면 제스처가 실행됩니다. ←/→는 뒤로/앞으로, ↑/↓는 페이지 맨 위/맨 아래, ↑↓는 새로고침, ↓→는 탭 닫기, ↓↑는 새 탭, →←는 닫은 탭 다시 열기, ←↑/→↑는 이전/다음 탭입니다.

웨일에서 내보낸 북마크 파일은 `Ctrl+Shift+O` → 가져오기 → 파일에서 (HTML / JSON)로 불러올 수 있습니다. 가져온 북마크는 기본적으로 북마크바로 바로 불러오며, 이미 북마크가 있는 경우에는 덮어씌우기 또는 기존 북마크에 추가를 선택할 수 있습니다.

`Ctrl+T`나 탭 바의 ＋ 버튼으로 새 탭을 열면 주소창이 바로 입력을 받습니다. Ctrl+휠로 조절한 배율은 같은 사이트에 다시 방문할 때 적용됩니다. 주소창 옆 배율을 클릭하면 100%로 돌아갑니다.

Windows에서 외부 앱의 링크를 RUB로 열려면 RUB의 설정 → 시스템에서 기본 브라우저 등록을 누른 뒤 Windows 기본 앱에서 RUB를 HTTP와 HTTPS에 연결하세요. 단일 실행 파일을 옮긴 경우에는 새 위치에서 RUB를 한 번 열어 등록 경로를 갱신하세요.

## 구조

```
src/
  main.rs        시작, 단일 실행(창은 모두 한 프로세스)
  app.rs         창·탭·레이아웃·동작
  hooks.rs       웹뷰 공통 (hooks_win.rs: WebView2, hooks_gtk.rs: WebKitGTK)
  ipc.rs         UI ↔ Rust 명령 (rub.app 출처만 허용)
  popup.rs       메뉴·추천·알림·확장앱 팝업
  protocol.rs    rub:// 내부 페이지 서버
  passwords.rs   비밀번호 저장소(DPAPI)·격리된 스크립트·Windows Hello
  jumplist.rs    작업 표시줄 점프 목록
  updater.rs     GitHub 릴리즈 자동 업데이트
  defaultbrowser.rs  기본 브라우저 등록
  instance.rs    두 번째 실행을 기존 창으로 넘기기 (Linux: instance_unix.rs)
  setup.rs       Windows 설치·제거 (설치 파일 = 이름이 RUB-Setup인 rub.exe)
  icon.rs        도트 루비 아이콘 (assets/icon, make_icons.py로 생성)
  docview.rs     문서 → HTML 변환
  extensions.rs  확장앱·크롬 테마 설치
  media.rs / downloads.rs / capture.rs / store.rs
ui/              탭바(chrome), 팝업(popup), 내부 페이지(pages)
```

데이터는 `%LOCALAPPDATA%\RUB`(Linux: `~/.local/share/RUB`)에 저장됩니다. 실행 파일 옆에 `RUB-portable.txt`가 있으면 포터블 모드로, 옆의 `Data` 폴더에 저장합니다(예전 이름 BRRR의 데이터는 처음 실행할 때 자동으로 옮겨집니다).
개발할 때는 `RUB_UI_DIR`, `RUB_DATA_DIR`, `RUB_DEBUG_PORT` 환경 변수로 UI 폴더·데이터 폴더·디버그 포트를 바꿀 수 있습니다.

## 알아둘 점

- **Linux 버전**은 WebKitGTK를 써서 확장앱(크롬·파이어폭스), 비밀번호 저장, 작업 표시줄 점프 목록, 작업 관리자는 아직 없습니다. 창 제목 표시줄은 데스크톱 환경의 것을 씁니다.

- 웹 엔진은 크로미움 계열(WebView2)입니다. 크롬 확장앱을 쓰려면 크로미움 엔진이 필요하기 때문입니다. 대신 크로미움을 따로 포함하지 않아 브라우저 자체는 가볍습니다.
- Windows의 내장 광고 차단은 EasyList, EasyPrivacy와 국내 사이트용 규칙을 사용합니다. 유튜브에서는 첫 동영상의 플레이어 데이터에도 필터를 적용합니다. [번들 필터 및 라이선스](assets/adblock/README.md)
- 일부 확장앱 API(툴바 아이콘 클릭만으로 동작하는 기능 등)는 제한될 수 있습니다.
- HWP(구버전)는 텍스트 위주로 표시됩니다.
- DRM으로 보호된 영상은 저장하지 않습니다. 저작권이 있는 콘텐츠는 권리자가 허락한 경우에만 저장하세요.
