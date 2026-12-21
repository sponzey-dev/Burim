use crate::i18n::{self, Locale, Message, Mode};
use crate::skills::Repository;
use serde::Serialize;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, State, Wry};

const MODES: [(&str, Mode); 3] = [
    ("language-system", Mode::System),
    ("language-ko", Mode::Ko),
    ("language-en", Mode::En),
];
pub(super) const UNDO_ID: &str = "undo-input";
pub(super) const REDO_ID: &str = "redo-input";
pub(super) const SELECT_ALL_ID: &str = "select-all-input";
pub(super) const CONVERSATION_QUICK_OPEN_ID: &str = "quick-open-conversation";

#[derive(Clone, Copy, Serialize)]
pub(super) struct Selection {
    mode: Mode,
    locale: Locale,
}

pub(super) struct Language {
    path: Option<PathBuf>,
    current: Mutex<Selection>,
    menu: OnceLock<LanguageMenu>,
}

struct LanguageMenu {
    submenu: Submenu<Wry>,
    options: [CheckMenuItem<Wry>; 3],
    about: MenuItem<Wry>,
    editor_settings: MenuItem<Wry>,
    check_for_updates: MenuItem<Wry>,
    notifications: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    undo: MenuItem<Wry>,
    redo: MenuItem<Wry>,
    select_all: MenuItem<Wry>,
    quick_open: MenuItem<Wry>,
    conversation_quick_open: MenuItem<Wry>,
    app_name: String,
}

impl Language {
    pub(super) fn load() -> Self {
        let path = Repository::skills_home()
            .ok()
            .map(|home| i18n::settings_path(&home));
        let mode = path
            .as_deref()
            .and_then(|file| i18n::read_mode(file).ok())
            .unwrap_or_default();
        Self {
            path,
            current: Mutex::new(Selection {
                mode,
                locale: mode.locale(),
            }),
            menu: OnceLock::new(),
        }
    }

    pub(super) fn locale(&self) -> Locale {
        self.selection().locale
    }

    fn selection(&self) -> Selection {
        *self
            .current
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn save(&self, mode: Mode) -> io::Result<Selection> {
        let path = self.path.as_deref().ok_or(io::ErrorKind::NotFound)?;
        let mut current = self
            .current
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        i18n::save_mode(path, mode)?;
        *current = Selection {
            mode,
            locale: mode.locale(),
        };
        Ok(*current)
    }
}

#[tauri::command]
pub(super) fn current_language(language: State<'_, Language>) -> Selection {
    language.selection()
}

fn option_label(locale: Locale, mode: Mode) -> &'static str {
    match mode {
        Mode::System => locale.text("language.system"),
        Mode::Ko => "한국어",
        Mode::En => "English",
    }
}

impl LanguageMenu {
    fn update(&self, state: Selection) -> tauri::Result<()> {
        self.submenu.set_text(state.locale.text("language.menu"))?;
        for (option, (_, mode)) in self.options.iter().zip(MODES) {
            option.set_text(option_label(state.locale, mode))?;
            option.set_checked(state.mode == mode)?;
        }
        self.quit.set_text(state.locale.text("app.quit"))?;
        self.undo.set_text(state.locale.text("ui.undo"))?;
        self.redo.set_text(state.locale.text("ui.redo"))?;
        self.select_all.set_text(state.locale.text("ui.select_all"))?;
        self.quick_open.set_text(state.locale.text("quick_open.title"))?;
        self.conversation_quick_open
            .set_text(state.locale.text("conversation_quick_open.title"))?;
        self.notifications.set_text(state.locale.text("notifications.settings"))?;
        self.editor_settings.set_text(state.locale.text("editor.settings_menu"))?;
        self.check_for_updates.set_text(state.locale.text("update.menu"))?;
        self.about.set_text(
            state
                .locale
                .format("about.title", &[("name", &self.app_name)]),
        )?;
        Ok(())
    }
}

