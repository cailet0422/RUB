# servo-fonts-traits 0.9.0

이 디렉터리는 crates.io에 공개된 [servo-fonts-traits 0.9.0](https://crates.io/crates/servo-fonts-traits/0.9.0)의 라이브러리 소스와 Cargo.toml을 포함한다.
원본의 MPL 2.0 머리말을 유지하며 라이선스 전문은 LICENSE에 있다.

- 원본 저장소 [servo/servo](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/shared/fonts)
- 배포 파일 SHA-256 `3f8a7c001c743744f7a25f81cafbf0dea8848bb4fdbb6c4101ac8c30a0d87495`

RUB에서 수정한 파일은 `font_template.rs`이다. 기존 글꼴 선택 함수의 너비, 스타일, 굵기 비교를 별도 메서드로 분리했다.
아직 내려받지 않은 CSS 글꼴도 브라우저에 등록한 글꼴과 동일한 비교 규칙을 적용하기 위해서다.
원래의 거리 계산과 가중치는 유지한다.
