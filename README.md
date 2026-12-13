# Burim

[English](README.md) · [한국어](README.ko.md)

Burim is a macOS workspace for developers who use AI coding agents across several projects. Open folders as tabs and switch between their terminals, Codex sessions, and files in one window. Burim is built with Rust and Tauri.

## Install on macOS

**Apple Silicon (M-series).** Download `Burim_0.0.2_macos_arm64.dmg` and `SHA256SUMS` from the [v0.0.2 release](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.2). Use a Mac with current macOS and WebKit updates. See the release notes for the macOS versions tested.

This release uses an ad hoc signature and has no Apple notarization or verified Developer ID. macOS may block the first launch. Managed Macs can prohibit an exception.

1. Save both files in the same folder. Open Terminal in that folder and run `shasum -a 256 -c SHA256SUMS`. Continue only if the DMG reports `OK` and you trust the source. The checksum verifies the downloaded bytes.
2. Open the DMG, drag **Burim** to **Applications**, and open Burim from Finder.
3. If macOS blocks the app because the developer or notarization could not be verified, an app-specific **Open Anyway** option may appear in **System Settings → Privacy & Security** after the first attempt. Use it only if you trust the source and have verified the download. Stop if macOS reports damage or malware, the checksum fails, or your organization blocks the app. [Apple’s safe opening guide](https://support.apple.com/en-us/102445)
4. Press **⌘O**, select a project folder, and run `pwd` in **Terminal**. Open another folder to work in a second tab.

## What you can do

| Feature | How to use it |
| --- | --- |
| Workspaces and terminal | Open folders as tabs. Each workspace keeps its shell when you switch tabs. Open **Recent folders** from the sidebar to return to a project. The terminal supports Korean, Japanese, and Chinese input. |
| Codex requests | Install and sign in to Codex CLI separately, then use **Codex → Start Codex**. Open a question or approval from **Codex requests** to respond in its workspace. |
| External CLI monitoring | Open **External CLIs** in **Terminal** to see Codex and Claude Code processes detected in the workspace. Continue those conversations in their original terminals. |
| File editor | Use **Editor** to open and save a text file from the selected workspace. Burim keeps unsaved edits when you switch tabs and gives you a choice when the file changes on disk. |
| Skills | Choose **Global Skills** or a workspace’s **Skills**. Use a local **Main Repository** to create or import skills, then install them for Codex or Claude Code by copy or symbolic link. Review changes, run diagnostics, and compare or restore backups. |
| Profiles and plugins | **Personal** and **Work** keep their repository, recent folders, and plugin activation settings on this Mac. **Plugins** can register a trusted local package such as the [project tags example](plugins/project-tags/README.md). |

## Build from source

Install Rust, Node.js with npm, and the Xcode command-line tools. In a checkout of this repository, run:

```sh
npm --prefix desktop ci
npm --prefix desktop run bundle
open desktop/src-tauri/target/debug/bundle/macos/Burim.app
```

To run the terminal dashboard from source:

```sh
cargo run --locked
cargo run --locked -- workspace /path/to/project
```

### Language

Open **Burim → Language** in the macOS app and choose **System Default**, **한국어**, or **English**. The choice applies immediately and is saved for your macOS user across the Personal and Work profiles. The terminal dashboard reads the same setting, including while it is open. With System Default, Burim displays Korean when Korean is your preferred system language and English otherwise. Shell input, paths, file contents, and agent messages keep their original text.

## License

Burim is licensed under the [Apache License 2.0](LICENSE). Third-party license texts for redistributed dependencies are included with the packaged app.
