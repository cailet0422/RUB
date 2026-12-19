# Servo 버전의 확장앱

RUB는 Manifest V2와 V3의 일부 기능을 지원합니다. 설치 전에 권한과 출처를 확인하세요. **패키지의 배포자 서명은 검증하지 않습니다.** 브라우저 제어, 백그라운드 실행이나 전체 사이트 접근을 요구하는 확장앱은 정상적으로 작동하지 않을 수 있습니다.

## 설치와 권한

- `rub://extensions`에서 스토어 주소나 ID, 로컬 CRX·XPI·ZIP 파일 또는 압축을 푼 폴더를 선택합니다. Chrome Web Store와 Firefox Add-ons 가져오기는 각 스토어의 다운로드 정책에 따라 실패할 수 있습니다.
- RUB가 별도 폴더로 복사한 파일을 검사합니다. 권한 창에는 이름과 버전, 출처, RUB가 생성한 ID, 새 탭 교체 여부, 확장 저장소 사용 여부와 허용 대상 사이트가 표시됩니다. 표시된 웹사이트에서 페이지 내용을 읽고 바꾸는 코드를 실행할 수 있습니다. 사이트마다 모든 포트에 적용될 수 있습니다.
- 취소에 기본 초점이 있습니다. Tab을 누른 뒤 Enter 또는 스페이스로 허용할 수 있습니다. Esc를 누르거나 탭을 바꾸면 열린 승인 창은 닫힙니다. 승인은 해당 요청과 문서에만 적용됩니다.
- 승인된 파일 목록과 각 파일의 SHA-256 해시는 프로필의 `extension-permissions`에 별도로 보관합니다. 실행하거나 제공하려는 파일의 내용이 바뀌면 해당 파일을 사용하지 않습니다. 이 검사는 파일 변경을 감지합니다. 게시자의 신원이나 패키지 자체의 안전성을 보증하지 않습니다.
- 확장앱을 끄면 관련 팝업과 설정 문서를 닫고 승인을 삭제합니다. 재활성화와 이전 프로필에서 가져온 확장앱에는 승인이 필요합니다. 웹페이지에서 이미 실행된 코드를 제거하려면 그 페이지를 새로고침하세요. 시크릿 창에서는 설치와 실행이 모두 비활성화됩니다.

## 지원 범위

| 기능 | 동작 |
| --- | --- |
| 도구 모음 | 고정한 확장앱의 `action`, `browser_action`, `page_action`에 지정된 `default_popup`을 엽니다. |
| 옵션과 새 탭 | `options_ui.page`, `options_page`, `chrome_url_overrides.newtab`에 지정된 패키지 안의 HTML을 엽니다. 새 탭에는 가장 최근에 설치된 활성 확장앱이 우선합니다. |
| 확장 페이지 | 설치마다 별도의 출처가 있습니다. 리소스는 패키지 안에 두고 JS는 외부 파일로 분리해야 합니다. 네트워크 요청, 임의 파일 열기, 브라우저 명령, 백그라운드 서비스 워커를 제공하지 않습니다. |
| 기본 API | 해당 확장 페이지의 최상위 문서에서 `chrome`과 `browser`를 제공합니다. `runtime.id`, `getURL`, `getManifest`, `openOptionsPage`, `extension.getURL`, `i18n.getMessage`, `getUILanguage`가 포함됩니다. `openOptionsPage`는 현재 확장 화면에서 옵션을 엽니다. |
| 저장소 | `storage` 권한을 선언하면 확장의 출처별 웹 저장소를 사용해 `storage.local`을 제공합니다. JSON 기준 1 MiB 한도이며 Promise와 콜백, `get`, `set`, `remove`, `clear`, `getBytesInUse`, `getKeys`, `storage.onChanged`를 지원합니다. 기기 간 동기화는 지원하지 않습니다. |
| 사이트별 스크립트 | 최상위 일반 HTTP(S) 문서에서만 `content_scripts`를 적용합니다. 경로와 쿼리에 `matches`, `exclude_matches`를 검사합니다. 해당 페이지의 JS 환경에서 실행되며 페이지의 보안 정책에 따라 차단될 수 있습니다. 확장 전용 API와 저장소는 웹페이지에 제공하지 않습니다. |

확장앱 제거 후 같은 앱을 다시 설치하면 새로운 저장소가 할당됩니다. 기존 웹 저장소의 데이터는 사이트 데이터를 지울 때까지 남을 수 있습니다. 확장을 끄고 다시 켜면 기존 설정을 계속 사용합니다.

사이트 규칙에는 호스트가 필요합니다. `https://*.example.org/*`처럼 등록 가능한 도메인 하위의 패턴을 지원합니다. `<all_urls>`, `*://*/*`, 공용 접미사 전체, 별도 `host_permissions` 권한은 허용하지 않습니다. RUB 내부 주소에는 적용되지 않습니다. 처리할 수 없는 제외 규칙과 `include_globs`, `exclude_globs`, 명시적 격리 실행 환경을 요구하는 규칙은 건너뜁니다.

CSS와 `document_start`는 Servo가 문서의 head 처리를 알리는 첫 시점에 적용합니다. 웹사이트의 모든 스크립트에 앞서 실행되지는 않습니다. `document_end`는 DOMContentLoaded 또는 이미 준비된 문서에서, 기본 `document_idle`은 로드 완료 시점에 실행합니다. 프레임, 백그라운드 이벤트, 동적 스크립트 등록, 탭·다운로드·통신 제어 API는 지원하지 않습니다.

## 확인 방법

Node에서 보안 경계와 저장소 API를 확인하고, Linux에서 RUB 실행 파일로 전체 동작을 확인합니다. 통합 테스트는 Xvfb, xauth, xdotool이 필요합니다. 자체 디스플레이, 임시 프로필과 로컬 HTTP 서버를 사용합니다. 실행 파일 변경이나 UI 반응이 느린 환경에서는 빌드를 마친 뒤 `--settle 5`로 재시도할 수 있습니다.

```sh
node --test tests/extensions/api.cjs
cargo test extensions::
python3 tests/extensions/integration.py target/debug/rub
```

수동 확인에는 빈 테스트 프로필에서 `tests/extensions/fixture` 폴더를 선택하세요. 첫 승인 창에서 Esc로 취소하고 설치 목록이 비어 있는지 확인합니다. 같은 폴더를 다시 골라 허용하고 고정한 뒤 확장 팝업을 열어 방문 횟수를 확인합니다. Ctrl+T로 새 탭을 열고 팝업을 다시 열면 새 탭의 숫자도 증가합니다. 재시작 후 같은 숫자가 표시되며 확장앱을 끄면 열린 확장 탭은 관리 화면으로 돌아갑니다.