pub(super) fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let language = app.state::<Language>();
    let state = language.selection();
    let menu = Menu::default(app)?;
    let items = menu.items()?;
    let application = items[0].as_submenu_unchecked();
    let file = items[1].as_submenu_unchecked();
    let quick_open = MenuItem::with_id(
        app,
        crate::editor_quick_open::MENU_ID,
        state.locale.text("quick_open.title"),
        true,
        Some("Cmd+P"),
    )?;
    file.insert(&quick_open, 0)?;
    let conversation_quick_open = MenuItem::with_id(
        app,
        CONVERSATION_QUICK_OPEN_ID,
        state.locale.text("conversation_quick_open.title"),
        true,
        Some("Cmd+Shift+P"),
    )?;
    file.insert(&conversation_quick_open, 1)?;
    // The default macOS Edit command sends selectAll: to WebKit's whole page.
    let edit = items[2].as_submenu_unchecked();
    // WebKit's undo manager doesn't see transactions made by CodeMirror.
    let undo = MenuItem::with_id(
        app,
        UNDO_ID,
        state.locale.text("ui.undo"),
        true,
        Some("Cmd+Z"),
    )?;
    let redo = MenuItem::with_id(
        app,
        REDO_ID,
        state.locale.text("ui.redo"),
        true,
        Some("Cmd+Shift+Z"),
    )?;
    edit.remove_at(1)?;
    edit.remove_at(0)?;
    edit.insert(&undo, 0)?;
    edit.insert(&redo, 1)?;
    let select_all = MenuItem::with_id(
        app,
        SELECT_ALL_ID,
        state.locale.text("ui.select_all"),
        true,
        Some("Cmd+A"),
    )?;
    edit.remove_at(edit.items()?.len() - 1)?;
    edit.append(&select_all)?;
    let app_name = app.package_info().name.clone();
    let about = MenuItem::with_id(
        app,
        crate::about::MENU_ID,
        state.locale.format("about.title", &[("name", &app_name)]),
        true,
        None::<&str>,
    )?;
    application.remove_at(0)?;
    application.insert(&about, 0)?;
    let editor_settings = MenuItem::with_id(
        app,
        crate::editor_font::MENU_ID,
        state.locale.text("editor.settings_menu"),
        true,
        Some("Cmd+Comma"),
    )?;
    application.insert(&editor_settings, 1)?;
    let check_for_updates = MenuItem::with_id(
        app,
        crate::update::MENU_ID,
        state.locale.text("update.menu"),
        true,
        None::<&str>,
    )?;
    application.insert(&check_for_updates, 2)?;
    let submenu = Submenu::with_id(app, "language", state.locale.text("language.menu"), true)?;
    let [system, ko, en] = MODES.map(|(id, mode)| {
        CheckMenuItem::with_id(
            app,
            id,
            option_label(state.locale, mode),
            true,
            mode == state.mode,
            None::<&str>,
        )
    });
    let options = [system?, ko?, en?];
    for option in &options {
        submenu.append(option)?;
    }
    let quit = MenuItem::with_id(
        app,
        "quit-burim",
        state.locale.text("app.quit"),
        true,
        Some("Cmd+Q"),
    )?;
    let notifications = MenuItem::with_id(
        app,
        "agent-notifications",
        state.locale.text("notifications.settings"),
        true,
        None::<&str>,
    )?;
    // Keep Burim's close confirmation in front of the native Quit accelerator.
    let position = application.items()?.len() - 1;
    application.remove_at(position)?;
    application.append(&submenu)?;
    application.append(&notifications)?;
    application.append(&quit)?;
    let _ = language.menu.set(LanguageMenu {
        submenu,
        options,
        about,
        editor_settings,
        check_for_updates,
        notifications,
        quit,
        undo,
        redo,
        select_all,
        quick_open,
        conversation_quick_open,
        app_name,
    });
    Ok(menu)
}

pub(super) fn select(app: &AppHandle, id: &str) {
    let Some((_, mode)) = MODES.into_iter().find(|(key, _)| *key == id) else {
        return;
    };
    let language = app.state::<Language>();
    let selection = language.save(mode);
    if let Some(menu) = language.menu.get()
        && let Err(error) = menu.update(language.selection())
    {
        eprintln!("Burim language menu: {error}");
    }
    match selection {
        Ok(state) => {
            let _ = app.emit("language-changed", state);
        }
        Err(error) => {
            let message = Message::new("language.save_failed").with("detail", error.to_string());
            let _ = app.emit("language-save-failed", message);
        }
    }
}
