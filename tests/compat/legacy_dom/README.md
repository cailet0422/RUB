# 구형 DOM과 동적 표 검사

RUB가 실제로 연 문서에서 항목의 순서와 객체 동일성, 변경 후의 배치와 화면을 확인합니다. [구형 문서 호환성 검사](../legacy/README.md)와 같은 Linux 환경을 사용합니다. 화면 비교에는 Python Pillow도 필요합니다.

## 로컬 회귀 검사

저장소 최상위에서 실행합니다. Chromium으로 비교하려면 실행 파일을 `/usr/bin/chromium`으로 바꾸고 `--chromium`을 추가합니다.

```sh
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/local.txt \
  --json /tmp/legacy-dom.json --save /tmp/legacy-dom-diff
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/links.txt \
  --json /tmp/legacy-links.json --save /tmp/legacy-links-diff
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/overrides.txt \
  --json /tmp/legacy-overrides.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/editing.txt \
  --json /tmp/legacy-editing.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/drag.txt \
  --json /tmp/legacy-drag.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/forms.txt \
  --json /tmp/legacy-forms.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/aria.txt \
  --json /tmp/legacy-aria.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/mathml.txt \
  --json /tmp/legacy-mathml.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/font-load.txt \
  --json /tmp/legacy-font-load.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/columns.txt \
  --json /tmp/legacy-columns.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/math-style.txt \
  --json /tmp/legacy-math-style.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/pi.txt \
  --json /tmp/legacy-pi.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/pi-html.txt \
  --json /tmp/legacy-pi-html.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/language.txt \
  --json /tmp/legacy-language.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/order.txt \
  --json /tmp/legacy-order.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/window-named.txt \
  --json /tmp/legacy-window-named.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/svg-paint.txt \
  --json /tmp/legacy-svg-paint.json
python3 -B tests/compat/wpt/run.py target/release/rub \
  --root tests/compat/legacy_dom --suite tests/compat/legacy_dom/svg-units.txt \
  --json /tmp/legacy-svg-units.json
```

