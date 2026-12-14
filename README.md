# Sponzey Burim

[English](README.md) · [한국어](README.ko.md)

Sponzey Burim is a macOS workspace for developers who use AI coding agents across several projects. Switch projects in one window and return to each folder’s terminals, Codex sessions, and files. Sponzey Burim is built with Rust and Tauri.

## Install on macOS

**Apple Silicon (M-series).** Download `Burim_0.0.3_macos_arm64.dmg` and `SHA256SUMS` from the [v0.0.3 release](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.3). Use a Mac with current macOS and WebKit updates. See the release notes for the macOS versions tested.

This release uses an ad hoc signature and has no Apple notarization or verified Developer ID. macOS may block the first launch. Managed Macs can prohibit an exception.

1. Save both files in the same folder. Open Terminal in that folder and run `shasum -a 256 -c SHA256SUMS`. Continue only if the DMG reports `OK` and you trust the source. The checksum verifies the downloaded bytes.
2. Open the DMG, drag the app to **Applications**, and open it from Finder.
3. If macOS blocks the app because the developer or notarization could not be verified, an app-specific **Open Anyway** option may appear in **System Settings → Privacy & Security** after the first attempt. Use it only if you trust the source and have verified the download. Stop if macOS reports damage or malware, the checksum fails, or your organization blocks the app. [Apple’s safe opening guide](https://support.apple.com/en-us/102445)
4. Press **⌘O**, select a project folder, and run `pwd` in the first terminal. Use **+** in the top row to open another shell in the same project.

## Workspaces, terminals, and files

1. Press **⌘O** to open a folder and start its first terminal. Select projects under **Workspaces** on the left. The top row shows only the selected project’s open items. Use the top-row **+** to add a terminal, or open a project’s right-click or **⋯** menu and choose **New terminal**. Switch shells using their numbered tabs.
2. Expand folders under **Workspace files** and select files to open them. Press **⌘S** to save the active file. A dot marks unsaved edits. Switching projects preserves tabs and drafts.
3. Select an entry under **Agents** to return to its terminal. Burim uses the current Codex or Claude Code screen to distinguish working, input needed, and idle. Unrecognized screens show **Unknown**. Answer questions and approvals for **Start Codex** sessions in their conversation tabs. Continue external CLI sessions in their original terminals.
4. Right-click a project or choose **⋯ → Project skills…**. The separate window stays with that project. Use × to close a single item or **⋯ → Close workspace** to close the project.

**Profiles and plugins.** Personal and Work keep separate repositories, recent folders, and plugin settings. Use **Plugins** to register a trusted local package such as the [project tags example](plugins/project-tags/README.md).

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
