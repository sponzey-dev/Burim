use std::path::PathBuf;
use tauri::{AppHandle, State, WebviewWindow};

use super::{Desktop, Text, message};

#[derive(Default)]
pub(super) struct FileEvents {
    revision: u32,
    #[cfg(target_os = "macos")]
    subscription: Option<macos::Subscription>,
}

impl FileEvents {
    pub(super) fn stop(&mut self) {
        #[cfg(target_os = "macos")]
        self.subscription.take();
    }
}

#[tauri::command]
pub(super) fn watch_workspace_files(
    app: AppHandle,
    window: WebviewWindow,
    desktop: State<'_, Desktop>,
    id: Option<u32>,
    revision: u32,
) -> Result<bool, Text> {
    if window.label() != "main" {
        return Ok(false);
    }
    let mut watch = desktop.file_events.lock().map_err(message)?;
    if revision <= watch.revision {
        return Ok(false);
    }
    watch.revision = revision;
    watch.stop();
    let Some(id) = id else { return Ok(false) };
    if cfg!(debug_assertions) && std::env::var("BURIM_FILE_WATCH_PROBE").as_deref() == Ok("off") {
        return Ok(false);
    }
    let root: PathBuf = desktop
        .workspaces
        .lock()
        .map_err(message)?
        .folder_mut(id)?
        .path
        .clone();
    #[cfg(target_os = "macos")]
    {
        watch.subscription = macos::Subscription::start(app, root, id, revision);
        Ok(watch.subscription.is_some())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, root);
        Ok(false)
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
            if flags & CREATED_REMOVED_OR_RENAMED == 0 {
                continue;
            }
            let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
            let path = Path::new(std::ffi::OsStr::from_bytes(bytes));
            if let Some(parent) = path
                .strip_prefix(&context.root)
                .ok()
                .and_then(Path::parent)
                .and_then(Path::to_str)
            {
                batch.folders.insert(parent.to_owned());
            }
        }
        if batch.rescan || !batch.folders.is_empty() {
            let _ = context
                .app
                .emit_to("main", "workspace-files-changed", batch);
        }
    }
}
