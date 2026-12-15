use crate::i18n::{Message, Text};
use crate::{Desktop, Folder, Workspaces, message};
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    ipc::{InvokeBody, InvokeMessage},
};

// A fresh label for each opening prevents a previous WebView from acting on
// a replacement window even when both were opened for the same project.
#[tauri::command]
pub(super) async fn open_project_skills(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    id: u32,
) -> Result<(), Text> {
    let (label, path) = {
        let mut workspaces = desktop.workspaces.lock().map_err(message)?;
        let path = workspaces.folder_mut(id)?.path.clone();
        if let Some(label) = workspaces.skill_windows.get(&id).cloned() {
            drop(workspaces);
            if let Some(window) = app.get_webview_window(&label) {
                window.unminimize().map_err(message)?;
                window.set_focus().map_err(message)?;
            }
            return Ok(());
        }
        let label = format!("skills-{id}-{}", workspaces.allocate_item());
        workspaces.skill_windows.insert(id, label.clone());
        (label, path)
    };
    let result = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
        .title(format!("Burim · {}", path.display()))
        .inner_size(780., 580.)
        .min_inner_size(520., 360.)
        .build();
    match result {
        Ok(window) => {
            let still_open = desktop
                .workspaces
                .lock()
                .map_err(message)?
                .skill_windows
                .get(&id)
                == Some(&label);
            if !still_open {
                window.destroy().map_err(message)?;
            }
            Ok(())
        }
        Err(error) => {
            release(&desktop, &label);
            Err(message(error))
        }
    }
}

fn owner(state: &Workspaces, label: &str) -> Option<u32> {
    state
        .skill_windows
        .iter()
        .find_map(|(&id, key)| (key == label).then_some(id))
}

pub(super) fn release(desktop: &Desktop, label: &str) {
    if let Ok(mut state) = desktop.workspaces.lock() {
        if let Some(id) = owner(&state, label) {
            state.skill_windows.remove(&id);
            if let Some(folder) = state.folders.get_mut(&id) {
                folder.skills = Default::default();
            }
        }
    }
}

#[tauri::command]
pub(super) fn skill_window_context(
    window: WebviewWindow,
    desktop: State<'_, Desktop>,
) -> Result<Folder, Text> {
    let state = desktop.workspaces.lock().map_err(message)?;
    let id = owner(&state, window.label()).ok_or(Message::new("error.workspace_closed"))?;
    let folder = state
        .folders
        .get(&id)
        .ok_or(Message::new("error.workspace_closed"))?;
    Ok(Folder {
        id,
        path: folder.path.display().to_string(),
        history_error: None,
    })
}

pub(super) fn guard(
    handler: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    move |request| {
        if !permitted(&request.message) {
            request
                .resolver
                .reject(Message::new("error.skills_view_changed"));
            return true;
        }
        handler(request)
    }
}

fn permitted(request: &InvokeMessage<tauri::Wry>) -> bool {
    let label = request.webview_ref().label();
    if label == "main" {
        return true;
    }
    if label == crate::about::LABEL {
        return matches!(
            request.command(),
            "about_info" | "about_open_link" | "current_language"
        );
    }
    let desktop = request.webview_ref().state::<Desktop>();
    let Ok(state) = desktop.workspaces.lock() else {
        return false;
    };
    let Some(id) = owner(&state, label) else {
        return false;
    };
    let InvokeBody::Json(body) = request.payload() else {
        return false;
    };
    allowed_target(request.command(), body, id)
}

fn allowed_target(command: &str, body: &serde_json::Value, id: u32) -> bool {
    let args = match command {
        "current_language"
        | "skill_window_context"
        | "skills_repository"
        | "skills_switch_profile"
        | "skills_choose_repository" => return true,
        "skills_list" | "skills_leave" | "skills_commit" | "skills_cancel" => body,
        "skills_prepare"
        | "skills_installation_diagnostics"
        | "skills_copy_codex_invocation"
        | "skills_preview_target_registration"
        | "skills_preview_target_unregistration"
        | "skills_prepare_installation_copy"
        | "skills_copy_installation_to_source"
        | "skills_preview_installation_move"
        | "skills_preview_backup"
        | "skills_list_backups"
        | "skills_recovery_backups"
        | "skills_preview_recovery"
        | "skills_preview_backup_deletion"
        | "skills_compare_backup"
        | "skills_promote_backup"
        | "skills_preview_restore" => &body["request"],
        _ => return false,
    };
    args["id"].as_u64() == Some(id.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn project_window_only_operates_on_its_bound_folder() {
        let body = json!({"id":2,"request":{"id":3}});
        assert!(allowed_target("skills_list", &body, 2));
        assert!(!allowed_target("skills_prepare", &body, 2));
        assert!(allowed_target("skills_prepare", &body, 3));
        assert!(!allowed_target("skills_commit", &body, 3));
        assert!(!allowed_target("skills_commit", &json!({"id":null}), 2));
        assert!(!allowed_target("quit", &body, 2));
        assert!(!allowed_target("write_terminal", &body, 2));
        assert!(!allowed_target("skills_create", &body, 2));
    }
}
