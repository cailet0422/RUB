# 구형 문서 호환성 검사

Linux에서 실제 브라우저로 로컬 페이지를 순회합니다. Xvfb, xauth, xdotool과 해당 브라우저의 런타임이 필요합니다. 브라우저마다 임시 프로필과 별도 화면을 만들고 127.0.0.1의 임의 포트로 요청합니다. 폼의 한글과 쿠키는 모두 테스트용입니다.

```sh
python3 -B tests/compat/legacy/run.py target/release/rub --json /tmp/legacy-rub.json
python3 -B tests/compat/legacy/run.py /usr/bin/chromium --chromium --json /tmp/legacy-chromium.json
```

검사 하나라도 실패하면 종료 코드는 1입니다. JSON의 `cases`에는 검사 ID, 기대값, 실제 값과 통과 여부가 들어갑니다. 결과를 보내지 못한 페이지도 실패로 기록합니다. Chromium 결과는 대조 자료로 사용합니다. 기준을 브라우저별로 바꾸거나 실패 검사를 제외하지 않습니다.

| 검사 | 확인하는 내용 |
| --- | --- |
| 문서 모드 | DOCTYPE 생략, HTML 4.01 Transitional의 시스템 식별자 유무, Strict 및 HTML5. 제한 쿼크 모드는 `compatMode`만으로 표준 모드와 구분되지 않아 행·셀 안의 이미지 높이도 측정합니다. |
| 배치와 스타일 | 본문 여백과 링크색, 이미지 테두리, 표·행·셀 배경, 정렬과 간격, `center`, `font`, `nobr`, `xmp`, `listing`, 목록과 인라인 글꼴 태그를 검사합니다. 속성 제거와 CSS 재정의도 포함합니다. |
| DOM과 폼 | DOM0 이벤트, 이름으로 찾는 폼과 프레임, 이름 있는 앵커의 실시간 컬렉션, `document.write`, 라디오·옵션·초기화, 실제 GET·POST 요청의 인코딩과 줄바꿈을 확인합니다. |
| 인코딩 | EUC-KR, windows-949, KS_C_5601-1987, Shift_JIS, GBK, ISO-8859-1 및 UTF-8 문서를 실제 바이트로 보냅니다. CP949 확장 한글, BOM·HTTP 헤더·meta의 우선순위와 별도 JS·CSS·중첩 `@import`의 인코딩을 검사합니다. |
| 동적 변경 | 본문이 없는 XML과 HTML 본문 교체를 비교합니다. 링크 500개가 있는 문서에서 색을 200번 설정한 뒤 마지막 링크의 계산 스타일을 읽습니다. 이때의 `elapsed_ms`는 한 번의 측정값이며 성능 합격 기준에 사용하지 않습니다. |

## 해석할 때 주의할 점

- `document.all`은 속성이 아예 없어도 일부 조건문에서 같은 결과가 나옵니다. RUB의 Servo 엔진에는 `HTMLAllCollection`이 구현돼 있어 실제 항목 조회와 HTMLDDA 동작을 함께 확인합니다. [구형 DOM 검사](../legacy_dom/README.md)에서는 메서드 호출, 동적 변경 및 화면 출력도 비교합니다.
- Chromium 156 대조 실행에서는 `body link`의 초기 색상을 읽지만 이후 변경이나 본문 교체가 바로 반영되지 않는 사례가 있었습니다. 두 프레임을 기다린 뒤에도 재현했습니다. 테스트는 현재 본문 속성에 따라 링크색이 갱신되는지 확인합니다. 방문 이력이나 개인정보는 조회하지 않습니다.
- 레거시 폼은 제출 대상 페이지의 표시 문자열 외에 로컬 서버가 수신한 퍼센트 인코딩 원문과 `_charset_`도 검사합니다. UTF-8 전환을 명시한 폼은 따로 검사합니다.

## 기준 자료

- [HTML 문서 모드](https://html.spec.whatwg.org/multipage/parsing.html#the-initial-insertion-mode)와 [Quirks Mode 규칙](https://quirks.spec.whatwg.org/)
- [HTML 렌더링 규칙](https://html.spec.whatwg.org/multipage/rendering.html#the-page)과 [이전 DOM API](https://html.spec.whatwg.org/multipage/obsolete.html#dom-document-anchors)
- [문자 인코딩 표준](https://encoding.spec.whatwg.org/#euc-kr)과 [CSS Syntax의 바이트 디코딩](https://drafts.csswg.org/css-syntax-3/#input-byte-stream)
- [폼 인코딩 선택](https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#picking-an-encoding-for-the-form)과 [HTMLAllCollection](https://html.spec.whatwg.org/multipage/common-dom-interfaces.html#the-htmlallcollection-interface)
