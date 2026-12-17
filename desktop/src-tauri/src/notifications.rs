use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

#[derive(Deserialize, Serialize)]
pub(super) struct NotificationSnapshot {
    live: Vec<String>,
    events: Vec<NotificationContent>,
    waiting: usize,
    revision: u64,
}

#[derive(Deserialize, Serialize)]
struct NotificationContent {
    id: String,
    kind: NotificationKind,
    title: String,
    body: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum NotificationKind {
    Blocked,
    Done,
}

#[tauri::command]
pub(super) fn publish_agent_notifications(window: WebviewWindow, snapshot: NotificationSnapshot) {
    #[cfg(target_os = "macos")]
    if let Ok(window) = window.ns_window()
        && let Ok(json) = serde_json::to_vec(&snapshot)
        && let Ok(snapshot) = std::ffi::CString::new(json)
    {
        // The bridge copies the snapshot before returning.
        unsafe { macos::burim_notifications_publish(window, snapshot.as_ptr()) };
    }
}

#[tauri::command]
pub(super) fn agent_notification_permission(request: bool) {
    #[cfg(target_os = "macos")]
    unsafe {
        macos::burim_notifications_permission(request);
    }
}

#[tauri::command]
pub(super) fn notification_clicks() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        macos::take_clicks()
    }
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

#[tauri::command]
pub(super) fn restore_notification_window(window: WebviewWindow) {
    #[cfg(target_os = "macos")]
    if let Ok(window) = window.ns_window() {
        unsafe { macos::burim_notifications_restore(window) };
    }
}

#[cfg(target_os = "macos")]
pub(super) use macos::initialize;

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::sync::{Mutex, OnceLock};
    use tauri::{AppHandle, Emitter};

    static APP: OnceLock<AppHandle> = OnceLock::new();
    static CLICKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" {
        fn burim_notifications_init(callback: extern "C" fn(c_int, *const c_char));
        pub(super) fn burim_notifications_permission(request: bool);
        pub(super) fn burim_notifications_publish(window: *mut c_void, snapshot: *const c_char);
        pub(super) fn burim_notifications_restore(window: *mut c_void);
    }

    pub(super) fn take_clicks() -> Vec<String> {
        std::mem::take(&mut *CLICKS.lock().unwrap_or_else(|error| error.into_inner()))
    }

    pub(crate) fn initialize(app: &AppHandle) {
        if APP.set(app.clone()).is_ok() {
            unsafe { burim_notifications_init(receive) };
        }
    }

    extern "C" fn receive(kind: c_int, value: *const c_char) {
        let Some(app) = APP.get() else { return };
        // Objective-C keeps the UTF-8 buffer alive for the callback.
        let Ok(value) = (unsafe { CStr::from_ptr(value) }).to_str() else {
            return;
        };
        match kind {
            0 => {
                CLICKS
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .push(value.to_owned());
                let _ = app.emit_to("main", "agent-notification-clicked", ());
            }
            1 => {
                let _ = app.emit_to("main", "agent-notification-permission", value);
            }
            _ => {}
        }
    }
}
