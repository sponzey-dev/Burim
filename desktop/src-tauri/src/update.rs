use crate::i18n::{Message, Text};
use serde::{Deserialize, Serialize};
use std::process::Command;
use tauri::AppHandle;

pub(super) const MENU_ID: &str = "check-for-updates";
const RELEASE_API: &str = "https://api.github.com/repos/sponzey-dev/Burim/releases/latest";
const RELEASE_PAGES: &str = "https://github.com/sponzey-dev/Burim/releases/tag/";

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Update {
    Current,
    NoRelease,
    NoDownload,
    Available {
        tag: String,
        version: String,
        notes: String,
        url: String,
    },
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
}

fn parse_version(value: &str) -> Option<[u64; 3]> {
    fn component(value: &str) -> Option<u64> {
        if value.is_empty()
            || (value.len() > 1 && value.starts_with('0'))
            || !value.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        value.parse().ok()
    }

    let mut parts = value.split('.');
    let version = [
        component(parts.next()?)?,
        component(parts.next()?)?,
        component(parts.next()?)?,
    ];
    parts.next().is_none().then_some(version)
}

fn release_version(tag: &str) -> Option<&str> {
    // The first published Burim release predates the current vMAJOR.MINOR.PATCH rule.
    let version = if tag == "v.0.0.1" {
        "0.0.1"
    } else {
        tag.strip_prefix('v')?
    };
    parse_version(version).map(|_| version)
}

fn release_notes(body: &str) -> &str {
    let body = body.trim();
    if let Some(marker) = body.strip_prefix("<!-- burim-release:")
        && let Some((_, notes)) = marker.split_once("-->")
    {
        return notes.trim();
    }
    body
}

fn evaluate(current: &str, status: u16, body: &[u8]) -> Result<Update, ()> {
    match status {
        404 => return Ok(Update::NoRelease),
        200 => {}
        _ => return Err(()),
    }
    let release: Release = serde_json::from_slice(body).map_err(|_| ())?;
    if release.draft || release.prerelease {
        return Ok(Update::NoRelease);
    }
    let version = release_version(&release.tag_name).ok_or(())?;
    if parse_version(version).ok_or(())? <= parse_version(current).ok_or(())? {
        return Ok(Update::Current);
    }
    let dmg = format!("Burim_{version}_macos_arm64.dmg");
    if ![dmg.as_str(), "SHA256SUMS"].iter().all(|name| {
        release
            .assets
            .iter()
            .any(|asset| asset.state == "uploaded" && asset.name == *name)
    }) {
        return Ok(Update::NoDownload);
    }
    Ok(Update::Available {
        url: format!("{RELEASE_PAGES}{}", release.tag_name),
        version: version.to_owned(),
        tag: release.tag_name,
        notes: release_notes(release.body.as_deref().unwrap_or_default()).to_owned(),
    })
}

fn fetch_latest(version: &str) -> Result<Update, ()> {
    let result = Command::new("/usr/bin/curl")
        .args([
            "--disable",
            "--silent",
            "--proto",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            "12",
            "--max-filesize",
            "1048576",
            "--user-agent",
            "Sponzey-Burim",
            "--header",
            "Accept: application/vnd.github+json",
            "--write-out",
            "\n%{http_code}",
            RELEASE_API,
        ])
        .output()
        .map_err(|_| ())?;
    if !result.status.success() {
        return Err(());
    }
    let mut output = result.stdout.rsplitn(2, |byte| *byte == b'\n');
    let status = output.next().ok_or(())?;
    let body = output.next().ok_or(())?;
    let status = std::str::from_utf8(status)
        .map_err(|_| ())?
        .parse()
        .map_err(|_| ())?;
    evaluate(version, status, body)
}

#[tauri::command]
pub(super) async fn update_check(app: AppHandle) -> Result<Update, Text> {
    let version = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || fetch_latest(&version))
        .await
        .map_err(|_| Message::new("update.check_failed"))?
        .map_err(|_| Message::new("update.check_failed").into())
}

#[tauri::command]
pub(super) async fn update_open_release(tag: String) -> Result<(), Text> {
    release_version(&tag).ok_or_else(|| Message::new("about.open_failed"))?;
    crate::about::open_in_browser(format!("{RELEASE_PAGES}{tag}")).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn release(tag: &str, dmg: &str) -> Value {
        json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "body": "<!-- burim-release:test -->\n\n- Faster startup",
            "assets": [
                { "name": dmg, "state": "uploaded" },
                { "name": "SHA256SUMS", "state": "uploaded" }
            ],
        })
    }

    fn check(current: &str, body: Value) -> Result<Update, ()> {
        evaluate(current, 200, body.to_string().as_bytes())
    }

    #[test]
    fn compares_numeric_versions_and_binds_the_page_and_notes_to_the_same_release() {
        let body = release("v0.0.10", "Burim_0.0.10_macos_arm64.dmg");
        assert_eq!(
            check("0.0.9", body.clone()),
            Ok(Update::Available {
                tag: "v0.0.10".into(),
                version: "0.0.10".into(),
                notes: "- Faster startup".into(),
                url: "https://github.com/sponzey-dev/Burim/releases/tag/v0.0.10".into(),
            })
        );
        assert_eq!(check("0.0.10", body.clone()), Ok(Update::Current));
        assert_eq!(check("0.1.0", body), Ok(Update::Current));
    }

    #[test]
    fn excludes_drafts_prereleases_and_incomplete_or_incompatible_downloads() {
        let tag = "v0.0.10";
        let dmg = "Burim_0.0.10_macos_arm64.dmg";
        for flag in ["draft", "prerelease"] {
            let mut body = release(tag, dmg);
            body[flag] = json!(true);
            assert_eq!(check("0.0.9", body), Ok(Update::NoRelease));
        }
        let mut body = release(tag, "Burim_0.0.10_macos_x64.dmg");
        assert_eq!(check("0.0.9", body.clone()), Ok(Update::NoDownload));
        body["assets"][0]["name"] = json!(dmg);
        body["assets"][0]["state"] = json!("new");
        assert_eq!(check("0.0.9", body.clone()), Ok(Update::NoDownload));
        body["assets"][0]["state"] = json!("uploaded");
        body["assets"].as_array_mut().unwrap().pop();
        assert_eq!(check("0.0.9", body), Ok(Update::NoDownload));
    }

    #[test]
    fn distinguishes_a_missing_release_from_request_or_metadata_errors() {
        assert_eq!(evaluate("0.0.9", 404, b""), Ok(Update::NoRelease));
        for status in [301, 403, 429, 500] {
            assert_eq!(evaluate("0.0.9", status, b""), Err(()));
        }
        assert_eq!(evaluate("0.0.9", 200, b"{"), Err(()));
        assert_eq!(
            check(
                "0.0.9",
                release("v0.0.10/../../other", "Burim_0.0.10_macos_arm64.dmg")
            ),
            Err(())
        );
    }

    #[test]
    fn preserves_a_valid_download_when_notes_are_missing() {
        let mut body = release("v0.0.10", "Burim_0.0.10_macos_arm64.dmg");
        body["body"] = Value::Null;
        assert!(
            matches!(check("0.0.9", body), Ok(Update::Available { notes, .. }) if notes.is_empty())
        );
    }
}
