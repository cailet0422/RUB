# BRRR — Rust로 만든 가벼운 웹 브라우저

Windows용 브라우저입니다. 화면(탭·주소창·메뉴)과 모든 기능은 Rust로 직접 만들었고,
웹페이지를 그리는 엔진은 **Windows에 이미 설치된 Microsoft Edge WebView2 런타임**을 사용합니다.
그래서 Whale·Chrome처럼 수백 MB짜리 Chromium을 따로 들고 다니지 않고, 실행 파일 하나(약 10MB)로 동작합니다.

## 기능

| # | 요청 | 구현 |
|---|------|------|
| 1 | Chrome / Firefox 확장앱 | Chrome 웹 스토어 주소/ID로 설치(CRX3 해석, 원래 ID 유지), Firefox 부가기능(addons.mozilla.org) 설치 시 Manifest V3로 자동 변환 + `browser.*` 호환층 주입, .crx/.xpi/.zip/폴더 설치. 스토어 페이지에서는 주소창 옆에 **BRRR에 추가** 버튼이 뜹니다. 툴바 고정, 켜기/끄기, 옵션, 삭제, 확장앱 팝업 지원 |
| 2 | 문서 뷰어 | PDF(내장 뷰어), DOCX, PPTX, XLSX, HWPX, HWP(텍스트), TXT/MD/CSV/JSON 등. 다운로드한 문서·`Ctrl+O`·파일 드래그로 열기. 확대/축소, 인쇄, 종이 색, 기본 앱으로 열기 |
| 3 | 캡처 버튼 | 영역 선택 / 보이는 화면 / 전체 페이지(스크롤 끝까지). 저장 + 클립보드 복사, `Ctrl+Shift+S` |
| 4 | 다운로드 정리 | 종류별 자동 분류, 라벨(색상) 지정·드래그로 라벨 붙이기, 즐겨찾기, 검색/정렬, 종류·라벨 이름 폴더로 파일 정리, 휴지통 삭제, 없는 파일 정리 |
| 5 | 웨일 같은 시작 페이지 | 청록 행성 배경(레퍼런스 재현) + 프리셋 배경 8종 + 내 사진, 바로가기 그리드(드래그 정렬, 편집), 기존 웨일 바로가기 13개 기본 탑재 |
| 6 | 검색 엔진 | 기본 Google, 설정에서 NAVER·DuckDuckGo·Bing·Daum·Brave·Ecosia·Yahoo! JAPAN·사용자 지정. 검색어 추천 |
| 7 | 북마크 폴더 | 북마크바(폴더 드롭다운), 북마크 관리자(폴더 트리, 드래그 이동), **웨일·Chrome·Edge 북마크 가져오기** |
| 8 | 동영상 다운로드 | 페이지에서 재생되는 동영상을 자동 감지(툴바 배지). MP4/WebM 직접 저장, HLS(m3u8) 화질 선택 + AES-128 복호화 + 분리 오디오 병합(ffmpeg 있을 때). YouTube 등은 **yt-dlp**가 설치되어 있으면 한 번에 저장 |
| 9 | 다크 모드 | 시스템/라이트/다크, 웹페이지 강제 다크 옵션 |
| 10 | 언어 | 한국어 기본, English, 日本語 (즉시 전환) |
| 11 | AI 바로가기 | 시작 페이지에 Gemini · ChatGPT · Claude 버튼 (Perplexity, Copilot 추가 가능) |
| 12 | 디자인된 버튼 | 유튜브·인스타그램·네이버 등 인기 사이트 65개 프리셋을 브랜드 색 버튼으로 추가 |

**최적화**
- 브라우저 본체(Rust)는 메모리 약 5MB. Electron/Node 없음
- 안 보는 탭은 즉시 저메모리 모드 → 10분 뒤 절전(일시정지) → 60분 뒤 메모리에서 완전히 해제 (설정에서 조절)
- 세션 복원 시 실제로 누른 탭만 불러옴
- UI·메뉴는 프레임워크 없는 순수 HTML/CSS/JS, 실행 파일 안에 포함

