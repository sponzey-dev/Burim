# Sponzey Burim

[English](README.md) · [한국어](README.ko.md)

Sponzey Burim is a macOS workspace for developers who use AI coding agents across several projects. Switch projects in one window and return to each folder’s terminals, Codex sessions, and files. Sponzey Burim is built with Rust and Tauri.

## Install on macOS

**Apple Silicon (M-series), macOS 15 or later.** Download `Burim_0.2.2_macos_arm64.dmg` and `SHA256SUMS` from the [v0.2.2 release](https://github.com/sponzey-dev/Burim/releases/tag/v0.2.2).

This release uses an ad hoc signature and has no Apple notarization or verified Developer ID. macOS may block the first launch. Managed Macs can prohibit an exception.

1. Save both files in the same folder. Open Terminal in that folder and run `shasum -a 256 -c SHA256SUMS`. Continue only if the DMG reports `OK` and you trust the source. The checksum verifies the downloaded bytes.
2. Open the DMG, drag the app to **Applications**, and open it from Finder.
3. If macOS blocks the app because the developer or notarization could not be verified, an app-specific **Open Anyway** option may appear in **System Settings → Privacy & Security** after the first attempt. Use it only if you trust the source and have verified the download. Stop if macOS reports damage or malware, the checksum fails, or your organization blocks the app. [Apple’s safe opening guide](https://support.apple.com/en-us/102445)
4. Press **⌘O**, select a project folder, and run `pwd` in the first terminal. Use **+** in the top row to open another shell in the same project.

## Workspaces, terminals, and files

1. Press **⌘O** to open a folder and start its first terminal. Select projects under **Workspaces** on the left. Each project starts with a single tab row. Use the top-row **+** to add a terminal, or open a project’s right-click or **⋯** menu and choose **New terminal**. Switch shells using their numbered tabs.
2. Expand folders under **Workspace files** to open files. The visible tree for the selected local project updates when files are added, moved, renamed, or removed. Open files also update when an agent or another editor changes them. Burim keeps unsaved edits and lets you compare both versions when you save. Use the refresh icon in the heading or **⋯** menu to check the tree and open files on demand. Switch between **Source** and **Preview** for Markdown. Press **⌘S** to save the active file. A dot marks unsaved edits. Switching projects preserves tabs and drafts. Use **Recent folders** in the sidebar to reopen a project.
3. Install and sign in to Codex CLI or Claude Code separately. Run `codex` or `claude` in a workspace terminal and answer questions and approvals there. Each workspace lists its running agents below its name. Select an entry to jump to its terminal. Continue external CLI sessions in their original terminals.
4. Right-click a project or choose **⋯ → Project skills…**. The separate window stays with that project. To close a tab, click its **×** or middle-click anywhere on the tab. To close the whole project, use the × next to **⋯** on its workspace row or choose **⋯ → Close workspace**.

**Return to a recent tab.** Tap **⌃Tab** to switch to the last tab you used across all workspaces in this window. Hold Control and press Tab repeatedly to browse, or use **⌃⇧Tab** to go backward. Release Control to switch or press **Esc** to stay on the current tab.

**Search open workspaces.** Click the magnifier beside **Workspaces** and type a project name or path. Choose a result with the arrow keys and Enter, click it, or press Esc to cancel. Use the pin beside a result to keep it at the top of searches. Pinned workspaces appear first, with each group sorted by recent use. Your sidebar order stays the same.

**Needs attention.** In workspace search, choose **Needs attention** to see requests for input followed by unread completions, including those in collapsed workspaces. Search by workspace name, path, conversation name, or agent. Click a row or use the arrow keys and Enter to open that terminal.

**Check agent status.** Click the arrow beside a workspace to collapse its agents. The clock shows how many are working, the speech bubble shows how many need input, and the checkmark shows unread completions. Click a count to open a single match or choose from several. Viewing a completed tab clears only its own marker. Opening a request never sends a reply or an approval.

Beside **Workspaces**, click the funnel for **Needs input only** or the checkmark for **Unread completions only**. Both filters reveal matching agents in collapsed groups. Click the active filter again to restore the previous view. After a normal quit, restored workspaces keep their search pins and collapsed state.

If both versions changed, press **⌘S** and use **Previous change** and **Next change** to review the edits. The preview combines changes on separate lines. For each overlap, choose **Use my edits**, **Use disk**, or **Edit manually**, then **Save merged file**. If the file changes again, expand the previous result to copy any edits you want to keep. If a restored draft has no verified original or the comparison exceeds the merge limit, review and choose between the two full versions.

**Recover unsaved changes** · After an unexpected quit, expand the file path under **Recover unsaved changes**. Choose **Recover** to continue editing at the saved cursor position, or **Discard** to remove the copy. If the file moved or another draft is open, you can copy the text from the recovery panel. The original file changes only when you save.

Burim temporarily stores unsaved text and selections in a folder restricted to your Mac user account. These copies can include sensitive files such as `.env`. Changes made since the last successful copy may be missing. Saving or discarding an edit clears its copy. On a normal quit you can still choose which drafts to keep.

**Refresh a document.** Click the refresh icon in a file’s toolbar to check just that tab. Local pictures in a Markdown preview update even if the text stays the same. Return to a hidden workspace to see changes made while it was out of view. A replaced PDF keeps your page and zoom. If the new document is shorter, Burim shows its last available page. Refreshing preserves unsaved edits.

**Copy and cut prompt text.** Press **⌘C** to copy a terminal selection. In the Codex prompt, drag to select text or use **⌘A** to select the entire draft, then press **⌘X** to cut. If you switch tabs or change the selection while copying, Burim leaves the draft intact. Burim skips drafts that scroll beyond the visible input area. Cut is unavailable for collapsed pastes, image attachments, unfinished input compositions and terminal output. **Ctrl+C** and **Ctrl+X** still go to the CLI.

**Terminal edit menu.** Right-click the terminal to see available commands and shortcuts. Selected output can only be copied. Use ↑ and ↓ to choose a command, Enter to run it, or Esc to return to the input. The menu blocks multiline pastes when the terminal would interpret a line break as Enter.

**Open terminal links.** Click a link or a path such as `src/app.py:12:3` in agent output to open the file at that line and column. Relative paths start at the workspace root in the terminal and at the document’s folder in Markdown previews. For spaces or parentheses, try `[guide](<docs/my guide (v2).md>)` in terminal output, or quote the path. Burim accepts `file:` links with no host, `localhost` or this Mac’s exact hostname. It blocks other file hosts. Image and PDF links reuse the matching viewer tab. HTTP and HTTPS links open in your default browser. Links containing a username or password are blocked. For absolute paths and `~/` files outside the workspace, confirm the full path to reveal the file in Finder. If a link cannot open, the warning closes automatically five seconds after the last failure. Select **×** to dismiss it sooner.

### Split workspaces and tabs

- **Reorder workspaces.** Drag a workspace name up or down to the insertion line in the list. Its agents move with it. The split layout and input focus stay in place. Burim restores the order after a normal quit. Press Esc to cancel.
- **Show projects side by side.** Drag an open project that is off screen from the sidebar to an edge of the project you want to split. The highlighted half shows where it will appear. Drop in the center or press Esc to cancel. Restore a maximized workspace first. Alternatively, in the **⋯** menu of the project currently out of view, choose **Open workspace to the right** or another direction. Clicking a project already on screen focuses its pane. Clicking a hidden project replaces only the focused pane.
- **Reorder tabs.** Drag a tab label left or right along its row and release at the mint line. Hold near either end to scroll. Pinned tabs move within the leading group and other tabs move behind them. Press Esc to cancel.
- **Split within a project.** Choose a direction from **◫** in the tab bar or drag a tab to a pane edge. Splitting a lone tab creates an empty pane. Drag tabs between groups in the same project or choose **◫ → Merge this group**.
- **Maximize and restore.** Double-click a tab label or choose **◫ → Maximize this pane** to fill just its workspace. Double-click again or use **❐** to return. Use **⛶** in the split header to maximize a whole workspace. You can restore the two levels independently.
- **Move between panes.** Hold **⌘⌥** and press an arrow key to focus a neighboring pane. The file tree follows you across projects. Navigation skips panes hidden by a maximized view.
- **Distribute evenly.** Use **⊞** in the split header for workspaces or **◫ → Distribute panes evenly** within one workspace. Restore the relevant level before distributing it. After a normal quit, Burim keeps the adjusted layout and clears temporary maximization.
- **Resize and return.** Drag a divider or focus it and use the arrow keys. Scroll inside a split if the window gets too small. The **×** in the split header hides the workspace and keeps its tasks running. The sidebar **×** closes the workspace. After a normal quit, Burim restores both layouts and their selections.

### Manage tabs

- Right-click a terminal, agent or file tab and choose **Pin tab** to keep it at the front of its pane. Choose **Unpin tab** to release it. Restored tabs keep their pins after a normal quit. You can still close a pinned tab with ×. A terminal tab closes when its main shell exits.
- Right-click the tab to keep and choose **Close other saved files in this pane**. This closes other saved files and read-only viewers in that pane. Pinned tabs, unsaved edits, files being saved, terminals, agents and comparisons stay open.
- Press **⌘⇧T** or choose **◫ → Reopen closed file** to open the last file closed in this project. Repeat to work back through earlier files. Burim reuses an existing tab with its edits or reads the latest file on disk. Discarded drafts stay discarded. Closing the project clears this history.

### Open files and search

Press **⌘P** to open a file in the selected project by its name or relative path. Use the search icon in the **Workspace files** heading or **⋯** menu to search saved text and jump to a matching line. Use **⌘F** in an editor tab to find and replace text in the current file, including unsaved edits. In a terminal or agent tab, **⌘F** searches the current screen and scrollback. Move with **Enter** or **Shift+Enter**, then press **Esc** to return to the terminal.

In the source editor, press **⌃G** or choose **Go to Line** and enter a line number. Press Enter to jump or Esc to cancel. Use the arrows beside line numbers to fold code. Searching or jumping to a hidden line reveals it. Tab and Shift+Tab change the indentation of the current or selected lines. Enter indents the new line. Press Esc in the editor to focus the toolbar and Esc again to return.

Use the file-plus and folder-plus icons beside **Workspace files** to create an item in the selected folder, beside the selected file, or at the project root when nothing is selected. In a narrow sidebar, open **⋯** for the remaining tools. Hover over an icon or focus it with Tab to see its name.

Right-click or Control-click an item under **Workspace files**, or focus it and press Shift+F10.

- Choose **New File** or **New Folder** to create an item inside a folder, beside a file, or at the project root from the heading or blank space. Enter confirms the name and Esc cancels.
- **Rename** and **Cut → Paste** carry open drafts and their save paths along with the item. **Copy → Paste** copies the saved contents on disk. Work with one item at a time within the same workspace. Existing items are never overwritten. For a copy in the same folder, enter another name.
- **Move to Trash** applies to the file or the entire folder. Save or close modified tabs first. The operation stops if the Trash is unavailable.
- Use **Show in Finder**, **Copy Path** or **Copy Relative Path** to locate an item. **Open in New Terminal** starts a shell in the folder and keeps existing terminals running.

The source editor highlights these formats without a language server or extra setup.

- Python, shell scripts (shared syntax for `.sh`, `.bash`, and `.zsh`), YAML, TOML, `.env` and `.env.*`
- JavaScript and TypeScript (including JSX and TSX), HTML, CSS, JSON, Markdown, XML, SQL, INI, Dockerfile
- Rust, Dart, Go, C, C++, C#, Java, Kotlin, Swift, PHP, Ruby

When you open a script without a file extension, Burim checks its first line for a Python or shell interpreter such as `#!/usr/bin/env python3` or `#!/bin/zsh`. It treats `.h` as C and `.hpp` as C++. Unrecognized formats open as plain text.

**Navigate files.** Opening a file reveals its path in the tree. Click an ancestor above the editor to locate that folder. Use ← and → to revisit edit positions in the same project. Drag a file into the middle of a pane to open it there, or onto an edge to split the pane. An existing tab moves with its draft. Use **Collapse all folders** to fold the tree.

**Preview documents.** Read-only tabs support PNG, JPEG, GIF and WebP up to 8 MiB and unencrypted PDF up to 32 MiB. Zoom, return to 100%, fit to the pane or turn PDF pages. Use **Preview** in SVG, CSV and JSON editors to view unsaved changes. SVG previews block scripts and external references.

**Review work.** When Burim sees a task start and finish normally in an embedded Codex terminal, the agent row shows an **overlapping documents icon and a changed file count**. Click it or focus it and press Enter to review changes during that task. `…` means preparing, `*` marks partial results, and `!` indicates a failed comparison. Opening the comparison or a file leaves the reply unread. After reading the reply in the terminal, you can still reopen the result until the next task starts or the record expires.

**Manual comparisons and history.** Manual comparisons also work with Claude Code or when task signals are missing. To choose your own interval, click ▶ (Compare from now) beside **Workspace files**. Begin work once the hourglass becomes a square. Click ■ (Finish comparison) to compare the two versions on disk side by side. Use the clock icon (Review changes during work) to switch between intervals and files. Concurrent edits by other tools are included. Line totals exclude files with missing baselines, binary content or exceeded limits. Closing the workspace clears its comparisons.

Expand **Workspace files → Recent changes** to see up to 100 paths in the current project, most recently detected first. In projects without Git, a mint dot marks these files in the tree. Click a path to open its source or the two-document icon on the right to review its current Git changes. You can review a deleted file if Git still has a comparison for it.

Burim watches open local workspaces even while hidden. Reverted files can stay in the list. File events cannot identify which agent made a change. Closing a workspace clears its list. Quitting Burim clears all lists.

In Git projects, **M** means modified, **A** added, **U** untracked, **R** renamed, **!** conflicted, and **?** unreadable. **MM** means you staged an edit and then modified the file again on disk. Click the letters to compare changes. If there are two versions, choose one or press Esc to return. Click the filename to open the source.

When you revert all Git changes, the marker disappears even if the file remains in Recent changes. The dot on the editor tab tracks unsaved edits separately. If staging changes outside the open folder go undetected, for example in a repository subfolder, return to the Burim window or refresh the file tree.

For a local Git project, click the branch icon beside **Workspace files** or in **⋯** to review changes. A file can appear under both **Staged** (last commit to index) and **Unstaged** (index to disk). Select a file to compare it. Click a current line to open its source when the versions match. Unsaved drafts stay in the editor. Changes refresh automatically on watched folders, or use **Refresh workspace files**. This view is read-only.

The **Git diff tab** shows the old version on the left and the new version on the right in wide panes. Narrow panes show removals (−) and additions (+) in one column. Use the layout icons to choose a unified or side-by-side view for this tab. Select **A** to switch automatically with the pane width again.

Underlined highlights show the words or characters that changed within matching lines. Supported languages use the editor’s syntax colors. Long lines and large edits may show only whole-line changes. **+12 −5** means this comparison adds 12 lines and removes 5. Replacing one line counts as one addition and one removal.

Use the up and down arrow buttons to move between changes in this file. **2/5** means the second of five changes. Consecutive removals and additions count as one change. Switching views keeps your place. Deleted lines and staged versions that differ from disk have no source jump.

Use the **page icons with left and right arrows** to move between files in the same Staged or Unstaged group. Navigation follows the Git list even when you start from the tree or Recent changes. The same tab keeps your layout and shows the first change in each file. You can move on even when a file’s comparison is unavailable.

Open the terminal tab’s **⋯** menu to name it. The name returns with the tab after a normal restart. A saved conversation name appears on its agent tab and under its workspace. For a new built-in agent, use the pencil even before your first message. While **Name pending** is shown, the name appears on the tab and under its workspace. Burim saves it once the CLI confirms the new conversation after your first message. Exiting the agent before confirmation discards the pending name. Rename external agents’ conversations in the terminals where they are running.

Each agent row shows whether Burim saved a link to each built-in conversation. **Pending** usually clears after the first message. If saving fails, check folder access and choose **Retry save** on that row. For an unverified conversation, choose **Find chat** to search that project. When you quit, Burim warns about unsaved links and names. An empty new conversation with no name is excluded. The CLI keeps the conversation itself.

When Codex stops reporting the current conversation, including after a switch to **Full Access**, the tab and workspace row show **Checking link** and then **Last verified** with the last known title. While that label is visible, Burim pauses renaming and automatic resume. Once Codex reports a verifiable conversation again, its title and save status return automatically. If you quit before verification, you can still open a previously saved conversation from **Recent conversations**.

When you switch conversations with `/resume` in Codex, Burim checks the active ID against the local conversation and retries if the first entry is delayed. **Find chat** on the agent row can recreate a missing Burim record in the same tab. If the ID is missing, Burim checks the foreground Codex process’s local history reads against the project’s active conversations. It retries when you save a name. If that check is inconclusive, choose **Save for this tab** on the matching conversation. Burim checks the project directory and Codex profile and excludes empty conversations. If the pending name needs confirmation, compare the names and choose **Apply name** or **Cancel**. Cancelling keeps the link. Burim keeps pending names as drafts when you quit normally with the tab open.

Reopen a confirmed conversation from **Recent conversations**. Even with several Codex conversations in one folder, Burim can reconnect each tab when the requested ID matches that process’s history read, profile, and local record. Burim checks pending connections again before a normal quit. If Burim lost the record for an open Codex or Claude Code conversation, select it in **Find missing conversations**. Once Burim verifies the running conversation, it restores the record and focuses the existing tab.

For an older saved tab with a pending name but no ID, Burim can restore the existing link if the workspace has one terminal, the name matches the latest saved Codex conversation and that conversation is the only unarchived one in the directory. The profile, executable and local source must also match. Recovery uses read-only metadata from supported Codex versions.

Turn on **Needs input only** using the funnel icon beside **Workspaces** to find Codex or Claude Code sessions waiting for a reply or approval across open projects. Select an entry to open its terminal. When Burim can identify the request, the Codex row and its notification show **Answer needed** for questions or **Approval needed** for permissions. Both use the existing input notification setting. A question in ordinary chat text alone does not trigger an alert.

Exiting a terminal’s main shell closes its tab. Exiting an agent or a nested shell returns you to the main shell in the same tab.

A project’s **⋯** menu can continue its last recorded Codex or Claude Code conversation from the project root or a subfolder, in its original working directory. If it’s already running in Burim, the menu selects that terminal. Choose **New Codex conversation** or **New Claude Code conversation** to start in a separate tab.

When you open a project, **⋯ → Recent conversations** also shows conversations found in the current local Codex profile. **Local history** identifies a conversation with a matching file. **Record only · Try resuming** means Burim found metadata only. Select it to try opening it. Codex may require the original file.

When you continue a Codex conversation, Burim prefers its last confirmed link. If there is no saved link and a complete search finds just one conversation with its original file, Burim resumes it. Otherwise, choose from the list. Searching, cancelling or a failed resume leaves the previous link intact. Use **Find missing conversations** to recheck Codex and Claude Code. Other profiles and unsupported formats may be unavailable.

Choose **⋯ → Recent conversations** to reopen a specific conversation Burim recorded for that project. The list starts with the last saved conversation for each agent and adds conversations as Burim confirms them. Enter a name directly in the list and click **Save**. Codex conversations share the name shown by `codex resume` when both use the same local Codex profile. Codex requires a name when renaming. For Claude Code, clear the field and click **Save** to remove the name in Burim. **Close** discards unsaved edits. Search by conversation or agent name, or pin a conversation to keep it at the top.

Press **⌘⇧P** to search saved conversations and local Codex conversations from the current profile across all open projects, including workspaces off screen. Enter a conversation name, agent, project name, path, or part of the last eight characters of the ID. Check the path to tell projects with the same name apart. Selecting an open conversation returns to its tab. For **Record only · Try resuming**, click the row or select it with the arrow keys and press Enter. If Codex cannot resume without the original file, your previous connection stays intact.

After a Codex or Claude Code update, Burim resumes directly when it can verify the same launcher, publisher signature, product, profile, project and conversation source. If the installation is uncertain, review the executable path with **Resume conversation** in the same Codex tab or at the Claude Code confirmation prompt. Older Claude Code records without installation details also require confirmation. Cancelling keeps the saved link.

Run `codex` or `claude` without arguments in Burim’s built-in zsh to continue the last conversation Burim recorded for that directory. If the same agent is already running in the project, the new launch starts a separate conversation. Use `command codex` or `command claude` to explicitly start fresh.

**Skills.** Use **Global Skills** or **Project skills…** to open the relevant scope. Create or import skills in the **Main Repository**, install them for Codex or Claude Code by copy or symbolic link, and review diagnostics and backups.

**Profiles and plugins.** Personal and Work keep separate repositories, recent folders, and plugin settings. Use **Plugins** to register a trusted local package such as the [project tags example](plugins/project-tags/README.md).

## Release history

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

## Build from source

Install Rust, Node.js with npm, and the Xcode command-line tools. In a checkout of this repository, run:

```sh
npm --prefix desktop ci
npm --prefix desktop run bundle
open "desktop/src-tauri/target/debug/bundle/macos/Sponzey Burim.app"
```

To run the terminal dashboard from source:

```sh
cargo run --locked
cargo run --locked -- workspace /path/to/project
```

### Language

Open **Language** from the app menu and choose **System Default**, **한국어**, or **English**. The choice applies immediately and is saved for your macOS user across the Personal and Work profiles. The terminal dashboard reads the same setting, including while it is open. With System Default, Burim displays Korean when Korean is your preferred system language and English otherwise. Shell input, paths, file contents, and agent messages keep their original text.

## License

Burim is licensed under the [Apache License 2.0](LICENSE). Third-party license texts for redistributed dependencies are included with the packaged app.
