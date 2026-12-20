# selectors 0.43.0

[원본 crate](https://crates.io/crates/selectors/0.43.0)의 소스와 Cargo.toml을 사용한다.
[원본 커밋](https://github.com/servo/stylo/tree/32359dc3f17780ee269980cb7a3a7f8597a1dc0e/selectors)의 MPL 2.0 머리말을 유지했다. 라이선스 전문은 LICENSE에 있다.

배포 파일 SHA-256은 `474a2075f58859e8482495e1a2ae9634754ee383ad09a3c4093b8d9a51910fa3`이다.

`matching.rs`에서 같은 섀도 트리의 `::part()`가 호스트를 거칠 때 [CSS Shadow의 호스트 선택 규칙](https://drafts.csswg.org/css-shadow-1/#host-element)을 적용한다. 외부 트리의 선택자와 내보낸 part는 원래의 호스트 경로를 따른다.
