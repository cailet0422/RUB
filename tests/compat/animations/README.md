# CSS와 Web Animations

실제 RUB 창에서 키프레임 보간, 프레임 진행, 스타일 계층, 재생 위치 제어와 Promise 종료 동작을 검사합니다. 테스트 서버는 `127.0.0.1`에만 바인딩하고 공통 하네스로 임시 프로필과 별도 Xvfb 화면을 엽니다. Linux에서 Python 3, Pillow, xdotool, xauth, xvfb-run 및 테스트할 바이너리가 필요합니다.

```sh
python3 -B tests/compat/animations/run.py ./target/debug/rub --json /tmp/rub-animations.json
python3 -B tests/compat/animations/run.py /usr/bin/chromium --chromium --json /tmp/chromium-animations.json
python3 -B tests/compat/animations/run.py ./target/debug/rub --components --json /tmp/rub-components.json
python3 -B tests/compat/animations/timeline.py ./target/debug/rub --media --json /tmp/rub-timeline.json
python3 -B tests/compat/animations/lifecycle.py ./target/debug/rub --event-rounds 64 --discard --json /tmp/rub-animation-memory.json
python3 -B tests/compat/wpt/run.py ./target/debug/rub --root "$WPT_ROOT" --suite tests/compat/animations/wpt.txt --json /tmp/rub-animation-wpt.json
```

- `run.py`는 실패한 각 항목의 실제값과 기댓값을 기록하고 하나라도 실패하면 종료 코드 1을 반환합니다. 테스트 중인 브라우저가 코드를 끝까지 실행하지 못하면 시간 제한 오류로 종료합니다.
- 화면 검사는 CSS 음수 지연, 스크립트로 지정한 중간 위치, 완료, 취소, 2D·3D 변환, `translateZ(0)`의 쌓임 맥락을 확인합니다. 체크박스·라디오·슬라이더·진행 막대는 `accent-color` 상속, 변경, `currentColor` 반영을 검사합니다. 매 단계마다 다른 색의 기준선을 사용해 이전 단계의 화면을 읽지 않습니다. 기준선이 보이면 즉시 X11 픽셀을 읽습니다. 정답이 보일 때까지 재시도하지 않습니다.
- JS 검사에는 같은 태스크 내에서 종료→재생→취소를 반복한 경우 각 재생의 `ready`와 `finished` Promise가 별도로 처리되는지, `finish`·`cancel`·`remove` 이벤트의 시각과 순서가 보존되는지, 콜백 안에서 다시 재생을 조작할 수 있는지 확인하는 사례가 있습니다.
- `--components`는 실제 스페이스 키로 로딩 표시를 재생·일시정지하고, 패널 열기·닫기·전환 중 반전과 알림 종료를 검사합니다. 애니메이션이 끝난 뒤 요소를 숨기거나 삭제했을 때와 재생 중인 요소를 삭제했을 때의 취소 이벤트를 구분합니다. 키 입력과 브라우저가 생성하는 클릭의 `isTrusted` 값도 각각 기록합니다. 신규 요소, 숨김 해제, 중첩된 `@starting-style`에 대해 초기 위치·중간 진행·이벤트·마지막 화면을 확인합니다. 로컬 페이지에서만 실행합니다.
- `--components`의 `query-*` 검사는 스크립트로 만든 효과를 대상으로 요소와 하위 트리, 문서 및 그림자 루트의 `getAnimations()`를 확인합니다. 시간 순서와 객체 동일성, 취소, 대상 변경, 분리 및 재삽입, 채우기 모드와 의사 요소 필터의 오류도 확인합니다. `waapi-get.txt`는 관련 WPT 17개 파일을 공통 러너의 `--suite`로 실행하는 목록입니다. 전체 결과에 중복 합산하지 않습니다.
- `timeline.py`는 두 탭에서 사용자 지정 문서 타임라인, 큰 원점, 탐색, 속도, 화면 갱신 중단 및 재개를 검사합니다. iframe의 가시성 이벤트 처리 중에 탐색하고 새 문서가 표시되는지 확인합니다. 구형 빌드에 이벤트가 없으면 보조 키 입력으로 시계를 읽되 이벤트 검사는 실패로 남깁니다. `--media`는 FFmpeg의 libvpx와 libopus로 짧은 WebM 동영상과 별도 Ogg 오디오를 생성하여 두 요소의 재생 시간이 백그라운드에서도 흐르는지, 일시정지 이벤트가 발생하지 않았는지 검사합니다. 음소거 상태로 검사하므로 실제 스피커 출력은 측정하지 않습니다.
- `lifecycle.py`는 효과 64개를 재생하고 취소한 뒤 제거하는 작업과, 무한 재생 상태로 요소를 DOM에서 분리하는 작업을 여덟 번 반복합니다. 실행 중인 프로세스 트리의 PSS와 RSS를 3회 측정한 중앙값을 MiB 단위로 기록합니다. 이는 프로세스 전체 진단값이며 개별 객체의 가비지 수집을 증명하지 않습니다.
- `--event-rounds 64`는 64개씩 64회 동안 애니메이션을 두 번 연속 취소하고 다음 프레임 전에 요소를 제거합니다. 각 묶음마다 취소 이벤트가 애니메이션별로 한 번씩 도착했는지 확인합니다. 4,096개가 모두 처리된 후 두 프레임을 더 기다려 중복이 없는지 확인합니다.
- `--discard`를 지정하면 별도 탭을 열고 94초, 154초 후 메모리를 측정합니다. 1분 절전·2분 폐기 설정과 정책 검사 주기를 반영한 대기 시간입니다. 원래 탭을 선택했을 때 실제 재요청과 새 타임라인 진행을 확인하고 탭을 닫습니다. 옵션을 생략하면 절전·폐기 대기를 건너뜁니다.
- `wpt.txt`는 공개 WPT 중 이전에 `animation.pause()`에서 막혔던 40개 파일과 컨테이너 단위 1개, Animation·AnimationPlaybackEvent 인터페이스 12개를 따로 확인하는 목록입니다. `WPT_ROOT`를 공통 WPT 러너의 `REVISION`에 해당하는 로컬 체크아웃이나 검증된 테스트 데이터베이스 경로로 설정해 사용합니다. 전체 호환성 검사에도 포함된 파일이므로 두 실행의 결과를 더하면 중복 집계됩니다.

