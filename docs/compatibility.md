# RUB 베타의 웹페이지 호환성

베타는 Windows와 Linux에서 수정한 Servo, Stylo, Taffy와 WebRender를 사용합니다. 실제로 페이지를 열어 DOM, 스타일, 입력, 클릭 위치와 화면을 검사합니다. 아래 표는 검사한 범위입니다. 복잡한 사이트는 브라우저에 따라 다르게 보이거나 작동할 수 있습니다.

| 분야 | 검사한 동작 | 알려진 제약 |
| --- | --- | --- |
| [반응형 배치](../tests/compat/render/README.md) | 중첩 컨테이너와 크기 단위, 스크롤 상태, 앵커와 위치 대체, 다단 편집, 방향 자동 감지, 화면 밖 콘텐츠 | 크기와 위치가 서로 영향을 주는 문서는 재계산 횟수를 제한합니다. 중첩된 다단 나누기, 여러 앵커의 복잡한 의존 관계, 선택 영역과 배치의 상호작용에서 차이가 남습니다. |
| [격자와 도형](../tests/compat/layout/README.md) | 서브그리드, 배율, 세로쓰기, 논리 방향, 곡선과 도형을 감싸는 텍스트 | 자동 크기의 직교 쓰기 방향은 일반 흐름의 블록을 중심으로 적용합니다. 복잡한 글자 결합, 이미지의 알파값을 이용한 줄바꿈 및 일부 교차 경로는 제한적입니다. |
| [스크롤](../tests/compat/scroll/README.md) | 휠, 키보드, 스크립트, 스크롤 여백, 멈춤 위치와 레이아웃 변경 후 재정렬 | 스크롤 스냅 관련 신규 이벤트, 부드러운 이동, 여러 단으로 나뉜 대상에서 차이가 남습니다. |
| 스타일 API | CSS Typed OM의 단위 변환, 수식, 변수, 2D·3D 변환과 행렬, 계산값·선언값 조회 | 일부 속성은 기본 CSSStyleValue로 반환합니다. 모든 속성과 CSS 색상 API를 지원하지는 않습니다. |
| [구형 문서](../tests/compat/legacy/README.md)와 [DOM](../tests/compat/legacy_dom/README.md) | 표와 프레임, 한글 레거시 인코딩, 구식 본문 색, `document.all`, 이름 기반 요소·폼 조회와 동적 변경 | MathML의 데이터 속성과 일부 자바스크립트 프로토타입 동작에 차이가 있습니다. ActiveX 같은 브라우저 전용 플러그인은 지원하지 않습니다. |
| [그림](../tests/compat/images/README.md) | 8·10·12비트 AVIF, 반응형 이미지 선택, SVG 좌표와 경로, 문서 내 심벌 참조, CSS 마스크, 그림자 | SVG 안의 HTML, 텍스트의 정밀 경계와 외부 스타일 상속, 일부 CSS 변환이 적용된 좌표는 차이가 납니다. |
| [애니메이션](../tests/compat/animations/README.md) | 키프레임, 재생과 취소, 시작 스타일, 배경 탭 전환 및 미디어 시간 | CSS 애니메이션 객체 조회, 고급 타임라인과 복합 합성 효과는 제한적입니다. |
| [캔버스와 메모리](../tests/compat/efficiency/README.md) | 작은 영역 읽기·쓰기, 캔버스 전송, 변환된 클리핑, 빈 이미지, 동적 웹폰트와 탭 정리 | Float16 ImageData와 일부 크기 0인 SVG 입력은 미지원입니다. GPU마다 실제 속도와 메모리 사용량이 다릅니다. |

## 같은 실행 파일로 확인하기

저장소 루트에서 Linux용 실행 파일을 지정합니다. [Debian 13 의존성](../packaging/linux/dependencies.sh)의 테스트 도구가 필요합니다. 실행기는 각 검사를 독립된 Xvfb 화면과 임시 프로필에서 순서대로 실행합니다. 기존 프로필과 로그인 데이터는 사용하지 않습니다.

```bash
python3 -B tests/compat/check.py target/release/rub --out /tmp/rub-core
python3 -B tests/compat/check.py target/release/rub --full --out /tmp/rub-all
```

첫 명령은 Linux 빌드에서 사용하는 기본 회귀 검사입니다. 두 번째는 도형, 스크롤, 이미지, 애니메이션과 미디어 검사를 추가합니다. FFmpeg에 AV1 인코더와 AVIF 출력 지원이 필요합니다. 결과 폴더의 `summary.json`에서 실행 파일 SHA-256과 모음별 통과·실패 수를 확인하세요. 구형 DOM 페이지에서는 스크립트 단언과 픽셀 비교 쌍을 각각 한 건으로 셉니다. 실행기 중단은 별도로 보고합니다.

Windows에서는 별도 프로필과 Windows 작업 개체로 포터블을 실행합니다. 키보드와 마우스 입력은 GitHub Actions의 일회용 Windows 호스팅 실행기에서만 허용합니다. Python 3.12에 Pillow, psutil, pywin32를 설치하고 FFmpeg가 있는 경로에서 `python -B tests/compat/check.py rub-beta.exe --full --out reports`를 실행합니다. X11이나 Chromium 전용 옵션은 사용하지 않습니다.

## 공개된 표준 테스트와 비교하기

[Web Platform Tests 실행 방법](../tests/compat/wpt/README.md)에 고정 리비전, 대상 파일, 화면 크기와 판정 기준을 정리했습니다. 두 브라우저가 등록한 검사의 수가 다르면 공통으로 실행된 검사와 한쪽에만 등록된 검사를 따로 봅니다. 흰 화면, 시간 초과, 실행 오류도 구분합니다. 글꼴과 스크롤바에 따른 픽셀 오차가 있으므로 화면 일치와 스크립트 결과를 구분해서 해석하세요.

## 사이트에서 문제가 생길 때

주소, 재현 순서, 브라우저 버전, 운영체제와 가속 설정을 적고 개인정보를 가린 화면을 첨부하면 문제를 재현하는 데 도움이 됩니다. 영상과 WebGPU는 [기기 검사](device/README.md)에서 확인할 수 있습니다. 업무에 중요한 사이트가 제대로 작동하지 않으면 **설정 → 시스템 → 업데이트 채널 → 안정판**으로 전환할 수 있습니다. 엔진별로 사이트 저장소와 로그인 상태가 다릅니다.
