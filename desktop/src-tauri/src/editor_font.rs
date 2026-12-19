use crate::i18n::{Message, Text};
use crate::message;
use crate::skills::Repository;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
pub(super) const MENU_ID: &str = "editor-settings";

const DEFAULT_FAMILY: &str = "Menlo, Monaco, 'Courier New', monospace";
const DEFAULT_SIZE: f64 = 12.0;
const MIN_SIZE: f64 = 6.0;
const MAX_SIZE: f64 = 100.0;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EditorFont {
    font_family: String,
    font_size: f64,
}

impl Default for EditorFont {
    fn default() -> Self {
        Self {
            font_family: DEFAULT_FAMILY.into(),
            font_size: DEFAULT_SIZE,
        }
    }
}

fn location() -> Result<PathBuf, Text> {
    Ok(Repository::skills_home()?.join("Library/Application Support/Burim/editor-font.json"))
}

fn read(path: &Path) -> EditorFont {
    let value: Value = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let font_family = value["fontFamily"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(DEFAULT_FAMILY)
        .into();
    let font_size = match value["fontSize"].as_f64() {
        Some(size) if size.is_finite() && size != 0.0 => size.clamp(MIN_SIZE, MAX_SIZE),
        _ => DEFAULT_SIZE,
    };
    EditorFont {
        font_family,
        font_size,
    }
}

fn write(path: &Path, settings: &EditorFont) -> io::Result<()> {
    let directory = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(directory)?;
    let mut next = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(&mut next, settings)?;
    next.flush()?;
    next.as_file().sync_all()?;
    next.persist(path)?;
    Ok(())
}

#[tauri::command]
pub(super) fn load_editor_font() -> EditorFont {
    location().map(|path| read(&path)).unwrap_or_default()
}

#[tauri::command]
pub(super) fn save_editor_font(settings: EditorFont) -> Result<(), Text> {
    if settings.font_family.trim().is_empty() {
        return Err(Message::new("editor.font_family_invalid").into());
    }
    if !(MIN_SIZE..=MAX_SIZE).contains(&settings.font_size) {
        return Err(Message::new("editor.font_size_invalid").into());
    }
    write(&location()?, &settings).map_err(|error| {
        Message::new("editor.font_save_failed")
            .with_text("detail", message(error))
            .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_defaults_and_recovers_individual_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("editor-font.json");
        assert_eq!(read(&path), EditorFont::default());

        std::fs::write(&path, r#"{"fontFamily":false,"fontSize":13.5}"#).unwrap();
        assert_eq!(
            read(&path),
            EditorFont {
                font_size: 13.5,
                ..EditorFont::default()
            }
        );
        for (input, expected) in [(0, 12.0), (5, 6.0), (101, 100.0)] {
            std::fs::write(
                &path,
                format!(r#"{{"fontFamily":"Courier New","fontSize":{input}}}"#),
            )
            .unwrap();
            assert_eq!(read(&path).font_size, expected);
            assert_eq!(read(&path).font_family, "Courier New");
        }
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(read(&path), EditorFont::default());
    }

    #[test]
    fn saves_settings_and_cleans_up_a_failed_replace() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("editor-font.json");
        let settings = EditorFont {
            font_family: "'Courier New', Menlo".into(),
            font_size: 16.5,
        };
        write(&path, &settings).unwrap();
        assert_eq!(read(&path), settings);
        let blocked = temp.path().join("directory");
        std::fs::create_dir(&blocked).unwrap();
        assert!(write(&blocked, &EditorFont::default()).is_err());
        assert!(blocked.is_dir());
        assert_eq!(read(&path), settings);
        assert_eq!(temp.path().read_dir().unwrap().count(), 2);
    }
}