## 판정 기준과 한계

[Web Animations 시간 계산](https://drafts.csswg.org/web-animations-1/#timing-model), [효과 합성](https://drafts.csswg.org/web-animations-1/#combining-effects), [CSS 애니메이션의 순서](https://drafts.csswg.org/css-animations-2/#animation-composite-order)와 실제 DOM 및 렌더링 결과를 함께 확인합니다. Chromium 156은 `waapi/css-layers`에서 스크립트 효과 뒤에 같은 속성의 CSS 애니메이션을 추가하면 첫 위치가 80px로 나타났습니다. 적용 순서를 바꾼 `waapi/css-first`에서는 스크립트의 40px가 나타났습니다. 대조군 결과와 별도로 두 경우 모두 소유 요소가 있는 CSS 애니메이션 다음에 스크립트 효과를 합성하는 순서를 검사합니다.

문서 타임라인을 기준으로 `effect.getComputedTiming().startTime`의 시작 원점도 검사합니다. Chromium 156에서는 이 속성이 정의되지 않아 `waapi/effect-boundaries`에 차이가 있습니다. RUB에서 키보드로 버튼을 누를 때 발생하는 클릭의 `isTrusted`가 거짓이면 `components/trusted-activation`이 실패합니다. 이 검사는 실제 입력이 필요한 다운로드나 권한 제어를 완화하지 않습니다.

CSS로 시작한 애니메이션과 트랜지션은 스크립트가 조회할 때 해당 `CSSAnimation`과 `CSSTransition` 객체를 만듭니다. 같은 대상을 다시 조회해 객체가 유지되는지, 반복된 이름이 뒤에서부터 매칭되는지, 지연 시간과 재생 시간이 바뀔 때 실제 위치가 맞는지, `::before`의 효과를 구분하는지, 일시 정지와 탐색 및 취소가 그려진 결과에 반영되는지 검사합니다. 트랜지션은 생성 순서와 속성 이름으로 정렬하고 지연 시간이 있는 0초 전환도 검사합니다.

Chrome for Testing 159에서도 반복 이름의 객체 연결, 합성 순서와 `getComputedTiming()` 속성에 차이가 있어 대조군의 결과와 자체 기대값을 구별합니다. 스크립트로 만든 효과를 모든 의사 요소에 직접 적용하는 기능, 스크롤 타임라인, 실행 중 바뀌는 CSS 변수의 재계산 및 모든 이벤트 순서는 추가 검증이 필요합니다.