| 파일 | 확인하는 내용 |
| --- | --- |
| `document-all.html` | `document.all`의 거짓 값 변환과 `typeof`, 호출 시 문자열 변환 및 예외, 한글과 NUL이 든 이름, 같은 출처의 iframe, 분리된 문서, XML, 섀도 트리 |
| `named-properties.html` | `document[name]`과 `document.all[name]`의 차이, `object`, `embed`, `img`의 이름 변경과 이동, 이미 받은 컬렉션이 새 내용을 반영하는지 확인 |
| `table-cells.html` | HTML과 CSS 표의 셀 내용을 교체한 뒤 높이가 커지고 줄어들 때 수직 정렬, 스크롤 높이와 위치 확인 |
| `legacy-menu.html` | HTML 4.01 화면에서 `document.all`로 한글 메뉴를 변경한 뒤 정적 기준 화면과 픽셀 단위로 비교 |
| `collection-properties.html` | 읽기 전용 인덱스와 이름, 엄격 모드에서 삭제, 상속한 객체에 할당, 스크립트가 추가한 속성의 우선순위 |
| `input-names.html` | 폼 컨트롤과 이름이 있는 HTML 요소의 차이, 메서드와 이름 충돌, 라디오 그룹, 빈 이름, 프로토타입 교체 |
| `dataset.html` | 숫자와 한글이 포함된 폼 입력 요소의 `data-*` 속성을 읽고 변경하고 지우는 동작, 잘못된 이름으로 다른 속성을 지우는지 확인 |
| `enumeration.html` | 한글 ID와 이름을 가진 입력 요소 100∼2,000개의 열거 순서와 개수 확인. `medianMs`는 세 번 측정한 시간의 중앙값으로 합격 기준에 포함하지 않습니다. |
| `link-color.html`, `link-color-render.html` | `document.linkColor`와 `body.link`의 속성 반영과 본문 교체, CSS 우선순위를 검사하고 한글 링크의 실제 색상을 정적 화면과 비교합니다. 방문 기록은 조회하지 않습니다. |
| `named-overrides.html`, `form-groups.html` | 폼과 데이터 속성이 내장 메서드와 같은 이름을 쓸 때의 우선순위, 폼 소유권 이동, 이전 이름, 읽기 전용 속성, 128회 이름 변경 후 그룹 동일성, iframe의 프로토타입과 별도 수신 객체 |
| `editing.html` | 폼 소유자가 바뀔 때 자동 대문자화와 자동 교정 설정, 숨김 입력란의 autocomplete 토큰, 한글 섹션 이름, 링크와 이미지의 draggable 기본값, 속성 변경 콜백 |
| `drag.html` | 스크립트가 만든 DragEvent의 MouseEvent 상속과 신뢰 상태, 이벤트 취소, 호출자가 제공한 DataTransfer의 동일성과 URL 목록 읽기 |
| `drag-items.html` | 목록에서 항목을 여러 번 읽거나 앞 항목을 지워도 유지되는 객체 동일성, 덮어쓰기와 삭제 뒤 이전 객체의 상태 |
| `form-state.html` | 외부 입력란과 중첩된 필드의 순서, 이름 가리기와 이전 이름, 이미지 버튼 예외, 폼 소유권 변경, 필수 입력란, 라디오 그룹과 기본 제출 버튼 |
| `form-benchmark.html` | 폼 안팎에서 요소 1,296개를 연결한 뒤 메서드와 없는 속성을 512번 조회하고 마지막 입력란의 이름과 ID가 열거되는지 확인합니다. `buildMs`, `missesMs`, `keysMs`는 참고용 시간이며 점수에 포함되지 않습니다. |
| `fieldset-state.html` | 중첩된 필드 집합 안에서 내장 입력란과 폼 연결 사용자 정의 요소를 제거하거나 옮겼을 때 모든 조상에 적용되는 `:valid`와 `:invalid` 상태 |
| `dataset-lookup.html` | 키 변환, 대소문자, 여러 종류의 하이픈과 문자가 섞인 이름, 수정 직후 재조회, 256개 속성의 뒤쪽에 있는 키와 누락된 키를 반복 조회하는 비용 |
| `aria-defaults.html` | 사용자 정의 요소의 기본 역할과 ARIA 문자열, 작성자의 속성 덮어쓰기, 선택자와 변경 관찰자, 복제 후 독립성과 사용자 정의 상태 |
| `mathml.html` | MathML 네임스페이스의 요소 인터페이스, 데이터 속성, 포커스와 이벤트, 색상과 글자 크기 등 표시 속성 |
| `inline-if.html` | CSS `if()`의 조건 결합, 순환 참조, 선택되지 않은 분기, 등록한 사용자 정의 속성, 형제 순서 변경, 속성값에 의한 이미지 선택 차단을 검사합니다. 관련 WPT 파일은 `inline-if-wpt.txt`에 있습니다. |
| `system-fonts.html` | CSS 시스템 글꼴 키워드 6종을 Canvas와 OffscreenCanvas, FontFaceSet으로 검사합니다. RUB는 플랫폼의 system-ui 글꼴과 설정한 기본 글자 크기를 사용합니다. 기본 크기에 대해 small-caption은 x-small, 그 외 키워드는 small을 적용합니다. OS 테마의 세부 크기와 차이가 날 수 있습니다. |
| `column-edges.html` | 다단 레이아웃에서 블록, 플렉스, 그리드의 테두리와 안쪽 여백, 쓰기 방향, 분할 회피, 장식 복제에 따른 각 조각의 위치와 크기를 확인합니다. |
| `column-children.html` | 여러 단에 걸쳐 배치된 자식 블록과 플렉스 및 그리드 항목의 위치와 크기, 클릭 대상, 단 높이와 항목 순서 변경 후의 갱신을 확인합니다. |
| `column-forced.html` | 높이가 자동인 컨테이너 안에서 블록 또는 플렉스 및 그리드 행의 강제 단 나눔, 회피와의 우선순위, 속성을 지운 후의 배치를 확인합니다. |
| `column-containment.html` | 크기 격리를 적용한 블록, 플렉스 및 그리드 행이 단 경계에서 통째로 유지되는지 확인합니다. 인라인 크기 격리와 세로쓰기, 넘친 영역의 클릭 대상과 잘림도 검사합니다. |
| `font-load.html` | 내장 시험 글꼴과 손상된 데이터로 확인하는 CSS 글꼴의 로드 결과와 이벤트, 삭제와 재삽입 |
| `font-cycle.html` | 빈 문서의 초기 준비와 글꼴 로딩을 구분하고 CSS와 스크립트가 글꼴을 동시에 요청했을 때 발생하는 이벤트를 확인합니다. |
| `font-face-order.html` | 스타일시트와 개별 규칙을 추가하거나 제거할 때 CSS에 연결된 글꼴이 문서 순서로 먼저 나오고 스크립트가 추가한 글꼴의 삽입 순서가 유지되는지 확인합니다. |
| `font-bulk.html` | 두 스타일시트의 글꼴을 동시에 불러와 성공과 실패가 각 규칙에 대응하는지 확인합니다. 한 스타일시트를 교체한 뒤 남은 글꼴, 새 글꼴, 스크립트 글꼴의 상태도 검사합니다. |
| `font-descriptors.html` | 글꼴 서술자의 생성자와 설정자, 스타일시트 직렬화를 비교하고 규칙 삭제 후 보관한 글꼴의 속성과 잘못된 값의 처리를 확인합니다. |
| `font-variants.html` | 너비, 기울기, 굵기와 유니코드 범위에 맞는 글꼴만 선택하는지 검사합니다. 한글과 영문을 섞은 대체 글꼴, 동적으로 굵기를 바꾼 경우의 너비도 확인합니다. |
| `font-selection.html` | FontFaceSet.load()와 check()의 스타일 우선순위, 굵기 검색 방향, 가변 범위, 유니코드 부분 집합과 비어 있는 문자열을 검사합니다. |
| `font-ranked.html` | CSS 글꼴의 11도 기울기 검색 기준, 0도를 포함하는 기울기 범위, 너비와 기울기의 미세한 차이, 500을 경계로 한 굵기 선택을 검사합니다. 명시적인 글꼴 요청과 두 글꼴을 모두 불러온 뒤의 실제 너비를 비교합니다. |
| `font-axes.html` | 원본 가변 글꼴의 X자 너비로 굵기와 너비 축이 @font-face의 명시적인 범위로 제한되는지 확인합니다. 뒤집힌 범위, 고정값, 범위 생략, font-variation-settings 우선순위도 검사합니다. |
| `font-table.xht` | XHTML 표 셀을 배치한 후 외부 스타일시트에서 글꼴을 불러옵니다. 셀의 글자 폭이 갱신되고 스타일시트를 지우면 원래 크기로 돌아오는지 확인합니다. |
| `font-demand.html` | CSS 글꼴을 선택한 문자 범위와 글꼴 이름에 맞춰 불러오는지 확인합니다. 직접 요청, 캔버스, 규칙 삭제와 추가도 검사합니다. |
| `font-onload.html` | 문서의 load 이벤트가 사용된 CSS 글꼴의 완료나 실패를 기다리고, 삭제된 규칙과 쓰지 않는 글꼴은 기다리지 않는지 확인합니다. |
| `font-cold.html` | 중첩된 조건부 스타일시트의 글꼴을 미리 조회하지 않아도 첫 load 이벤트에서 실제 글꼴 너비가 적용되는지 확인합니다. |
| `math-style.html` | HTML, SVG, MathML의 인라인 스타일과 Typed OM 객체의 동일성 및 변경 반영 |
| `font-query.html` | `document.fonts.check()`와 `load()`의 글꼴 이름과 유니코드 범위 일치 여부, 선택되지 않은 글꼴과 실패한 글꼴의 처리 |
| `radio-groups.html` | 같은 ID를 다시 설정했을 때의 폼 소유권, 변경 관찰자 및 반복된 이름, 연결되지 않은 트리와 문서에 삽입한 뒤의 라디오 그룹 |
| `processing-instruction.html` | 처리 명령 생성과 XML 가상 속성의 유효성 검사, 문자 참조와 순서, 변경 관찰자 및 복제 |
| `pi-html.html` | 문서와 HTML 조각의 처리 명령, 잘못된 대상의 주석 변환, 스트리밍과 직렬화 |
| `font-sources.html` | 글자 폭이 다른 두 내장 시험 글꼴로 확인하는 출처 우선순위와 대체 처리, 동일한 주소를 쓰는 여러 규칙과 잘못된 주소의 완료 상태 |
| `tabindex.html` | HTML, SVG, MathML의 기본 탭 순서, 숫자 일부만 유효한 값과 정수 범위, details 요약 순서 변경 |
| `math-presentation.html` | MathML의 표시 방식과 첨자 수준, 분수와 근호에서의 상속, 수학 기호의 이탤릭체 표시, 주석과 오류 요소의 기본 스타일 |
| `language.html` | HTML·SVG에서 CSS가 적용하는 언어와 XPath의 xml:lang 규칙, XML의 상속과 속성 노드 |
| `order.html` | 연결되지 않은 노드와 속성의 문서 순서, 형제 노드 이동과 XPath 조회. 시간 측정값은 합격 기준에 포함하지 않습니다. |
| `window-named.html` | HTML의 이름 속성, SVG와 MathML 등 여러 네임스페이스의 아이디, 삽입과 삭제에 따른 실시간 목록 갱신 |
| `math-size.html` | 자체 제작한 두 글꼴에서 OpenType MATH 표의 첨자 축소 비율과 기본 비율, 실제 글자 폭 및 CSS 우선순위 |
| `math-space.html` | 수식 공백의 너비와 높이, CSS 재정의 및 변화하는 기준선, 백분율 무시, 네임스페이스 |
| `math-display.html` | 수식과 HTML의 표시 유형, 표 요소의 계산값, 가상 요소 및 수식 행의 공백과 너비 변경 |
| `math-operator.html` | 연산자의 앞뒤 간격과 여백, 반대 방향의 행, 중첩된 그룹과 첨자, 글꼴 크기와 속성 변경 |
| `math-dictionary.html` | 연산자 사전의 간격, 문맥에 따른 전위·중위·후위 형태, 백분율과 동적 갱신을 확인합니다. |
| `math-row.html` | 수식의 중첩된 행과 공백 크기의 동적 변경, 일반 텍스트의 줄 높이 |
| `math-fraction.html` | 직접 만든 OpenType MATH 글꼴로 확인하는 분수선과 분자 및 분모의 기준선, 속성과 표시 모드 변경, 잘못된 자식 수 |
| `math-position.html` | 분수 안의 절대 위치 또는 고정 위치 요소가 분자와 분모의 개수와 배치에 영향을 주는지 확인합니다. |
| `svg-paint.html` | SVG 선형 및 방사형 그라데이션, 패턴의 길이·단위·반복 속성, 애니메이션 값의 읽기 전용 동작 |
| `xpath-sorting.html` | 순서가 바뀐 형제 노드와 아이디 목록의 XPath 정렬, 네임스페이스 접두사, 문서에서 분리한 목록 |
| `font-registry.html` | 자바스크립트에서 불러온 글꼴의 삭제와 재등록, 로드 중 삭제, 같은 글꼴을 가리키는 여러 규칙과 프레임별 등록 상태 |
| `svg-units.html` | SVG 마스크, 클리핑 경로, 필터의 단위와 영역, 필터 기본 요소의 열거형과 키워드 반영 |
| `xpath-axes.html` | XPath 축마다 달라지는 이름 검사 대상, 속성 소유자, 이웃 노드와 XML 네임스페이스 |

