# 웹 플랫폼 테스트로 렌더링 비교하기

RUB와 Chromium에서 [Web Platform Tests](https://github.com/web-platform-tests/wpt/tree/985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d)의 같은 페이지를 엽니다. 이 폴더에는 목록과 실행기만 있습니다. 원본 테스트의 라이선스와 파일별 고지를 따르세요.

* `cases.txt`는 CSS 2 표와 인라인 배치, 글쓰기 방향, 컨테이너 쿼리, 그리드, 스크롤, DOM, 인코딩, 애니메이션 등을 다룹니다. 스크립트 4,775쪽과 참조 화면 1,821쌍을 합한 6,596개 항목입니다.
* `typed.txt`는 CSS Typed OM 전용 355쪽입니다. 기본 목록과 두 항목이 겹치므로 결과를 별도 집계합니다.
* `extra-script.txt` 4,891쪽과 `extra-ref.txt` 9,150쌍은 기본·Typed OM 목록에 없는 정적 검사입니다. 표, 그리드, 플렉스, 글꼴과 그림자, 마스크, HTML 폼과 DOM 등을 포함합니다.
* `xhtml.txt`에는 검사 페이지나 참조 파일이 XHTML인 9,019쌍이 있습니다. 위 네 목록과 겹치는 검사 페이지가 없습니다. `.xht`와 `.xhtml`은 모두 `application/xhtml+xml`로 제공합니다.
* 첫 번째 경로는 검사할 파일이고 선택적인 두 번째 경로는 같은 브라우저로 열었을 때 화면이 일치해야 할 참조 파일입니다. 1열 항목은 WPT의 `testharness.js`로 실행합니다.

## 재현

Linux에서 Python 3.11 이상, Pillow의 X11 화면 캡처, Xvfb, xauth, xdotool, 한글 글꼴과 각 실행 파일의 런타임이 필요합니다. Debian 13의 테스트 환경은 [의존성 목록](../../../packaging/linux/dependencies.sh)을 참고하세요. 저장소 루트에서 시작합니다. WPT 전체 체크아웃은 별도의 넉넉한 디스크 공간을 사용합니다.

```bash
git init /tmp/rub-wpt
git -C /tmp/rub-wpt fetch --depth=1 https://github.com/web-platform-tests/wpt.git 985fa51c79f7b1faa7f6140e8b6f7d9fbbc73a0d
git -C /tmp/rub-wpt checkout --detach FETCH_HEAD
git -C /tmp/rub-wpt rev-parse HEAD
python3 -B tests/compat/wpt/run.py target/release/rub --root /tmp/rub-wpt \
  --batch-size 128 --continue-on-error --save /tmp/rub-pairs --json /tmp/rub.json
python3 -B tests/compat/wpt/run.py /usr/bin/chromium --chromium --root /tmp/rub-wpt \
  --batch-size 128 --continue-on-error --save /tmp/chromium-pairs --json /tmp/chromium.json
python3 -B tests/compat/wpt/report.py /tmp/rub.json /tmp/chromium.json --json /tmp/paired.json
```

브라우저마다 동일한 실행 인수를 사용합니다. `--suite tests/compat/wpt/typed.txt`를 두 실행 명령에 추가하면 Typed OM을 별도로 검사합니다. 같은 방식으로 `--suite tests/compat/wpt/xhtml.txt`를 추가해 XHTML 결과를 별도 파일에 저장하세요. `--match 'css/css2|css/CSS2'`나 `--limit 10`으로 좁힐 수 있습니다. 결과 JSON은 다른 이름으로 남기세요. 브라우저가 중단되면 `--continue-on-error`는 해당 항목을 기록하고 새 프로필로 이어갑니다. 이때 전체 목록을 마쳐도 종료 코드는 2입니다. 실행기 오류나 연속적인 시작 실패는 중단합니다. `--resume`은 바이너리와 목록 등이 동일한 직전 체크포인트에서 재개합니다. 완료 여부와 세부 실패 수는 JSON에서 확인합니다.

처음 네 목록의 결과를 한 번에 비교하려면 각 목록을 양쪽에서 별도 JSON에 실행하고 같은 순서로 병합하세요. 도중에 멈춘 목록, 서로 다른 브라우저 버전이나 참조 경로를 섞으면 검사를 중단합니다. 같은 페이지가 여러 목록에 있으면 처음 나온 결과만 집계합니다. 기본 목록부터 아래 순서로 합치면 검사 대상은 중복 2쪽을 제외한 총 20,990쪽입니다. 두 JSON의 쌍을 가리키는 `--also /tmp/rub-xhtml.json /tmp/chromium-xhtml.json`을 한 번 더 추가하면 총 30,009쪽입니다.

```bash
python3 -B tests/compat/wpt/report.py /tmp/rub.json /tmp/chromium.json \
  --also /tmp/rub-typed.json /tmp/chromium-typed.json \
  --also /tmp/rub-extra-script.json /tmp/chromium-extra-script.json \
  --also /tmp/rub-extra-ref.json /tmp/chromium-extra-ref.json --json /tmp/all.json
```

전체 집계와 별개로 `withoutRequestOrRunErrors`는 두 브라우저에서 모두 404, 실행기 오류, 중단이나 빈 화면으로 기록되지 않은 페이지를 집계합니다. 이 수치에는 스크립트 검사 실패와 픽셀 불일치가 포함됩니다. 누락된 자원 요청과 실행 실패의 영향을 확인할 때만 참고하세요.

`--root`에는 고정 리비전의 파일 트리 또는 같은 경로와 원문을 담은 읽기 전용 SQLite 캐시를 넣습니다. 캐시의 `files(path TEXT PRIMARY KEY, sha TEXT, body BLOB)`에서 경로는 저장소 루트 기준이며 `sha`는 원본 Git blob 식별자입니다. 캐시는 검증한 데이터만 사용하세요. 실행기가 다른 리비전을 내려받거나 작업 트리의 변경을 되돌리지 않습니다.

디버그 빌드나 CPU 부하가 큰 환경에서 일부 페이지가 제한 시간을 넘으면 `--timeout-multiplier 4`로 양쪽을 별도 실행할 수 있습니다. 일반 페이지의 제한은 14초에서 56초로 늘어나며 긴 페이지의 상한은 65초입니다. 이 설정은 검사 목록 해시에 포함됩니다. 기본 실행 결과와 구분하고 양쪽에 같은 배수를 지정하세요.

## 판정과 범위

* 127.0.0.1의 임시 서버에서 테스트를 제공하고 프로필과 X11 화면을 격리합니다. 시각 비교는 DPR 1에서 512×420의 두 프레임을 한 화면에 놓습니다. 글꼴 준비와 화면 갱신 두 번을 기다리고 100ms 뒤 해당 쌍의 표시를 확인합니다. 이후 80ms 간격으로 읽은 화면 두 장이 일치해야 비교합니다. 전부 흰색이거나 안정화하지 못한 쌍은 성공에서 제외합니다.
* 픽셀은 **각 브라우저에서 테스트와 해당 참조**를 비교합니다. RGB가 한 픽셀이라도 다르면 불일치입니다. 글꼴 힌팅, 스크롤바, 안티앨리어싱, 촬영 시점의 영향도 받습니다. `pixelMismatchMaxDelta2`는 채널별 오차가 최대 2인 불일치 수로, 전체 불일치에 포함됩니다.
* 스크립트는 800×600 프레임에서 실행합니다. `testharnessreport.js`를 로컬 수집기로 대체합니다. `report.py`는 경로, 테스트 이름, 같은 이름의 등장 순서를 기준으로 두 결과를 맞춥니다. API 부재로 등록도 되지 않은 검사를 잡아내기 위해 한쪽에서만 보고한 수와 실행기 오류, 페이지 단위 결과를 함께 보여줍니다. 404 발생 여부는 독립 지표입니다. 의도된 실패 요청도 포함됩니다.
* 정적 리소스, 일부 인코딩 응답 등 제한된 조건만 제공합니다. WPT의 임의 서버 프로그램은 실행하지 않습니다. 다중 출처, 수동 조작, WebDriver, 브라우저 권한, 외부 서비스와 장시간 부하에 의존하는 시험은 대체로 제외했습니다. 프레임 크기, 로컬 CSP, 미지원 응답 규칙의 영향이 있으므로 전체 웹 호환률이나 공식 인증으로 해석할 수 없습니다.

## 버전별 통과율

같은 목록을 여러 빌드에서 비교할 때는 각 실행의 원본 JSON을 넣습니다. 아래 명령은 같은 페이지의 같은 이름과 발생 순서를 가진 검사만 나란히 셉니다.

```sh
python3 -B tests/compat/wpt/trend.py \
  --run RUB-before before.json --run RUB-after after.json \
  --run Chrome reference.json --json trend.json
python3 -B tests/compat/wpt/test_report.py
```

각 `--run` 뒤에 같은 브라우저에서 생성한 여러 파일을 동일한 순서로 나열해도 됩니다. 도구가 WPT 리비전, 캡처 방식, 목록, 참조 페이지를 대조합니다. 실행 중단으로 마지막 페이지까지 도달하지 못한 파일은 집계하지 않습니다.

* 스크립트 통과율은 각 빌드의 `passed`를 공통 분모 `pairedAssertions`로 나눕니다. 일부 환경에서만 등록된 검사는 `unpairedAssertions`에 따로 남깁니다.
* 화면 일치율은 `matched`를 `pairedReferences`로 나눕니다. 모든 브라우저에서 참조 화면을 판정할 수 있었던 페이지만 셉니다.
* `withoutRequestOrRunErrors`는 어느 한 환경에서라도 요청 누락이나 실행 오류가 있었던 페이지 전체를 제외합니다. `total`에는 오류가 발생하기 전에 수집한 검사도 포함합니다.
* 페이지마다 검사 수가 다릅니다. 검사와 화면 쌍의 통과율은 따로 읽고, 선택한 목록 밖의 기능까지 일반화하지 않습니다.

On a disposable GitHub-hosted Windows runner, the same `--chromium` option
accepts the Chrome for Testing `chrome.exe` or `chromium.exe`. Pin its version
and verify the archive and executable hashes before launching it. Use the
same suite file, input snapshot and capture mode on each side. Both window
adapters use a fresh profile, restrict name resolution for the comparison
browser to loopback and track only processes belonging to their test job.
The Windows adapter requires the desktop and dependencies from the Windows
rendering job. No desktop resizing is attempted on a personal machine.
