# servo-xpath 0.9.0

이 디렉터리는 crates.io에 공개된 [servo-xpath 0.9.0](https://crates.io/crates/servo-xpath/0.9.0)의 라이브러리 소스와 Cargo.toml을 포함한다.
원본의 MPL 2.0 머리말을 유지하며 라이선스 전문은 LICENSE에 있다.

- 원본 저장소 [servo/servo](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/xpath)
- 배포 파일 SHA-256 `78fbf1e1e1ef5229f421d07ed2b33eb4a4aa9ae384f26f7c5f510f666fb2dc41`

RUB에서 수정한 파일은 `src/eval.rs`와 `src/parser.rs`이다.
접두사가 있는 `d:*` 형태를 해석할 때는 네임스페이스를 확인하고 로컬 이름만 와일드카드로 취급한다.
[XPath 1.0 §2.3](https://www.w3.org/TR/1999/REC-xpath-19991116/#node-tests)에 따라 이름과 와일드카드는 속성 축에서만 속성 노드와 일치하며, 다른 지원 축에서는 요소 노드와 일치한다.
`following`과 `preceding` 축의 DOM 반복자는 문맥 노드를 이미 제외하므로 첫 이웃을 한 번 더 건너뛰지 않는다.
DOM 반복자 구현과 속성 소유자 처리는 `../servo-script/xpath.rs`에 있다.
회귀 검사는 `tests/compat/legacy_dom/xpath-axes.html`에서 실행한다.
