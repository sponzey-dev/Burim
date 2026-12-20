use tauri::{AppHandle, State, WebviewWindow};

use super::{Desktop, Text, message};

#[derive(Default)]
pub(super) struct FileEvents {
    revision: u32,
    #[cfg(target_os = "macos")]
    subscriptions: Vec<macos::Subscription>,
}

impl FileEvents {
    pub(super) fn stop(&mut self) {
        #[cfg(target_os = "macos")]
        self.subscriptions.clear();
    }
}

#[tauri::command]
pub(super) fn watch_workspace_files(
    app: AppHandle,
    window: WebviewWindow,
    desktop: State<'_, Desktop>,
    ids: Vec<u32>,
    revision: u32,
) -> Result<Vec<u32>, Text> {
    if window.label() != "main" {
        return Ok(vec![]);
    }
    let mut watch = desktop.file_events.lock().map_err(message)?;
    if revision <= watch.revision {
        return Ok(vec![]);
    }
    watch.revision = revision;
    watch.stop();
    if cfg!(debug_assertions) && std::env::var("BURIM_FILE_WATCH_PROBE").as_deref() == Ok("off") {
        return Ok(vec![]);
    }
    #[cfg(target_os = "macos")]
    {
        let mut started = Vec::new();
        for id in ids {
            if started.contains(&id) {
                continue;
            }
            let Ok(root) = desktop
                .workspaces
                .lock()
                .map_err(message)?
                .folder_mut(id)
                .map(|folder| folder.path.clone())
            else {
                continue;
            };
            if let Some(stream) = macos::Subscription::start(app.clone(), root, id, revision) {
                watch.subscriptions.push(stream);
                started.push(id);
            }
        }
        Ok(started)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, ids);
        Ok(vec![])
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        collections::BTreeSet,
        ffi::{CStr, CString, c_char, c_void},
        mem::MaybeUninit,
        os::unix::ffi::OsStrExt,
        path::{Path, PathBuf},
        ptr::NonNull,
        slice,
        sync::Arc,
    };

    use serde::Serialize;
    use tauri::{AppHandle, Emitter};

    // FSEventStreamEventFlags from the macOS SDK.
    const SCAN_SUBDIRS: u32 = 0x1;
    const DROPPED_OR_WRAPPED: u32 = 0x2 | 0x4 | 0x8;
    const ROOT_CHANGED_OR_UNMOUNTED: u32 = 0x20 | 0x80;
    // ItemInodeMetaMod, ItemModified, ItemChangeOwner, ItemXattrMod.
    const CONTENT_OR_METADATA: u32 = 0x400 | 0x1000 | 0x2000 | 0x8000;
    const CREATED_REMOVED_OR_RENAMED: u32 = 0x100 | 0x200 | 0x800;

    unsafe extern "C" {
        fn burim_start_file_events(
            path: *const c_char,
            info: *const c_void,
            retain: extern "C" fn(*const c_void) -> *const c_void,
            release: extern "C" fn(*const c_void),
        ) -> *mut c_void;
        fn burim_stop_file_events(stream: *mut c_void);
    }

    pub(super) struct Subscription(NonNull<c_void>);

    // The stream is only stopped through its owner. Callbacks use their own retained context.
    unsafe impl Send for Subscription {}

    impl Drop for Subscription {
        fn drop(&mut self) {
            unsafe { burim_stop_file_events(self.0.as_ptr()) };
        }
    }

    struct Context {
        app: AppHandle,
        root: PathBuf,
        id: u32,
        revision: u32,
    }

    #[derive(Clone, Serialize)]
    struct Changes {
        id: u32,
        revision: u32,
        folders: BTreeSet<String>,
        paths: BTreeSet<String>,
        rescan: bool,
        reset: bool,
    }

    impl Subscription {
        pub(super) fn start(app: AppHandle, root: PathBuf, id: u32, revision: u32) -> Option<Self> {
            let path = CString::new(root.as_os_str().as_bytes()).ok()?;
            let mut volume = MaybeUninit::<libc::statfs>::uninit();
            if unsafe { libc::statfs(path.as_ptr(), volume.as_mut_ptr()) } != 0
                || unsafe { volume.assume_init() }.f_flags & libc::MNT_LOCAL as u32 == 0
            {
                return None;
            }
            let context = Arc::new(Context {
                app,
                root,
                id,
                revision,
            });
            let stream = unsafe {
                burim_start_file_events(
                    path.as_ptr(),
                    Arc::as_ptr(&context).cast(),
                    retain,
                    release,
                )
            };
            NonNull::new(stream).map(Self)
        }
    }

    extern "C" fn retain(context: *const c_void) -> *const c_void {
        unsafe { Arc::increment_strong_count(context.cast::<Context>()) };
        context
    }

    extern "C" fn release(context: *const c_void) {
        unsafe { Arc::decrement_strong_count(context.cast::<Context>()) };
    }

    #[unsafe(no_mangle)]
    extern "C" fn burim_workspace_file_events(
        context: *const c_void,
        count: usize,
        paths: *const *const c_char,
        flags: *const u32,
    ) {
        if count == 0 {
            return;
        }
        let context = unsafe { &*context.cast::<Context>() };
        let paths = unsafe { slice::from_raw_parts(paths, count) };
        let flags = unsafe { slice::from_raw_parts(flags, count) };
        let mut batch = Changes {
            id: context.id,
            revision: context.revision,
            folders: BTreeSet::new(),
            paths: BTreeSet::new(),
            rescan: false,
            reset: false,
        };
        for (&path, &flags) in paths.iter().zip(flags) {
            if flags & ROOT_CHANGED_OR_UNMOUNTED != 0 {
                batch.reset = true;
                batch.rescan = true;
                break;
            }
            if flags & (SCAN_SUBDIRS | DROPPED_OR_WRAPPED) != 0 {
                batch.rescan = true;
                continue;
            }
            if flags & (CREATED_REMOVED_OR_RENAMED | CONTENT_OR_METADATA) == 0 {
                continue;
            }
            let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
            let path = Path::new(std::ffi::OsStr::from_bytes(bytes));
            let Ok(relative) = path.strip_prefix(&context.root) else {
                continue;
            };
            if let Some(name) = relative.to_str() {
                batch.paths.insert(name.to_owned());
            }
            if flags & CREATED_REMOVED_OR_RENAMED != 0
                && let Some(parent) = relative.parent().and_then(Path::to_str)
            {
                batch.folders.insert(parent.to_owned());
            }
        }
        if batch.rescan || !batch.paths.is_empty() || !batch.folders.is_empty() {
            let _ = context
                .app
                .emit_to("main", "workspace-files-changed", batch);
        }
    }
}
