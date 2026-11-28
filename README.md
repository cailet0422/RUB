# RUB — Rust로 만든 가벼운 웹 브라우저

Windows용 브라우저입니다. 화면(탭·주소창·메뉴)과 모든 기능은 Rust로 직접 만들었고,
웹페이지를 그리는 엔진은 **Windows에 이미 설치된 Microsoft Edge WebView2 런타임**을 사용합니다.
그래서 크로미움을 통째로 들고 다니지 않고, 실행 파일 하나(약 5MB)로 동작합니다.

## 기능

| 기능 | 내용 |
|------|------|
| 확장앱 | Chrome 웹 스토어 설치(원래 ID 유지), Firefox 부가기능 설치 시 자동 변환, .crx/.xpi/.zip/폴더 설치, 툴바 고정·팝업·옵션 |
| 문서 뷰어 | PDF, DOCX, PPTX, XLSX, HWPX, HWP(텍스트), TXT·MD·CSV·JSON |
| 캡처 | 영역 선택 / 보이는 화면 / 전체 페이지, 클립보드 복사 (`Ctrl+Shift+S`) |
| 다운로드 정리함 | 종류별 분류, 색 라벨, 즐겨찾기, 검색, 폴더로 정리, 휴지통 삭제 |
| 시작 페이지 | 기본 배경은 라이트 흰색·다크 검은색 단색, 웨일 스타일 배경과 바로가기, 인기 사이트 65개 디자인 버튼, Gemini·ChatGPT·Claude 버튼 |
| 검색 | 기본 Google, NAVER·DuckDuckGo·Bing·Daum 등 선택, 검색어 추천 |
| 북마크 | 폴더, 북마크바, 웨일·Chrome·Edge 북마크 가져오기 |
| 동영상 저장 | 재생 중인 동영상 감지, MP4·HLS(m3u8) 저장, yt-dlp 연동 |
| 비밀번호 관리 | 로그인 시 저장 제안, 자동 입력, `rub://passwords` 관리(검색·편집·약한/재사용 비밀번호 표시·CSV 가져오기/내보내기). Windows 계정으로 암호화, 보기·복사 전 Windows Hello 확인 |
| 창 | 새 창 / 시크릿 창 / 모바일 창, 탭을 새 창으로 이동. 모든 창이 작업 표시줄 아이콘 하나로 묶임 |
| 작업 표시줄 점프 목록 | 자주 방문한 페이지, 최근에 닫은 탭, 새 창·새 시크릿 창·새 모바일 창 |
| 테마 꾸미기 | 프리셋 14종, 강조색(Windows 강조색), 탭 바·툴바 색, 탭 모양 4종, 둥글기, 화면 밀도, 주소창 모양, 글꼴, 탭 바 이미지, Chrome 웹 스토어 테마 가져오기, 테마 코드 공유 |
| 다크 모드 · 언어 | 시스템/라이트/다크, 한국어·English·日本語 |
| 자동 업데이트 | GitHub 릴리즈를 6시간마다 확인, 미리 받아 SHA-256 검증 후 다시 시작할 때 교체(탭 복원) |
| 기본 브라우저 | 설정에서 한 번에 등록하고 Windows 기본 앱 설정으로 연결 (http·https, HTML·PDF 등) |

**가벼움**: 브라우저 본체 메모리 약 5MB, 안 보는 탭은 저메모리 → 절전 → 메모리 해제, 세션 복원 시 누른 탭만 불러옴.

## 설치

[Releases](../../releases)에서 `rub.exe`를 받아 실행하면 됩니다. 설치 과정은 없습니다.

- 필요: Windows 10/11 (WebView2 런타임 — Windows 11은 기본 포함)
- 선택: `yt-dlp.exe`, `ffmpeg.exe`를 PATH에 두면 동영상 저장 기능이 넓어집니다.
- v0.2.2부터는 새 버전이 나오면 자동으로 업데이트됩니다. `rub.exe`는 쓰기 권한이 있는 폴더(예: 사용자 폴더 아래)에 두세요. Program Files처럼 보호된 폴더에서는 릴리즈 페이지로 안내만 합니다.

## 빌드

```powershell
cargo build --release
```

결과물: `target\release\rub.exe`

## 단축키

| 키 | 동작 |
|----|------|
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | 새 탭 / 탭 닫기 / 닫은 탭 다시 열기 |
| Ctrl+N / Ctrl+Shift+N | 새 창 / 새 시크릿 창 |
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
  main.rs        시작, 단일 실행(창은 모두 한 프로세스)
  app.rs         창·탭·레이아웃·동작
  hooks.rs       WebView2 생성과 이벤트
  ipc.rs         UI ↔ Rust 명령 (rub.app 출처만 허용)
  popup.rs       메뉴·추천·알림·확장앱 팝업
  protocol.rs    rub:// 내부 페이지 서버
  passwords.rs   비밀번호 저장소(DPAPI)·격리된 스크립트·Windows Hello
  jumplist.rs    작업 표시줄 점프 목록
  updater.rs     GitHub 릴리즈 자동 업데이트
  defaultbrowser.rs  기본 브라우저 등록
  instance.rs    두 번째 실행을 기존 창으로 넘기기
  docview.rs     문서 → HTML 변환
  extensions.rs  확장앱·크롬 테마 설치
  media.rs / downloads.rs / capture.rs / store.rs
ui/              탭바(chrome), 팝업(popup), 내부 페이지(pages)
```

데이터는 `%LOCALAPPDATA%\RUB`에 저장됩니다(예전 이름 BRRR의 데이터는 처음 실행할 때 자동으로 옮겨집니다).
개발할 때는 `RUB_UI_DIR`, `RUB_DATA_DIR`, `RUB_DEBUG_PORT` 환경 변수로 UI 폴더·데이터 폴더·디버그 포트를 바꿀 수 있습니다.

## 알아둘 점

- 웹 엔진은 크로미움 계열(WebView2)입니다. 크롬 확장앱을 쓰려면 크로미움 엔진이 필요하기 때문입니다. 대신 크로미움을 따로 포함하지 않아 브라우저 자체는 가볍습니다.
- 일부 확장앱 API(툴바 아이콘 클릭만으로 동작하는 기능 등)는 제한될 수 있습니다.
- HWP(구버전)는 텍스트 위주로 표시됩니다.
- DRM으로 보호된 영상은 저장하지 않습니다. 저작권이 있는 콘텐츠는 권리자가 허락한 경우에만 저장하세요.
