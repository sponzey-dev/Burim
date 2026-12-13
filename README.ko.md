# Burim

[English](README.md) · [한국어](README.ko.md)

Burim은 여러 프로젝트에서 AI 코딩 에이전트를 쓰는 개발자를 위한 macOS 앱입니다. 폴더를 작업 공간 탭으로 열고 한 창에서 각 폴더의 터미널, Codex 세션, 파일을 전환할 수 있습니다. Rust와 Tauri로 만들었습니다.

## macOS에 설치

**Apple Silicon(M 시리즈) 전용입니다.** [v0.0.2 릴리스](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.2)에서 `Burim_0.0.2_macos_arm64.dmg`와 `SHA256SUMS`를 받으세요. macOS 및 WebKit을 최신 상태로 유지하세요. 실제로 검증한 macOS 버전은 릴리스 노트에 표시합니다.

이 배포본은 ad hoc 서명을 사용합니다. Apple 공증과 Developer ID를 통한 신원 확인이 없어 macOS가 첫 실행을 차단할 수 있습니다. 조직에서 관리하는 Mac은 앱 예외를 제한할 수 있습니다.

1. 두 파일을 같은 폴더에 두고 해당 폴더에서 터미널을 열어 `shasum -a 256 -c SHA256SUMS`를 실행하세요. DMG가 `OK`로 표시되고 출처를 신뢰할 수 있을 때만 계속하세요. 체크섬은 받은 파일이 배포본과 일치하는지 확인하는 데 사용합니다.
2. DMG를 열고 **Burim**을 **응용 프로그램** 폴더로 드래그한 뒤 Finder에서 실행하세요.
3. 개발자 확인 또는 공증 문제로 실행이 차단되면 첫 실행을 시도한 뒤 **시스템 설정 → 개인정보 보호 및 보안**에 해당 앱의 **그래도 열기**가 표시될 수 있습니다. 출처와 다운로드를 확인한 경우에만 선택하세요. 파일 손상·악성코드 경고, 체크섬 불일치 또는 조직 정책 차단이 있으면 중단하세요. [Apple의 안전한 앱 열기 안내](https://support.apple.com/ko-kr/102445)
4. **⌘O**로 프로젝트 폴더를 열고 **Terminal**에서 `pwd`를 실행하세요. 다른 폴더를 열면 두 번째 탭에서 작업할 수 있습니다.

## 주요 기능

| 기능 | 사용 방법 |
| --- | --- |
| 작업 공간과 터미널 | 폴더를 탭으로 엽니다. 탭을 전환해도 작업 공간마다 셸이 유지됩니다. 사이드바의 **Recent folders**에서 최근 폴더를 다시 열 수 있습니다. 터미널은 한글·일본어·중국어 입력을 지원합니다. |
| Codex 요청 | Codex CLI를 별도로 설치하고 로그인한 뒤 **Codex → Start Codex**를 선택합니다. **Codex requests**에서 질문 또는 승인 요청을 열면 해당 작업 공간에서 응답할 수 있습니다. |
| 외부 CLI 관찰 | **Terminal**의 **External CLIs**에서 해당 작업 공간에 감지된 Codex와 Claude Code 프로세스를 확인합니다. 대화는 각 CLI를 실행한 원래 터미널에서 이어갑니다. |
| 파일 편집 | **Editor**에서 선택한 작업 공간의 텍스트 파일을 열고 저장합니다. 탭 전환 후에도 미저장 편집 내용이 남으며, 디스크에서 파일이 바뀌면 편집 내용을 처리할 방법을 선택할 수 있습니다. |
| 스킬 관리 | **Global Skills** 또는 작업 공간의 **Skills**를 엽니다. 로컬 **Main Repository**에서 스킬을 만들거나 가져온 뒤 Codex·Claude Code에 복사 또는 심볼릭 링크로 설치합니다. 변경 검토, 진단, 백업 비교와 복원을 지원합니다. |
| 프로필과 플러그인 | **Personal**과 **Work**의 저장소, 최근 폴더, 플러그인 활성 상태를 이 Mac에 저장합니다. **Plugins**에서 [프로젝트 표식 예제](plugins/project-tags/README.md) 같은 신뢰하는 로컬 패키지를 등록할 수 있습니다. |

## 소스에서 빌드

Rust, Node.js 및 npm, Xcode 명령줄 도구를 설치하세요. 저장소를 내려받은 폴더에서 실행합니다.

```sh
npm --prefix desktop ci
npm --prefix desktop run bundle
open desktop/src-tauri/target/debug/bundle/macos/Burim.app
```

터미널 대시보드를 소스에서 실행하려면 다음 명령을 사용하세요.

```sh
cargo run --locked
cargo run --locked -- workspace /path/to/project
```

### 언어 바꾸기

macOS 앱의 **Burim → 언어 / Language**에서 **시스템 기본값 / System Default**, **한국어**, **English**를 선택하세요. 선택은 즉시 반영되고 같은 macOS 사용자의 개인용·업무용 프로필에 공통으로 저장됩니다. 실행 중인 터미널 대시보드에도 적용됩니다. 시스템 기본값에서는 macOS 선호 언어가 한국어일 때 한국어로, 그 외에는 영어로 표시됩니다. 셸 입력, 경로, 파일 내용과 에이전트 메시지는 원문으로 표시됩니다.

## 라이선스

Burim은 [Apache License 2.0](LICENSE)을 따릅니다. 앱에 재배포되는 제3자 의존성의 라이선스 원문은 설치 패키지와 함께 제공됩니다.
