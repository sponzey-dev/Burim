use crate::i18n::{Message, Text};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub(super) const LABEL: &str = "about";
pub(super) const MENU_ID: &str = "about-burim";

pub(super) fn show(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(LABEL) {
        window.unminimize()?;
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title(app.package_info().name.clone())
        .inner_size(390., 270.)
        .min_inner_size(320., 240.)
        .maximizable(false)
        .center()
        .build()?;
    Ok(())
}

#[derive(Serialize)]
pub(super) struct Info {
    name: String,
    version: String,
}

#[tauri::command]
pub(super) fn about_info(app: AppHandle) -> Info {
    let package = app.package_info();
    Info {
        name: package.name.clone(),
        version: package.version.to_string(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Link {
    Website,
    Github,
}

#[tauri::command]
pub(super) async fn about_open_link(link: Link) -> Result<(), Text> {
    let url = match link {
        Link::Website => "https://sponzey.com",
        Link::Github => "https://github.com/sponzey-dev/Burim",
    };
    open_in_browser(url.to_owned()).await
}

pub(super) async fn open_in_browser(url: String) -> Result<(), Text> {
    let status = tauri::async_runtime::spawn_blocking(move || {
        std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
    })
    .await
    .map_err(|_| Message::new("about.open_failed"))?
    .map_err(|_| Message::new("about.open_failed"))?;
    if status.success() {
        Ok(())
    } else {
        Err(Message::new("about.open_failed").into())
    }
}
