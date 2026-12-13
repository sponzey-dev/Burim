# 프로젝트별 대기 알림 표식

macOS에서 예제만 빌드하고 로컬 패키지 폴더로 복사한다. 아래 명령은 Burim 프로젝트 루트에서 실행한다.

```sh
cargo build --manifest-path plugins/project-tags/Cargo.toml --target-dir target
mkdir -p "$HOME/BurimPlugins/project-tags"
cp plugins/project-tags/plugin.json target/debug/project-tags "$HOME/BurimPlugins/project-tags/"
```

그 폴더에 `projects.json`을 만든다. 키는 Burim에 연 프로젝트의 실제 절대 경로다.

```json
{"/Users/me/client-a/api": "[API]", "/Users/me/client-b/api": "[WEB]"}
```

macOS 앱의 **Plugins → Register local package…** 또는 터미널 대시보드의 `p → Register local package`에서 패키지 폴더를 선택한다. 두 화면은 같은 등록 목록을 사용한다. 목록에서 예제 이름과 경로를 확인하고 원하는 프로필에서 **Enable**을 선택하면 이미 대기 중인 요청에도 표식이 붙는다. **Remove**로 등록을 해제하면 Personal·Work 양쪽에 적용되며 패키지 파일은 원래 폴더에 남는다. 실행 파일은 현재 사용자의 권한으로 동작한다.

## 작성자 계약 v1

`plugin.json`의 `id`는 고유한 문자열, `name`과 `description`은 관리 화면에서 보여 줄 이름과 역할이다. `version`은 숫자 1, `hook`은 `alert-title`, `executable`은 패키지 안 실행 파일의 상대 경로다. Burim은 패키지 폴더를 작업 디렉터리로 하여 대기 요청마다 실행 파일을 직접 호출한다. 등록 직후에는 꺼져 있다. 켜면 이미 대기 중인 요청에도 적용한다.

표준 입력으로 UTF-8 JSON 한 건을 보내고 입력을 닫는다. 아래는 입력 예다.

```json
{"version":1,"hook":"alert-title","project":"/Users/me/client-a/api","kind":"question"}
```

실행 파일은 표준 출력으로 `{"prefix":"[API]"}` 또는 `{"prefix":""}`를 쓰고 종료 코드 0을 반환한다. 빈 표식은 기본 제목을 뜻한다. Burim이 원래 요청의 제목과 답변 수신처를 관리한다.

`kind`는 질문이면 `question`, 승인이면 `approval`이다. 표식은 앞뒤 공백이나 제어 문자 없이 터미널 표시 폭 24열 이내로 작성한다. 전체 표준 출력 한도는 4096바이트이며 응답 기한은 2초다. 실행 실패나 형식 오류가 발생하면 대기 목록에는 기본 제목이 남고, `p`에서 해당 플러그인의 오류를 확인할 수 있다. 다른 버전이나 확장 지점을 선언한 패키지는 관리 목록에서 호환 오류가 표시되며 활성화할 수 없다.
