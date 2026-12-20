use tauri::{AppHandle, State, WebviewWindow};

use super::{Desktop, Text, message};

#[derive(Default)]
pub(super) struct FileEvents {
    revision: u32,
    #[cfg(target_os = "macos")]
    subscriptions: std::collections::BTreeMap<u32, (u32, macos::Subscription)>,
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
    targets: Vec<(u32, u32)>,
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
    if cfg!(debug_assertions) && std::env::var("BURIM_FILE_WATCH_PROBE").as_deref() == Ok("off") {
        watch.stop();
        return Ok(vec![]);
    }
    #[cfg(target_os = "macos")]
    {
        // Keep other streams alive when one workspace closes or moves.
        let targets: std::collections::BTreeMap<_, _> = targets.into_iter().collect();
        watch
            .subscriptions
            .retain(|id, (generation, _)| targets.get(id) == Some(&*generation));
        for (id, generation) in targets {
            if watch.subscriptions.contains_key(&id) {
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
            if let Some(stream) = macos::Subscription::start(app.clone(), root, id, generation) {
                watch.subscriptions.insert(id, (generation, stream));
            }
        }
        Ok(watch.subscriptions.keys().copied().collect())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, targets);
        Ok(vec![])
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        collections::{BTreeMap, BTreeSet},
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

    // File events may combine create, rename and removal during an atomic save.
    // Resolve only ambiguous paths. A transient file has no lasting entry.
    fn recent_state(root: &Path, relative: &Path, flags: u32) -> Option<bool> {
        const FILE: u32 = 0x10000;
        const MODIFIED: u32 = 0x1000;
        const CREATED: u32 = 0x100;
        if flags & FILE == 0
            || flags & (CREATED_REMOVED_OR_RENAMED | MODIFIED) == 0
            || relative.as_os_str().is_empty()
            || !relative
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(name) if name != ".git"))
        {
            return None;
        }
        if flags & CREATED_REMOVED_OR_RENAMED == 0 {
            return Some(false);
        }
        match root.join(relative).symlink_metadata() {
            Ok(meta) if meta.is_file() => Some(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && flags & CREATED == 0 => {
                Some(true)
            }
            _ => None,
        }
    }

    #[test]
    fn recent_file_events_ignore_noise_and_resolve_atomic_replacements() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = |name: &str, flags| recent_state(root, Path::new(name), flags);
        let file = 0x10000;
        std::fs::write(root.join("a"), "test").unwrap();
        assert_eq!(state("a", file | 0x1000), Some(false));
        assert_eq!(state("a", file | 0x800 | 0x200), Some(false));
        assert_eq!(state("old", file | 0x800), Some(true));
        assert_eq!(state("tmp", file | 0x100 | 0x800), None);
        assert_eq!(state("gone", file | 0x200), Some(true));
        assert_eq!(state("a", file | 0x8400), None);
        assert_eq!(state("dir", 0x20000 | 0x100), None);
        assert_eq!(state("repo/.git/index", file | 0x1000), None);
        assert_eq!(state("../outside", file | 0x1000), None);
    }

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
        recent: BTreeMap<String, bool>,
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
            recent: BTreeMap::new(),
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
                if let Some(deleted) = recent_state(&context.root, relative, flags) {
                    batch.recent.insert(name.to_owned(), deleted);
                }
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