로컬 검사는 WPT 실행기의 출력 형식만 공유합니다. 공식 WPT 통계와 별도로 집계합니다. JSON의 `summary`에서 하위 검사 실패와 페이지 오류를 확인하고 화면 비교 결과는 `cases`의 `visual` 항목에서 확인합니다. 화면이 다르면 `--save` 디렉터리에 두 화면이 나란히 저장됩니다.

## 공식 WPT 발췌

`wpt.txt`는 [HTMLAllCollection](https://html.spec.whatwg.org/multipage/common-dom-interfaces.html#the-htmlallcollection-interface)과 `document.all` 검사입니다. `collections.txt`는 HTMLCollection, 폼, 이름 기반 문서 접근과 데이터 속성 등 인접 기능을 확인합니다. `dataset.txt`는 속성 이름의 유효성과 HTML, SVG, MathML 요소의 지원 여부를 추가로 확인합니다. `named-access.txt`는 iframe, 폼 소유권과 문서 프로토타입 관련 이름 조회를 검사합니다. `reactions.txt`는 데이터 속성을 바꿀 때 사용자 정의 요소의 콜백 순서를 검사합니다. [Web IDL의 레거시 플랫폼 객체 규칙](https://webidl.spec.whatwg.org/#legacy-platform-objects)도 참고하세요.

`editing-wpt.txt`는 [자동 완성 속성](https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#attr-fe-autocomplete), `autocapitalize`, `autocorrect`, `draggable`의 DOM 동작을 확인합니다. 운영체제의 키보드나 자동 완성 데이터 저장은 검사하지 않습니다.

`drag-wpt.txt`는 [DragEvent 생성자와 DataTransfer](https://html.spec.whatwg.org/multipage/dnd.html#the-dragevent-interface)를 검사합니다. 스크립트가 만든 이벤트는 신뢰 상태가 거짓입니다. 실제 포인터 끌기와 운영체제의 파일 전달은 검사하지 않습니다.

`forms-wpt.txt`는 폼 소유권과 이름, 라디오 그룹, 비활성화된 필드 집합과 사용자 정의 요소의 유효성 검사를 확인합니다. 파일 선택이 필요한 하위 검사와 사용자 정의 요소의 업그레이드 검사는 정적 실행 환경에서 실패할 수 있습니다.

`aria-wpt.txt`는 [ElementInternals의 기본 접근성 의미](https://html.spec.whatwg.org/multipage/custom-elements.html#accessibility-semantics)에 관한 속성 정의와 값을 확인합니다. 현재 DOM은 문자열 속성을 지원하며 접근성 트리에는 Servo가 지원하는 역할만 전달합니다. 요소 참조 속성과 화면 읽기 프로그램의 출력은 지원 범위에 포함되지 않습니다.

`mathml-wpt.txt`는 [MathML Core](https://w3c.github.io/mathml-core/)의 DOM 인터페이스와 표시 속성을 확인합니다. 분수, 첨자 등 수식의 전문 조판은 이 범위에 포함되지 않습니다.

`math-space-wpt.txt`는 [수식 공백](https://w3c.github.io/mathml-core/#space-mspace)의 속성과 기준선, CSS 크기, 상자 간격 및 수식 배치를 확인합니다. 두 참조 이미지 검사도 포함합니다.

`math-display-wpt.txt`는 [수식 표시 유형](https://w3c.github.io/mathml-core/#new-display-math-value)과 CSS 표시 유형 파싱, 가상 요소를 확인합니다.

`math-operator-wpt.txt`는 [수식 행](https://w3c.github.io/mathml-core/#layout-of-mrow)과 [연산자](https://w3c.github.io/mathml-core/#embellished-operators)의 간격과 동적 변경을 확인합니다. 명시된 `lspace`와 `rspace` 길이를 처리하며, 연산자 사전의 기본 간격과 첨자의 수직 배치는 별도입니다.

`math-dictionary-wpt.txt`는 [MathML Core 연산자 사전](https://w3c.github.io/mathml-core/#operator-dictionary-table)의 형태 선택과 기본 간격을 검사합니다. 일치 비교를 지원하는 시각 검사와 스크립트 검사를 포함합니다.

`math-fraction-wpt.txt`는 [분수 조판](https://w3c.github.io/mathml-core/#fractions-mfrac)의 글꼴 수치와 분수선 두께, 동적 갱신, 배치를 확인합니다. 오프라인 검사기에 없는 `TestRendered` 이벤트와 `reftest-wait.js`가 필요한 문서는 제외합니다. 텍스트의 실제 획 경계에 따른 간격과 늘어나는 연산자는 별도입니다.

`column-edges-wpt.txt`는 [CSS 조각화](https://drafts.csswg.org/css-break/)의 장식과 단 나눔을 대조 이미지와 비교합니다. `css/reference`의 XHTML 파일이 포함된 WPT 데이터가 필요합니다. 부동 요소와 줄 상자의 분할 등 아직 구현되지 않은 경우도 포함합니다.

`column-tiles-wpt.txt`는 여러 단에 걸친 플렉스 및 그리드 항목을 대조 이미지와 비교합니다. 일반 흐름에 놓인 빈 자식 상자는 처음 계산한 배치를 이용해 단에 따라 나눕니다. 강제 분할이나 내부 콘텐츠의 재배치가 필요한 사례도 비교 대상으로 포함합니다.

`font-load-wpt.txt`는 [CSS 글꼴 로딩](https://drafts.csswg.org/css-font-loading/)의 완료와 실패 이벤트, 스타일시트 변경을 확인합니다. 오류 처리 검사 두 개가 의도적으로 없는 `/fonts/does-not-exist.ttf`를 요청하므로 실행기는 이를 누락된 파일로 기록합니다.

`font-matching-wpt.txt`는 [CSS 글꼴 선택](https://drafts.csswg.org/css-fonts-4/#font-style-matching)에서 글꼴 너비, 기울기, 굵기 검색 순서와 유니코드 범위에 따른 내려받기 및 대체 글꼴을 확인합니다. 글자 모양을 비교하는 대조 이미지 검사도 포함합니다.

`math-style-wpt.txt`는 MathML 요소에 연결된 인라인 스타일과 Typed OM을 확인합니다.

`pi-wpt.txt`는 [DOM 처리 명령](https://dom.spec.whatwg.org/#interface-processinginstruction)의 속성 읽기와 쓰기, 유효성 검사, 복제 및 범위 변경을 확인합니다. 단독 UTF-16 서로게이트는 엔진의 문자열 변환 단계에서 U+FFFD로 대체되므로 처리 명령에서 이를 거부하는 항목은 실패할 수 있습니다.

`pi-html-wpt.txt`는 [HTML 파서](https://html.spec.whatwg.org/multipage/parsing.html#processing-instruction-open-state)의 처리 명령 인식, 줄 바꿈과 종료 문자, 직렬화를 확인합니다.

`language-wpt.txt`는 [XPath의 lang 함수](https://www.w3.org/TR/1999/REC-xpath-19991116/#function-lang)를 사용하는 로컬 테스트에 더해 일치하는 노드가 없을 때 단일 노드 결과가 null인지 확인합니다.

`order-wpt.txt`는 [DOM 노드의 상대 위치](https://dom.spec.whatwg.org/#dom-node-comparedocumentposition)를 확인합니다. `order-large-wpt.txt`는 1만 개가 넘는 노드를 포함한 XPath 정렬 검사로 별도로 실행합니다.

`window-named-wpt.txt`는 [Window의 이름 접근](https://html.spec.whatwg.org/multipage/nav-history-apis.html#named-access-on-the-window-object)에서 여러 요소의 일치와 이름 변경을 확인합니다.

`svg-paint-wpt.txt`는 [SVG 페인트 서버](https://svgwg.org/svg2-draft/pservers.html)와 길이 속성의 초깃값을 확인합니다. 애니메이션이 없는 상태에서 DOM 속성이 기본값을 반영하는지 검사합니다.

`svg-units-wpt.txt`는 [Filter Effects](https://drafts.csswg.org/filter-effects-1/)와 [CSS Masking](https://drafts.csswg.org/css-masking-1/)의 DOM 객체 및 속성을 확인합니다. 필터 합성의 `lighter`는 기존 `arithmetic` 번호를 유지하고 Firefox와 같은 7을 사용합니다. 이 검사는 필터의 실제 그리기를 포함하지 않습니다.

실행기의 `REVISION`에 맞춘 WPT 체크아웃 또는 정적 파일 DB 경로를 `WPT_ROOT`로 지정합니다.

```sh
for suite in wpt collections dataset named-access reactions editing-wpt drag-wpt forms-wpt aria-wpt mathml-wpt math-space-wpt math-display-wpt math-operator-wpt math-dictionary-wpt math-fraction-wpt column-edges-wpt column-tiles-wpt font-load-wpt font-matching-wpt math-style-wpt pi-wpt pi-html-wpt language-wpt order-wpt window-named-wpt svg-paint-wpt svg-units-wpt; do
  python3 -B tests/compat/wpt/run.py target/release/rub \
    --root "$WPT_ROOT" --suite "tests/compat/legacy_dom/$suite.txt" \
    --json "/tmp/legacy-dom-$suite.json"
done
```
