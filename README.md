# Sponzey Burim

[English](README.md) · [한국어](README.ko.md)

Sponzey Burim is a macOS workspace for developers who use AI coding agents across several projects. Switch projects in one window and return to each folder’s terminals, Codex sessions, and files. Sponzey Burim is built with Rust and Tauri.

## Install on macOS

**Apple Silicon (M-series), macOS 15 or later.** Download `Burim_0.4.2_macos_arm64.dmg` and `SHA256SUMS` from the [v0.4.2 release](https://github.com/sponzey-dev/Burim/releases/tag/v0.4.2).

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

**Needs attention.** In workspace search, choose **Needs attention** to see requests for input followed by unread completions, including those in collapsed workspaces. This view lists the oldest requests first and shows how long each has waited since Burim detected it. Search by workspace name, path, conversation name, or agent. Click a row or use the arrow keys and Enter to open that terminal.

**Agent limits.** The right side of the title bar shows how much of each service limit remains by default. Click the summary or the gauge icon in narrow windows. Under **Show**, choose **Remaining** or **Used**. Burim remembers your choice across projects and restarts. The popover lists each period, reset time, and last check. A dash means the value is unavailable. While Codex runs in Burim, limits refresh every five minutes and when you return to Burim at least a minute after the last check. After a temporary connection failure, Burim retries once after 30 seconds, then resumes five-minute checks. The popover labels previous values with the time of the last successful check. Burim preserves an existing Claude Code status line. In supported sessions without one, limits may appear after the first response.

**Check agent status.** Click the arrow beside a workspace to collapse its agents. The clock shows how many are working, the speech bubble shows how many need input, and the checkmark shows unread completions. Click a count to open a single match or choose from several. Viewing a completed tab clears only its own marker. Opening a request never sends a reply or an approval.

Beside **Workspaces**, click the funnel for **Needs input only** or the checkmark for **Unread completions only**. Both filters reveal matching agents in collapsed groups. Click the active filter again to restore the previous view. After a normal quit, restored workspaces keep their search pins and collapsed state.

If both versions changed, press **⌘S** and use **Previous change** and **Next change** to review the edits. The preview combines changes on separate lines. For each overlap, choose **Use my edits**, **Use disk**, or **Edit manually**, then **Save merged file**. If the file changes again, expand the previous result to copy any edits you want to keep. If a restored draft has no verified original or the comparison exceeds the merge limit, review and choose between the two full versions.

**Recover unsaved changes** · After an unexpected quit, expand the file path under **Recover unsaved changes**. Choose **Recover** to continue editing at the saved cursor position, or **Discard** to remove the copy. If the file moved or another draft is open, you can copy the text from the recovery panel. The original file changes only when you save.

Burim temporarily stores unsaved text and selections in a folder restricted to your Mac user account. These copies can include sensitive files such as `.env`. Changes made since the last successful copy may be missing. Saving or discarding an edit clears its copy. On a normal quit you can still choose which drafts to keep.

**Refresh a document.** Click the refresh icon in a file’s toolbar to check just that tab. Local pictures in a Markdown preview update even if the text stays the same. Return to a hidden workspace to see changes made while it was out of view. A replaced PDF keeps your page and zoom. If the new document is shorter, Burim shows its last available page. Refreshing preserves unsaved edits.

**Copy and cut prompt text.** Press **⌘C** to copy a terminal selection. In the Codex prompt, drag to select text or use **⌘A** to select the entire draft, then press **⌘X** to cut. If you switch tabs or change the selection while copying, Burim leaves the draft intact. Burim skips drafts that scroll beyond the visible input area. Cut is unavailable for collapsed pastes, image attachments, unfinished input compositions and terminal output. **Ctrl+C** and **Ctrl+X** still go to the CLI.

**Terminal edit menu.** Right-click the terminal to see available commands and shortcuts. Selected output can only be copied. Use ↑ and ↓ to choose a command, Enter to run it, or Esc to return to the input. The menu blocks multiline pastes when the terminal would interpret a line break as Enter.

**Open terminal links.** Click a link or a path such as `src/app.py:12:3` in agent output to open the file at that line and column. Relative paths start at the workspace root in the terminal and at the document’s folder in Markdown previews. For spaces or parentheses, try `[guide](<docs/my guide (v2).md>)` in terminal output, or quote the path. Burim accepts `file:` links with no host, `localhost` or this Mac’s exact hostname. It blocks other file hosts. In the terminal, workspace text and Markdown files open in Burim. Disk images (DMG), images, PDFs, and other documents open in the default macOS app. If no app is associated or macOS rejects the request, Burim selects the item in Finder. Folders, apps, executables, and installer packages are only revealed in Finder. The file tree and Markdown preview still use Burim’s built-in viewers. HTTP and HTTPS links open in your default browser. Links containing a username or password are blocked. For absolute paths and `~/` files outside the workspace, confirm the full path to reveal the file in Finder. If a link cannot open, the warning closes automatically five seconds after the last failure. Select **×** to dismiss it sooner.

### Split workspaces and tabs

- **Reorder workspaces.** Drag a workspace name up or down to the insertion line in the list. Its agents move with it. The split layout and input focus stay in place. Burim restores the order after a normal quit. Press Esc to cancel.
- **Show projects side by side.** Drag an open project that is off screen from the sidebar to an edge of the project you want to split. The highlighted half shows where it will appear. Drop in the center or press Esc to cancel. Restore a maximized workspace first. Alternatively, in the **⋯** menu of the project currently out of view, choose **Open workspace to the right** or another direction. Clicking a project already on screen focuses its pane. Clicking a hidden project replaces only the focused pane.
- **Reorder tabs.** Drag a tab label left or right along its row and release at the mint line. Hold near either end to scroll. Pinned tabs move within the leading group and other tabs move behind them. Press Esc to cancel.
- **Split within a project.** Choose a direction from **◫** in the tab bar or drag a tab to a pane edge. Splitting a lone tab creates an empty pane. Drag tabs between groups in the same project or choose **◫ → Merge this group**.
- **Maximize and restore.** Double-click a tab label or choose **◫ → Maximize this pane** to fill just its workspace. Double-click again or use **❐** to return. Use **⛶** in the split header to maximize a whole workspace. You can restore the two levels independently.
- **Move between panes.** Hold **⌘⌥** and press an arrow key to focus a neighboring pane. The file tree follows you across projects. Navigation skips panes hidden by a maximized view.
- **Distribute evenly.** Use **⊞** in the split header for workspaces or **◫ → Distribute panes evenly** within one workspace. Restore the relevant level before distributing it. After a normal quit, Burim keeps the adjusted layout and clears temporary maximization.
- **Resize and return.** Drag a divider or focus it and use the arrow keys. Scroll inside a split if the window gets too small. The **×** in the split header hides the workspace and keeps its tasks running. The sidebar **×** closes the workspace. After a normal quit, Burim restores both layouts and their selections.
- **Layout presets.** Right-click the project name or choose **⋯ → Layout presets → Save current layout…** to name your splits and tab order. Select a name to rearrange the open tabs in that project. Closed tabs stay closed, and new tabs and unsaved edits are kept. Plain shells and comparison tabs match only while the original tabs stay open. After restarting, Burim matches files and verified conversations. Saving under an existing name asks for confirmation. The × beside a name deletes only that preset.

### Manage tabs

- Right-click a terminal, agent or file tab and choose **Pin tab** to keep it at the front of its pane. Choose **Unpin tab** to release it. Restored tabs keep their pins after a normal quit. You can still close a pinned tab with ×. A terminal tab closes when its main shell exits.
- Right-click the tab to keep and choose **Close other saved files in this pane**. This closes other saved files and read-only viewers in that pane. Pinned tabs, unsaved edits, files being saved, terminals, agents and comparisons stay open.
- Press **⌘⇧T** or choose **◫ → Reopen closed file** to open the last file closed in this project. Repeat to work back through earlier files. Burim reuses an existing tab with its edits or reads the latest file on disk. Discarded drafts stay discarded. Closing the project clears this history.

### Open files and search

Press **⌘P** to open a file in the selected project by its name or relative path. The file tree and **⌘P** open text, Markdown, supported images and PDFs in Burim. Other documents, including DMG files, open in the default macOS app. If no app is associated or the open request fails, Burim selects the file in Finder. Executables and installer packages are only shown in Finder.

Use the search icon in the **Workspace files** heading or **⋯** menu to search saved text and jump to a matching line. Use **⌘F** in an editor tab to find and replace text in the current file, including unsaved edits. In a terminal or agent tab, **⌘F** searches the current screen and scrollback. Move with **Enter** or **Shift+Enter**, then press **Esc** to return to the terminal.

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

**Code completion and definitions.** Burim uses a locally installed Pyright server for Python and `typescript-language-server` with TypeScript for JavaScript and TypeScript. Each workspace connects on the first edit or when you **⌘-click** a symbol or press **F12** to find its definition. Use **←** to return.

Choose a suggestion with **↑** or **↓** and press **Enter**, or click it. **Esc** dismisses suggestions and **⌘Z** undoes the completion. Hover over an underline to read the error or warning. If a server is unavailable, you can keep editing and saving. Click its status above the editor for installation help or to retry.

**Navigate files.** Opening a file reveals its path in the tree. Click an ancestor above the editor to locate that folder. Use ← and → to revisit edit positions in the same project. Drag a file into the middle of a pane to open it there, or onto an edge to split the pane. An existing tab moves with its draft. Use **Collapse all folders** to fold the tree.

**Switch between viewer and source.** Right-click Markdown, HTML, SVG, CSV or JSON in Workspace Files and choose **Open in Viewer** or **Open in Text Editor**. Switching reuses the same tab and preserves unsaved changes.

**HTML.** Files ending in `.html` or `.htm` open in page view. Use **Source** to edit and **Page view** to preview unsaved changes. The built-in view displays project stylesheets and local images while blocking scripts and remote resources. For pages that need JavaScript or external resources, save a trusted file and choose **Open in browser**.

**Preview documents.** Read-only tabs support PNG, JPEG, GIF and WebP up to 8 MiB and unencrypted PDF up to 32 MiB. Zoom, return to 100%, fit to the pane or turn PDF pages. Use **Preview** in SVG, CSV and JSON editors to view unsaved changes. SVG previews block scripts and external references.

**Review work.** When Burim sees a task start and finish normally in an embedded Codex terminal, the agent row shows an **overlapping documents icon and a changed file count**. Click it or focus it and press Enter to review changes during that task. `…` means preparing, `*` marks partial results, and `!` indicates a failed comparison. Opening the comparison or a file leaves the reply unread. After reading the reply in the terminal, you can still reopen the result until the next task starts or the record expires.

For unread replies, open **Workspaces → Search → Needs attention**. Choose the review icon on the right to inspect that task’s changes, or select the conversation name to read the reply in the terminal.

Select a file in a work comparison to see which conversations made verified edits during that interval, along with their agents and terminal numbers. **Shared** means at least two conversations edited the file. **Unverified** means Burim could not confirm a conversation for the edit. These labels apply to the file as a whole. Other edits may be present.

Click **View current Git changes** beside the path to open the Git tab. If the file has both staged and unstaged changes, choose which to inspect. The work comparison tab keeps the original diff.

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

Burim also recognizes a collapsed Codex question when the question count and `⇧← to answer` appear together. Elapsed time alone does not trigger another alert. When the control disappears, Burim clears requests detected only from the screen.

Exiting a terminal’s main shell closes its tab. Exiting an agent or a nested shell returns you to the main shell in the same tab.

A project’s **⋯** menu can continue its last recorded Codex or Claude Code conversation from the project root or a subfolder, in its original working directory. If it’s already running in Burim, the menu selects that terminal. Choose **New Codex conversation** or **New Claude Code conversation** to start in a separate tab.

When you open a project, **⋯ → Recent conversations** also shows conversations found in the current local Codex profile. **Local history** identifies a conversation with a matching file. **Record only · Try resuming** means Burim found metadata only. Select it to try opening it. Codex may require the original file.

When you continue a Codex conversation, Burim prefers its last confirmed link. If there is no saved link and a complete search finds just one conversation with its original file, Burim resumes it. Otherwise, choose from the list. Searching, cancelling or a failed resume leaves the previous link intact. Use **Find missing conversations** to recheck Codex and Claude Code. Other profiles and unsupported formats may be unavailable.

Choose **⋯ → Recent conversations** to reopen a specific conversation Burim recorded for that project. The list starts with the last saved conversation for each agent and adds conversations as Burim confirms them. Enter a name directly in the list and click **Save**. Codex conversations share the name shown by `codex resume` when both use the same local Codex profile. Codex requires a name when renaming. For Claude Code, clear the field and click **Save** to remove the name in Burim. **Close** discards unsaved edits. Search by conversation or agent name, or pin a conversation to keep it at the top.

Press **⌘⇧P** to search saved conversations and local Codex conversations from the current profile across all open projects, including workspaces off screen. Enter a conversation name, agent, project name, path, or part of the last eight characters of the ID. Check the path to tell projects with the same name apart. Selecting an open conversation returns to its tab. For **Record only · Try resuming**, click the row or select it with the arrow keys and press Enter. If Codex cannot resume without the original file, your previous connection stays intact.

After a Codex or Claude Code update, Burim resumes directly when it can verify the same launcher, publisher signature, product, profile, project and conversation source. If the installation is uncertain, review the executable path with **Resume conversation** in the same Codex tab or at the Claude Code confirmation prompt. Older Claude Code records without installation details also require confirmation. Cancelling keeps the saved link.

Run `codex` or `claude` without arguments in Burim’s built-in zsh to continue the last conversation Burim recorded for that directory. If the same agent is already running in the project, the new launch starts a separate conversation. Use `command codex` or `command claude` to explicitly start fresh.

Burim checks both `.jsonl` and compressed `.jsonl.zst` Codex conversations. After a verified update from the same installation path, Burim resumes directly when the profile, folder, and conversation match. If the transcript cannot be verified, Burim keeps the saved link.

**Skills.** Use **Global Skills** or **Project skills…** to open the relevant scope. Create or import skills in the **Main Repository**, install them for Codex or Claude Code by copy or symbolic link, and review diagnostics and backups.

**Profiles and plugins.** Personal and Work keep separate repositories, recent folders, and plugin settings. Use **Plugins** to register a trusted local package such as the [project tags example](plugins/project-tags/README.md).

## Release history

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

### Earlier releases

- **v0.2.x** grouped agents under their workspaces, added workspace search and pinning, and brought pending requests and unread answers into one list.
- **v0.1.x** added split workspaces and tabs, conversation search and resume, syntax highlighting, Git comparisons and recovery of unsaved edits.

[Full release history from the first version](HISTORY.md#english)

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
