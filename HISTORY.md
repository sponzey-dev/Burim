# Burim · Release history / 전체 변경 내역

[English](#english) · [한국어](#한국어)

## English

### [v0.4.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.2)

- While Codex runs in Burim, the title bar refreshes its limits every five minutes, even in the background. Return to Burim at least a minute after the last successful check and it refreshes again.
- If a connection drops or times out, Burim retries once after 30 seconds. If that fails, checks resume every five minutes. The title bar shows a dash and the popover identifies the last known values and when they were checked.
- Tabs using the same Codex profile share one check. Closing a tab keeps the result available to the others, and switching profiles clears the previous values.

### [v0.4.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.1)

- If switching Codex to Full Access breaks the link to your conversation, use **Find chat** to reconnect it in the same tab. Burim checks the original conversation file again when you select it.
- Burim keeps a pending name with the conversation and asks before replacing an existing name when the target is unclear. If saving the name fails, you can retry without reconnecting.
- On restart, Burim can restore a verified Codex conversation even when the shared daemon leaves no history lookup log for that terminal.

### [v0.4.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.0)

- Save named layouts for each workspace and switch between them from the project menu. Burim rearranges open tabs and keeps your running shells and unsaved edits. The sidebar shows the number of open projects and lets you collapse all agent rows at once.
- Preview replacements across the workspace and choose which files to save. Burim skips unsaved or externally changed files and lets you retry them.
- Get completions, diagnostics and go-to-definition for Python, TypeScript and JavaScript with installed local language servers.
- Open HTML as a page and switch between preview and source from the file tree. DMGs and other unsupported documents open in the default macOS app, with Finder as a fallback.
- See which conversations made verified changes to each file and open the current Git diff alongside the original work comparison.
- Burim rechecks delayed Codex and Claude Code connections and keeps pending conversation names with the right conversation.

### [v0.3.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.2)

- The terminal’s edit menu stays open when you release the right mouse button. Choose a command, click outside the menu, or press Esc to close it.
- The workspace list keeps its scroll position when you select a conversation, type in another pane, or receive an agent update. Search, notifications, and keyboard shortcuts scroll just enough to reveal an off-screen target.

### [v0.3.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.1)

- Reloading the window reconnects each tab to its running terminal. This fixes duplicate Codex sessions that hid conversation names and prevented you from saving a new name.
- The macOS title bar now shows the percentage of each service limit **remaining** by default. Click the summary to switch between **Remaining** and **Used**. Burim remembers your choice across projects and restarts.

### [v0.3.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.0)

- The macOS title bar shows the percentage of each service’s limit you’ve used. Click for reset times and the last update. Burim keeps custom Claude Code status lines intact and shows a dash when usage is unavailable.
- **Needs attention** lists input requests in the order Burim first saw them and shows how long each has waited. Collapsed Codex questions appear while the question count and answer shortcut are visible.
- Review changed files directly from an unread completion in **Needs attention**. The answer stays unread until you open the terminal.
- Resume Codex conversations stored in compressed `.jsonl.zst` files. After a verified update, Burim checks the profile, folder and conversation before resuming. If it cannot verify the record, it keeps the saved connection without repeatedly asking you to confirm the installation.

### [v0.2.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.2)

- Choose **Needs attention** in workspace search to see requests for input before unread completions across all open projects. If a request changes while you browse, Burim asks you to select again.
- Fixed file links in agent output that included this Mac’s hostname. Terminal and Markdown links now handle paths with spaces and parentheses more reliably, including links that wrap across terminal lines.
- The sidebar shows status counts beside each workspace name. Similar names keep their distinguishing characters when space is tight, and conversations with the same name show their terminal numbers. Hover to see the full details.

### [v0.2.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.1)

- Review a completed Codex task from its agent row. The file count opens the changes recorded during that task, even when two tasks overlap. Reviewing files keeps the terminal reply unread.
- See counts for running agents, input requests and unread replies even when a workspace is collapsed. Filter by requests or unread replies and choose which agent to open.
- Search open workspaces by name or path and pin favorites without changing sidebar order. Burim restores pins and collapsed groups after a normal quit.
- Switch between recent tabs across workspaces with **Control+Tab**. Release Control to open a tab or press **Esc** to cancel.
- When a Codex permission change such as Full Access interrupts conversation tracking, Burim shows the last known title while it checks the connection. Link warnings now dismiss automatically after five seconds.

### [v0.2.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.0)

- Codex and Claude Code can resume a saved conversation after a verified update at the same installation path. If Burim cannot verify the installation, you can review the executable path before continuing. Cancelling keeps your saved connection.
- Each workspace now lists its agents, conversation names and status directly below its name. Use the funnel icon beside **Workspaces** to show only agents waiting for a reply or approval.
- Drag a workspace name up or down to move it together with its agents. Burim remembers the order after a normal quit and keeps your split layout and active tab in place.
- Fixed a case where an unsaved draft could be temporarily missing from recovery while a terminal was starting.

### [v0.1.9](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.9)

- When you open or restore a project, **Recent conversations** includes local conversations from your current Codex profile. If Burim has no saved connection, continuing the last conversation resumes a single verified candidate with a source file or lets you choose among multiple candidates.
- Press **⌘⇧P** to search saved conversations and local Codex conversations across open projects, including by ID suffix. Your selection stays in place as results arrive. Choosing an open conversation takes you to its existing tab.
- Conversations without an original file appear as **Record only · Try resuming**. Burim waits for you to select one and keeps your previous connection if Codex declines to resume it.

### [v0.1.8](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.8)

- Markdown previews now refresh when a local picture changes, even if the document text stays the same. Returning to a hidden workspace also refreshes open files without overwriting your edits.
- Use **Refresh current file** in the document toolbar to recheck one tab. Images and PDFs update in place. If a replacement PDF has fewer pages, the viewer moves to the last available page when needed.
- Right-click the terminal to see available editing commands and shortcuts. Use the arrow keys and Enter to choose a command or Esc to return to the input. Codex selections work in narrow panes with a hidden footer.
- Type immediately after switching tabs or panes. A delayed focus change no longer interrupts a search you just started.

### [v0.1.7](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.7)

- Drag tab labels left or right to reorder them. Hold near either end to scroll, or middle-click anywhere on a tab to close it. Pinned tabs stay at the front.
- Cut selected text in a Codex prompt with **⌘X**. Burim keeps your input if copying fails or the selection changes. Collapsed pastes, attachments and terminal output are excluded.
- Open Git comparisons from the file tree’s status letters or **Recent changes**. Switch between unified and side-by-side views, see syntax colors, inline changes and line counts, and jump between changes or files in the same group.
- Use the icons beside **Workspace files** to create files and folders, start or finish a comparison and review changes. Narrow sidebars put additional tools in **⋯**.
- Burim reconnects verified Codex conversations more reliably when several tabs share a folder. Selecting a confirmed open Codex or Claude Code conversation in **Find missing conversations** restores its record and focuses the existing tab.

### [v0.1.6](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.6)

- After an unexpected quit, recover unsaved files and cursor positions from **Recover unsaved changes**. Temporary copies are local to your Mac user account and can include sensitive text such as `.env`. Changes since the last successful copy may be missing.
- When you and an agent edit the same file, press **⌘S** to compare changes by line. Preview edits to separate lines together, resolve overlaps individually, and confirm the result before saving.
- Review file changes side by side for a time interval you choose or for a task whose start and end Codex reports. Changes from other tools during that interval can also appear.
- Click file paths and web links in terminal output. Open images and PDFs in read-only tabs and preview SVG, CSV, and JSON edits. Copy visible Codex prompt selections with **⌘C**.
- Drag projects and files to pane edges to split the view. Pin tabs, close other saved files in a pane, or press **⌘⇧T** to reopen a closed file. Use the path above the editor to navigate folders and return to earlier edit positions.
- Right-click menus open at the pointer and stay inside the window.

### [v0.1.5](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.5)

- Right-click a file, folder, or blank space in **Workspace files** to create files and folders. Rename items or use **Cut**, **Copy**, and **Paste** within the same project. Copies use the saved version on disk.
- Renaming or moving a folder keeps open drafts attached to their new paths. **Move to Trash** asks for confirmation and stops if the item or a file inside it has unsaved edits.
- Copy absolute or project-relative paths, reveal folders in Finder, or open a new terminal in the selected directory without interrupting a running shell.

### [v0.1.4](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.4)

- View projects side by side and split terminals and files within each project. Double-click a tab to maximize its pane, move between panes with **⌘⌥ + arrow keys**, or distribute space evenly. Burim restores both levels of the layout after a normal restart.
- Expand **Workspace files → Recent changes** to find up to 100 paths per open local project, including changes made while the project was hidden. Use the diff icon on the right to compare staged and unstaged changes separately. Closing the project clears its list.
- Open files refresh when they change on disk. Unsaved edits stay in the editor so you can compare versions when saving. Right-click a file to reveal it in Finder.
- Navigate code with line numbers, **⌃G**, folding, and syntax highlighting for Python, shell scripts, and other languages. Burim also recognizes Python and shell scripts without extensions from their first line.
- Find missing Codex and Claude Code conversations in local history. Check the link status in **Agents** and reconnect a resumed Codex conversation to its tab. Identifiable Codex questions and permission requests now have distinct labels.
- Burim remembers sidebar sizing. Use **×** on a workspace row to close that project directly.

### [v0.1.3](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.3)

- Codex conversations share the same title in Burim and the `codex resume` list when both use the same local Codex profile. Renaming from the Agents sidebar, the terminal tab, or Recent conversations updates the title in Codex. Titles changed in Codex appear in Burim.
- Previously saved Burim names are available in the name editor. Save one to make it the shared title.

### [v0.1.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.2)

- Press **⌘F** in a terminal or agent tab to find output on screen and in the scrollback. Move between matches and return to the same terminal with **Esc**.
- Press **⌘P** to open a file by name or relative path in the selected project. Search saved file contents from **Workspace files** or find and replace text in the active editor, with undo available before saving.
- Markdown opens in **Source**. Switch to **Preview** to see your edits. Change the editor font and size in **⌘,** settings.
- Press **⌘⇧P** to find saved conversations and local Codex conversations across open projects. Search by name or agent in **Recent conversations**, edit names directly, and pin conversations you want at the top.
- Name terminal tabs to distinguish shells. Named conversations appear on their tabs and in **Agents**, where you can also rename them. The sidebar marks the active agent and can filter to sessions that need input.
- Agent launch messages stay with the project or terminal that issued them.

### [v0.1.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.1)

- Use the project’s **⋯ → Recent conversations** to reopen an earlier Codex or Claude Code conversation. Add, change, or remove names to distinguish your conversations, including after restarting Burim.
- Markdown files open in **Preview**. Choose **Source** to edit, then return to the preview to see your changes before saving.
- **Workspace files** updates when files are created, renamed, moved, or deleted in the selected local project. Use the **Refresh workspace files** button to reread the tree on demand.

### [v0.1.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.0)

- Use the project’s **⋯** menu to resume its last Codex or Claude Code conversation or start a new one in a separate terminal. If the saved conversation is already open in Burim, the menu switches to its tab.
- Running `codex` or `claude` without arguments in Burim’s built-in zsh can continue the last conversation recorded for that directory. A second instance of the same agent in the project starts a new conversation.
- After a normal quit, a Codex conversation with a verified ID reopens in its original tab. If the Codex executable changed, review its new path before resuming the saved conversation in that tab.
- Exiting a terminal’s main shell closes its tab. Exiting an agent or a nested shell returns to the main shell in the same tab.
- Compatible Codex versions report when they need input. Burim can display those alerts while the app is in use. Configure input and completion alerts separately under **Agent Notifications…**.
- **⌘A** selects the input in the Codex prompt, including text composed with the macOS input method.

### [v0.0.6](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.6)

- Updated the macOS app version and release metadata to 0.0.6.

### [v0.0.5](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.5)

- Burim reopens projects and their terminal and file tabs after a normal quit. It restores the last selection and any unsaved edits you chose to keep. Restored terminals start fresh shells in their project folders.
- Double-click the blank space next to the top tabs to open and focus a terminal in the selected project.
- Receive macOS notifications when Codex or Claude Code needs input or finishes. The Dock badge counts pending input requests.
- Resize the sidebar and its sections. The file explorer shows folder levels and file types, and the title bar matches the dark workspace.
- Check for updates from the app menu. When a new version is available, a sidebar icon opens its release notes and download page link.

### [v0.0.4](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.4)

- The macOS **Agents** sidebar groups Codex and Claude Code sessions across all open projects. Start agents in a workspace terminal and click their entries to return. **Blocked** marks a session that needs input. **Done** stays visible until you return to that terminal.
- **⌘←** and **⌘→** move to the start and end of the line in the macOS terminal while preserving text composed with an input method. The terminal dashboard shows an editing cursor and supports editing and pasting at the cursor in prompts.
- Sidebar section arrows show whether a section is expanded. **About Sponzey Burim** in the app menu shows the installed version and links to the website and GitHub.

### [v0.0.3](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.3)

- The sidebar selects a project. The top tab row shows its open terminals, files, and conversations, and each project can keep multiple numbered shells.
- The sidebar shows project files and agent status. **Project skills…** opens a separate window for the selected project. Smaller windows keep the active tab and terminal’s bottom row accessible.

### [v0.0.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.2)

- Choose Korean, English, or System Default from the app menu. The macOS app and terminal dashboard share the setting and apply it while workspaces are open.
- The release introduced a new app icon.

### [v0.0.1](https://github.com/sponzey-dev/Burim/releases/tag/v.0.0.1)

- The first Apple Silicon release brought folder tabs, an integrated terminal, text editing, Codex questions and approvals, skill management, and local plugins into one window.

## 한국어

### [v0.4.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.2)

- 내장 Codex가 실행 중이면 다른 앱을 쓰는 동안에도 제목 막대의 한도를 5분마다 갱신합니다. 마지막 확인 후 1분 이상 지나 Burim으로 돌아오면 바로 다시 확인합니다.
- 연결이 끊기거나 응답 시간이 초과되면 30초 뒤 한 번 재시도합니다. 다시 실패하면 5분 간격으로 돌아갑니다. 제목 막대에는 `—`를 표시하고, 팝업에는 이전 수치와 마지막 확인 시각을 표시합니다.
- 같은 Codex 프로필을 쓰는 여러 탭은 한 번만 조회합니다. 한 탭을 닫아도 다른 탭의 수치는 유지되며, 프로필이 바뀌면 이전 수치를 지웁니다.

### [v0.4.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.1)

- Codex에서 Full Access로 전환한 뒤 대화 연결이 끊기면 **대화 찾기**에서 같은 탭에 다시 연결할 수 있습니다. 선택할 때 원본 파일을 다시 확인합니다.
- 연결 전에 입력한 이름을 보관하고, 어떤 대화에 적용할지 불분명하면 기존 이름을 바꾸기 전에 한 번 확인합니다. 이름 저장에 실패해도 연결은 유지되며 이름만 다시 저장할 수 있습니다.
- 앱을 다시 열 때 Codex 공유 데몬이 해당 터미널의 대화 조회 기록을 남기지 않아도, 저장한 대화와 현재 실행이 일치하면 연결을 복원합니다.

### [v0.4.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.0)

- 프로젝트 메뉴에서 작업공간별 배치에 이름을 붙여 저장하고 전환할 수 있습니다. 열린 탭만 재배치하고 실행 중인 셸과 미저장 편집은 유지합니다. 왼쪽 목록에서 열린 프로젝트 수를 확인하고 에이전트 행을 한 번에 접을 수 있습니다.
- 작업공간 전체에서 바꿀 내용을 미리 보고 저장할 파일을 선택할 수 있습니다. 미저장 편집이 있거나 외부에서 변경된 파일은 건너뛰고 다시 시도할 수 있습니다.
- 설치된 로컬 언어 서버를 통해 Python·TypeScript·JavaScript 코드 완성, 오류 표시와 정의 이동을 지원합니다.
- HTML을 페이지로 열고 파일 트리에서 뷰어와 원문 편집기를 선택할 수 있습니다. DMG 등 미지원 문서는 macOS 기본 앱으로 열고, 열 수 없으면 Finder에서 선택합니다.
- 파일별로 수정에 참여한 대화를 확인하고, 작업 당시의 비교를 유지한 채 현재 Git 차이를 열 수 있습니다.
- Codex와 Claude Code의 대화 연결이 늦어지면 다시 확인하고, 저장 대기 중인 이름이 다른 대화에 적용되지 않도록 보호합니다.

### [v0.3.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.2)

- 터미널 프롬프트에서 마우스 오른쪽 버튼을 놓아도 편집 메뉴가 열린 상태로 유지됩니다. 항목을 선택하거나 메뉴 밖을 클릭하거나 Esc를 누르면 닫힙니다.
- 대화를 선택하거나 다른 분할 창에 입력할 때, 에이전트 상태가 바뀔 때 작업 공간 목록이 맨 위로 튀지 않습니다. 검색·알림·단축키로 화면 밖 항목에 이동할 때만 해당 항목이 보일 만큼 스크롤합니다.

### [v0.3.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.1)

- 창을 다시 불러오면 각 탭이 실행 중인 터미널에 다시 연결됩니다. 같은 Codex 대화가 중복 실행돼 기존 대화명이 사라지고 새 이름을 저장할 수 없던 문제를 수정했습니다.
- macOS 제목 막대에 서비스별 한도의 **남은 양**을 기본으로 표시합니다. 한도 표시를 클릭해 **남은 양**과 **사용률** 중 하나를 선택하면 다른 프로젝트와 다음 실행에도 적용됩니다.

### [v0.3.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.3.0)

- macOS 제목 막대 오른쪽에서 서비스별 한도 소진율을 보고, 클릭해 초기화 시각과 마지막 확인 시각을 확인할 수 있습니다. Claude Code의 기존 상태 줄은 그대로 유지하며, 수치를 알 수 없을 때는 `—`로 표시합니다.
- **확인할 대화**에서 Burim이 먼저 감지한 입력 요청부터 대기 시간과 함께 보여 줍니다. 접힌 Codex 질문도 질문 수와 답변 단축키가 보이는 동안 **답변 필요**로 표시합니다.
- **확인할 대화**의 미확인 완료 행에서 변경 파일을 바로 검토할 수 있습니다. 터미널을 열어 답변을 보기 전까지 미확인 표시가 유지됩니다.
- Codex가 `.jsonl.zst`로 압축한 대화도 이어갈 수 있습니다. 정상 업데이트 후 프로필·폴더·대화가 일치하면 바로 재개합니다. 원본을 확인할 수 없을 때는 설치 확인을 반복하지 않고 기존 연결을 유지합니다.

### [v0.2.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.2)

- 작업 공간 검색에서 **확인할 대화**를 선택하면 모든 열린 프로젝트의 입력 요청과 미확인 완료 답변을 순서대로 볼 수 있습니다. 선택한 요청이 바뀌면 이동하기 전에 다시 선택하도록 안내합니다.
- 에이전트가 출력한 파일 링크에 현재 Mac의 호스트 이름이 들어 있으면 열리지 않던 문제를 수정했습니다. 터미널과 마크다운에서 공백이나 괄호가 있는 경로를 더 정확하게 인식하고, 터미널에서 여러 줄에 걸친 링크도 열 수 있습니다.
- 왼쪽 목록의 상태 건수를 작업 공간 이름 옆에 배치했습니다. 폭이 좁아도 이름이 서로 다른 부분을 남기고, 같은 이름의 대화에는 터미널 번호를 표시합니다. 마우스를 올리면 전체 정보를 볼 수 있습니다.

### [v0.2.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.1)

- 완료한 Codex 작업의 에이전트 행에서 변경 파일 수를 누르면 해당 작업 시간에 달라진 파일이 열립니다. 두 작업이 겹쳐도 각 구간을 구분하고 파일 검토 후에도 터미널 답변은 미확인으로 남습니다.
- 작업 공간을 접어도 작업 중·입력 필요·미확인 완료 건수가 보입니다. 입력 요청이나 미확인 답변만 모아 원하는 에이전트를 열 수 있습니다.
- 열린 작업 공간을 이름이나 경로로 검색하고 왼쪽 목록 순서를 유지하면서 자주 쓰는 프로젝트를 검색 결과 맨 위에 고정할 수 있습니다. 정상 종료 후 고정과 접힘 상태를 복원합니다.
- **⌃Tab**으로 작업 공간을 넘나들며 최근 탭을 고릅니다. Control을 놓으면 이동하고 **Esc**를 누르면 취소합니다.
- Codex에서 Full Access 등으로 권한을 바꿀 때 대화 연결이 끊기면 직전 대화명을 표시하며 연결을 다시 확인합니다. 링크 열기 경고는 5초 후 자동으로 닫힙니다.

### [v0.2.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.0)

- 같은 경로에서 Codex나 Claude Code가 정상적으로 업데이트되면 저장한 대화를 바로 이어갈 수 있습니다. 설치 출처가 불확실하면 실행 파일 경로를 먼저 확인할 수 있고, 취소해도 기존 연결은 유지됩니다.
- 각 작업 공간 이름 아래에 에이전트와 대화명, 상태가 함께 표시됩니다. **작업 공간** 옆의 깔때기 아이콘을 누르면 답변이나 승인을 기다리는 에이전트만 볼 수 있습니다.
- 작업 공간 이름을 위아래로 끌면 소속 에이전트도 함께 이동합니다. 화면 분할과 활성 탭은 그대로 유지되고, 정상 종료 후 다시 열어도 바꾼 순서가 복원됩니다.
- 터미널을 시작하는 동안 미저장 편집본이 복구 목록에서 일시적으로 빠질 수 있던 문제를 수정했습니다.

### [v0.1.9](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.9)

- 프로젝트를 열거나 복원하면 현재 Codex 프로필에서 찾은 로컬 대화가 **최근 대화**에 함께 표시됩니다. 기존 연결이 없을 때 **마지막 대화 이어가기**를 누르면 원본이 확인된 유일한 후보를 재개하고, 후보가 여러 개면 선택할 수 있습니다.
- **⌘⇧P**로 열린 모든 프로젝트에서 저장한 대화와 로컬 Codex 대화를 검색하세요. ID 끝자리로도 찾을 수 있고, 검색 결과가 늦게 추가돼도 선택한 대화가 유지됩니다. 이미 열린 대화는 기존 탭으로 이동합니다.
- 원본 파일 없이 기록만 남은 대화는 **기록만 확인 · 재개 시도**로 표시합니다. 직접 선택해야 재개를 시도하며, Codex가 재개를 거절해도 이전 연결은 유지됩니다.

### [v0.1.8](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.8)

- 마크다운 본문이 그대로여도 작업 공간의 그림이 바뀌면 미리보기가 갱신됩니다. 가려졌던 작업 공간으로 돌아오면 열린 파일을 다시 확인하고 미저장 편집을 유지합니다.
- 문서 도구 모음의 **현재 파일 새로고침**으로 한 탭만 다시 확인할 수 있습니다. 이미지와 PDF는 같은 탭에서 갱신됩니다. PDF 교체 후 읽던 쪽이 사라지면 마지막 쪽을 보여 줍니다.
- 터미널을 우클릭하면 사용 가능한 편집 명령과 단축키가 표시됩니다. 방향키와 Enter로 실행하거나 Esc로 입력창에 돌아가세요. 하단 안내가 사라진 좁은 칸에서도 Codex 입력을 선택할 수 있습니다.
- 탭이나 분할 칸을 옮긴 직후 바로 입력할 수 있습니다. 전환 직후 검색창을 열어도 입력 포커스가 원래 칸으로 돌아가지 않습니다.

### [v0.1.7](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.7)

- 탭 제목을 좌우로 끌어 순서를 바꾸세요. 양끝에 머물면 자동으로 스크롤되고, 탭 어디서나 마우스 휠을 클릭하면 닫힙니다. 고정 탭은 앞쪽에 유지됩니다.
- Codex 입력창에서 선택한 글자를 **⌘X**로 잘라낼 수 있습니다. 복사에 실패하거나 선택이 바뀌면 입력을 그대로 둡니다. 축약된 붙여넣기, 첨부물과 터미널 출력은 제외됩니다.
- 파일 트리의 Git 상태 표시나 **최근 변경**에서 비교를 여세요. 한 열·좌우 보기를 전환하고 구문 색상, 줄 안에서 바뀐 부분과 추가·삭제 줄 수를 확인하세요. 변경 구간이나 같은 그룹의 이전·다음 파일로 이동할 수 있습니다.
- **작업 공간 파일** 옆 아이콘으로 파일·폴더를 만들고 작업 비교를 시작·종료하거나 변경을 검토할 수 있습니다. 사이드바가 좁으면 나머지 도구는 **⋯**에 표시됩니다.
- 한 폴더에 Codex 탭이 여러 개 있어도 확인된 대화를 더 안정적으로 다시 연결합니다. **대화 찾기**에서 이미 열려 있는 Codex·Claude Code 대화를 선택하면 일치 여부를 확인해 기록을 복원하고 기존 탭으로 이동합니다.

### [v0.1.6](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.6)

- 갑자기 종료된 뒤에는 **미저장 파일 복구**에서 편집 내용과 커서 위치를 복구할 수 있습니다. 이 Mac의 사용자 전용 폴더에 저장되는 임시본에는 `.env` 같은 민감한 내용도 포함될 수 있습니다. 마지막 보관 이후의 입력은 복구되지 않을 수 있습니다.
- 에이전트와 같은 파일을 수정했다면 **⌘S**로 변경된 줄을 비교하세요. 서로 다른 줄의 수정은 미리보기에 함께 반영되고, 겹친 구간은 각각 선택하거나 직접 수정한 뒤 결과를 확인해 저장할 수 있습니다.
- 직접 지정한 구간이나 Codex가 시작과 끝을 알린 작업의 파일 변경을 나란히 비교할 수 있습니다. 같은 시간에 다른 도구가 편집한 내용도 포함될 수 있습니다.
- 터미널 출력의 파일 경로와 웹 링크를 클릭해 여세요. 이미지와 PDF는 읽기 전용 탭에서 보고, SVG·CSV·JSON은 편집 중에도 미리 볼 수 있습니다. Codex 프롬프트에서 선택한 화면 속 텍스트는 **⌘C**로 복사하세요.
- 프로젝트와 파일을 칸 가장자리로 끌어 화면을 나누세요. 탭을 고정하거나 같은 칸의 다른 저장된 파일만 닫고, **⌘⇧T**로 닫은 파일을 다시 열 수 있습니다. 편집기 위 경로와 이동 버튼으로 상위 폴더나 이전 편집 위치로 돌아갈 수 있습니다.
- 우클릭 메뉴가 마우스 위치에서 열리고 창 경계 안에 표시됩니다.

### [v0.1.5](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.5)

- **작업 공간 파일**에서 파일·폴더·빈 곳을 우클릭해 새 파일과 폴더를 만드세요. 이름을 바꾸거나 같은 프로젝트 안에서 잘라내기·복사·붙여넣기를 할 수 있습니다. 복사할 때는 디스크에 저장된 내용을 사용합니다.
- 폴더 이름을 바꾸거나 옮겨도 열린 파일의 초안은 새 경로에 연결됩니다. **휴지통으로 이동**은 대상을 한 번 확인하며, 해당 파일이나 폴더 안에 미저장 편집이 있으면 중단합니다.
- 절대 경로나 프로젝트 기준 상대 경로를 복사하고 Finder에서 폴더를 확인하세요. 기존 셸을 유지하면서 선택한 위치에 새 터미널도 열 수 있습니다.

### [v0.1.4](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.4)

- 여러 프로젝트를 나란히 띄우고 각 프로젝트 안에서 터미널과 파일을 나눠 볼 수 있습니다. 탭을 더블클릭해 해당 칸만 확대하거나 **⌘⌥ + 방향키**로 이동하고, 칸 크기를 균등하게 맞출 수 있습니다. 정상 종료 후 다시 열면 두 단계의 배치가 복원됩니다.
- **작업 공간 파일 → 최근 변경**에서 화면에 가려진 동안의 변경까지 열린 로컬 프로젝트별로 최대 100개 경로를 확인합니다. 행 오른쪽의 비교 아이콘을 누르면 스테이징한 변경과 이후 수정을 따로 검토할 수 있습니다. 프로젝트를 닫으면 해당 목록이 비워집니다.
- 열어 둔 파일이 디스크에서 바뀌면 자동으로 갱신합니다. 저장하지 않은 편집은 유지하고 저장할 때 두 버전을 비교합니다. 파일을 우클릭하면 Finder에서 위치를 확인할 수 있습니다.
- 원문 편집기에 줄 번호, **⌃G** 줄 이동, 코드 접기와 Python·셸 스크립트 등 여러 언어의 구문 강조를 추가했습니다. 확장자 없는 Python·셸 스크립트도 첫 줄로 인식합니다.
- 로컬 기록에서 누락된 Codex·Claude Code 대화를 찾을 수 있습니다. **에이전트**에서 연결 상태를 확인하고 재개한 Codex 대화를 같은 탭에 다시 연결할 수 있습니다. Codex 요청의 종류가 확인되면 **답변 필요**와 **승인 필요**를 구분해 표시합니다.
- 사이드바에서 조절한 크기를 기억합니다. 작업 공간 행의 **×**로 해당 프로젝트를 바로 닫을 수 있습니다.

### [v0.1.3](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.3)

- 같은 로컬 Codex 프로필을 쓰면 Burim과 `codex resume` 목록에 같은 대화 이름이 표시됩니다. 에이전트 목록, 터미널 탭, 최근 대화에서 이름을 바꾸면 Codex에 저장됩니다. Codex에서 바꾼 이름도 Burim에 반영됩니다.
- 이전에 Burim에 저장한 이름은 편집창에서 확인할 수 있습니다. 해당 이름으로 저장하면 Codex와 Burim에서 함께 사용합니다.

### [v0.1.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.2)

- 터미널이나 에이전트 탭에서 **⌘F**로 현재 화면과 스크롤백을 검색합니다. 이전·다음 결과로 이동하고 **Esc**로 같은 터미널에 돌아갑니다.
- **⌘P**로 선택한 프로젝트의 파일을 이름이나 상대 경로로 엽니다. **작업 공간 파일**에서 저장된 파일 내용을 검색하고, 에디터에서 현재 파일의 한 건 또는 모두를 바꾼 뒤 저장 전에 되돌릴 수 있습니다.
- 마크다운 파일을 **원문**으로 열고 **미리보기**에서 편집 내용을 확인합니다. **⌘,** 설정에서 에디터 글꼴과 크기를 조정할 수 있습니다.
- **⌘⇧P**로 열린 프로젝트 전체에서 저장한 대화와 로컬 Codex 대화를 찾아 다시 엽니다. 프로젝트의 **최근 대화**에서 이름이나 에이전트로 검색하고, 이름을 바로 편집하거나 자주 쓰는 대화를 상단에 고정할 수 있습니다.
- 터미널 탭에 이름을 붙여 셸을 구별할 수 있습니다. 저장한 대화 이름은 탭과 **에이전트** 목록에 표시되며 목록에서도 수정할 수 있습니다. 활성 에이전트가 표시되고 입력을 기다리는 세션만 골라 볼 수 있습니다.
- 에이전트 실행 안내는 안내가 발생한 프로젝트나 터미널에 표시됩니다.

### [v0.1.1](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.1)

- 프로젝트 **⋯ → 최근 대화**에서 이전 Codex·Claude Code 대화를 다시 열 수 있습니다. 대화 이름을 지정·변경·삭제할 수 있고, 붙인 이름은 Burim을 다시 열어도 표시됩니다.
- 마크다운 파일은 **미리보기**로 열립니다. **원문**에서 편집하고 미리보기로 돌아가 저장 전 변경 내용도 확인할 수 있습니다.
- 선택한 로컬 프로젝트의 파일 생성·이름 변경·이동·삭제가 **작업 공간 파일**에 자동 반영됩니다. 제목 옆 **새로고침** 버튼으로 목록을 즉시 다시 읽을 수 있습니다.

### [v0.1.0](https://github.com/sponzey-dev/Burim/releases/tag/v0.1.0)

- 프로젝트 **⋯** 메뉴에서 마지막 Codex·Claude Code 대화를 이어 가거나 별도 터미널에서 새 대화를 시작할 수 있습니다. 저장된 대화가 Burim에서 이미 열려 있으면 해당 탭으로 이동합니다.
- Burim 내장 zsh에서 `codex` 또는 `claude`를 옵션 없이 실행하면 해당 폴더에 기록된 마지막 대화를 이어 갈 수 있습니다. 같은 프로젝트에서 해당 에이전트를 한 번 더 실행하면 새 대화가 열립니다.
- Burim을 정상 종료했다가 다시 열면 ID가 확인된 Codex 대화가 원래 탭에서 열립니다. Codex 실행 파일이 바뀌면 새 경로를 확인한 뒤 같은 탭에서 저장된 대화를 이어 갈 수 있습니다.
- 터미널의 기본 셸을 종료하면 탭이 닫힙니다. 에이전트나 하위 셸을 종료하면 같은 탭의 기본 셸로 돌아갑니다.
- 호환되는 Codex 버전이 보내는 상태 정보로 입력이 필요한 세션을 표시합니다. Burim 사용 중에도 입력 대기 알림을 받을 수 있고, **에이전트 알림…**에서 입력 대기와 응답 완료 알림을 각각 설정할 수 있습니다.
- Codex 프롬프트에서 **⌘A**로 입력 전체를 선택할 수 있습니다. macOS 입력기로 조합 중인 텍스트도 포함됩니다.

### [v0.0.6](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.6)

- macOS 앱 버전과 배포 메타데이터를 0.0.6으로 갱신했습니다.

### [v0.0.5](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.5)

- Burim을 정상 종료했다가 다시 열면 프로젝트와 터미널·파일 탭, 마지막 선택이 복원됩니다. 종료할 때 보관한 초안도 이어서 편집할 수 있습니다. 터미널은 각 프로젝트 폴더에서 새 셸로 시작합니다.
- 상단 탭 옆 빈 공간을 더블클릭하면 선택한 프로젝트에 터미널이 열리고 입력 포커스가 이동합니다.
- Codex나 Claude Code가 입력을 기다리거나 작업을 완료하면 macOS 알림을 받을 수 있습니다. Dock 배지에는 입력이 필요한 요청 수가 표시됩니다.
- 사이드바의 너비와 영역별 높이를 조절할 수 있습니다. 파일 탐색기는 폴더 계층과 파일 유형을 표시하고, 타이틀바는 작업 영역의 어두운 색상과 이어집니다.
- 앱 메뉴에서 업데이트를 확인할 수 있습니다. 새 버전이 있으면 사이드바 아이콘이 나타나고, 변경 내역과 다운로드 페이지 링크를 엽니다.

### [v0.0.4](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.4)

- macOS 앱의 **에이전트** 사이드바가 열린 모든 프로젝트의 Codex·Claude Code 세션을 프로젝트별로 보여줍니다. 작업 공간 터미널에서 에이전트를 실행하고 목록에서 해당 터미널로 돌아갈 수 있습니다. **입력 필요**는 응답을 기다리는 세션을 표시하며, **완료**는 해당 터미널로 돌아갈 때까지 표시됩니다.
- macOS 터미널에서 입력기로 조합한 텍스트를 보존하면서 **⌘←**와 **⌘→**로 줄의 처음과 끝으로 이동할 수 있습니다. 터미널 대시보드의 입력란에도 커서가 표시되며 커서 위치에서 수정하거나 붙여넣을 수 있습니다.
- 사이드바의 화살표가 펼침·접힘 상태를 표시합니다. 앱 메뉴의 **Sponzey Burim 정보**에서 설치 버전과 웹사이트·GitHub 링크를 확인할 수 있습니다.

### [v0.0.3](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.3)

- 사이드바에서 프로젝트를 고르면 상단에 해당 프로젝트의 터미널·파일·대화 탭이 표시됩니다. 프로젝트마다 번호가 붙은 셸을 여러 개 유지할 수 있습니다.
- 사이드바에서 프로젝트 파일과 에이전트 상태를 확인하고, **프로젝트 스킬…**을 별도 창에서 열 수 있습니다. 작은 창에서도 활성 탭과 터미널의 마지막 행에 접근할 수 있습니다.

### [v0.0.2](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.2)

- 앱 메뉴에서 한국어, 영어, 시스템 기본값을 선택할 수 있게 됐습니다. macOS 앱과 터미널 대시보드가 설정을 공유하며, 작업 공간을 연 상태에서도 적용됩니다.
- 새 앱 아이콘을 적용했습니다.

### [v0.0.1](https://github.com/sponzey-dev/Burim/releases/tag/v.0.0.1)

- 첫 Apple Silicon 배포판에서 폴더 탭, 내장 터미널, 파일 편집, Codex 질문·승인, 스킬 관리, 로컬 플러그인을 한 창에 모았습니다.