## 실행

```powershell
cargo build --release
```

```powershell
.\target\release\brrr.exe
```

파일이나 주소를 인자로 넘기면 바로 엽니다: `brrr.exe C:\문서\보고서.hwpx`

필요한 것: Windows 10/11, WebView2 런타임(Windows 11은 기본 설치), Rust 1.85+.

선택: `yt-dlp.exe`, `ffmpeg.exe`를 PATH에 두거나 `%LOCALAPPDATA%\BRRR\tools\`에 넣으면 자동으로 찾습니다.

## 단축키

| 키 | 동작 |
|----|------|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | 새 탭 / 탭 닫기 / 닫은 탭 다시 열기 |
| Ctrl+Tab, Ctrl+1~9 | 탭 이동 |
| Ctrl+L, Alt+D, F6 | 주소창 |
| Ctrl+D / Ctrl+Shift+B / Ctrl+Shift+O | 북마크 추가 / 북마크바 / 북마크 관리 |
| Ctrl+J / Ctrl+H | 다운로드 정리함 / 방문 기록 |
| Ctrl+O | 파일 열기(문서 뷰어) |
| Ctrl+Shift+S | 영역 캡처 |
| F11 | 전체 화면 |

## 구조

```
src/
  main.rs        이벤트 루프
  app.rs         창, 탭, 레이아웃, 동작(단축키/메뉴)
  hooks.rs       WebView2 생성과 COM 이벤트(파비콘, 소리, 전체화면, 다운로드, 네트워크 감지, 단축키)
  ipc.rs         UI ↔ Rust 명령 처리 (brrr.app 출처만 허용)
  popup.rs       메뉴/추천/토스트/확장앱 팝업 창
  protocol.rs    brrr:// 내부 페이지·리소스 서버
  docview.rs     DOCX·PPTX·XLSX·HWPX·HWP → HTML 변환
  extensions.rs  CRX/XPI 설치, Firefox → MV3 변환, 확장앱 관리
  media.rs       동영상 감지, 직접/HLS/yt-dlp 다운로드
  downloads.rs   다운로드 처리와 정리함
  capture.rs     화면 캡처
  store.rs       설정·북마크·다운로드·방문 기록 저장
ui/              탭바(chrome), 팝업(popup), 내부 페이지(pages)
```

데이터는 `%LOCALAPPDATA%\BRRR`에 저장됩니다. 개발 중에는 `BRRR_UI_DIR=D:\BRRR\ui`로 UI를 다시 빌드하지 않고 바로 반영할 수 있습니다.

## 알아둘 점

- **엔진은 크로미움 계열입니다.** "크로미움 기반이 아니면서 크롬 확장앱 지원"은 현실적으로 동시에 할 수 없습니다(크롬 확장앱 API는 크로미움 내부에 묶여 있음). BRRR은 크로미움을 포함하지 않고 Windows 내장 WebView2를 빌려 쓰는 방식이라, 브라우저 자체는 가볍고 확장앱·사이트 호환성은 Edge 수준입니다.
- 확장앱은 WebView2의 확장 엔진에서 돌아가므로 일부 API(예: 툴바 아이콘을 눌렀을 때 실행되는 `action.onClicked`만 있는 확장앱)는 동작이 제한될 수 있습니다. Firefox 전용 API를 쓰는 부가기능도 일부 기능이 빠질 수 있습니다.
- HWP(구버전 바이너리)는 텍스트 위주로 보여줍니다. 서식이 중요하면 HWPX를 쓰세요.
- DRM(Widevine, SAMPLE-AES)으로 보호된 영상은 저장하지 않습니다. 저작권이 있는 영상은 권리자가 허락한 경우에만 저장하세요.
