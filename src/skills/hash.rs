use super::disk::{Disk, METADATA, children};
use sha2::{Digest, Sha256};
use std::{cmp::Ordering, fs, io, path::Path};

/// Manager orders siblings with JavaScript's default Intl.Collator, including
/// punctuation, case, and non-Latin filenames. macOS ships ICU in libicucore.
#[cfg(target_os = "macos")]
mod collation {
    use super::*;
    use std::ffi::{CString, c_char, c_void};
    #[link(name = "icucore")]
    unsafe extern "C" {
        fn ucol_open(locale: *const c_char, err: *mut i32) -> *mut c_void;
        fn ucol_close(collator: *mut c_void);
        fn ucol_strcollUTF8(
            collator: *const c_void,
            a: *const c_char,
            al: i32,
            b: *const c_char,
            bl: i32,
            err: *mut i32,
        ) -> i32;
    }
    pub struct Collator(*mut c_void);
    impl Collator {
        pub fn new() -> Disk<Self> {
            let lang = ["LC_ALL", "LC_COLLATE", "LANG"]
                .iter()
                .filter_map(|k| std::env::var(k).ok())
                .find(|s| !s.is_empty())
                .unwrap_or_default();
            let locale = lang.split('.').next().unwrap_or("");
            let locale = CString::new(if matches!(locale, "" | "C" | "POSIX") {
                "en_US"
            } else {
                locale
            })?;
            let mut err = 0;
            let ptr = unsafe { ucol_open(locale.as_ptr(), &mut err) };
            if ptr.is_null() || err > 0 {
                return Err("Cannot initialize filename collation".into());
            }
            Ok(Self(ptr))
        }
        pub fn compare(&self, a: &str, b: &str) -> Ordering {
            let mut err = 0;
            let order = unsafe {
                ucol_strcollUTF8(
                    self.0,
                    a.as_ptr().cast(),
                    a.len() as i32,
                    b.as_ptr().cast(),
                    b.len() as i32,
                    &mut err,
                )
            };
            if err > 0 { a.cmp(b) } else { order.cmp(&0) }
        }
    }
    impl Drop for Collator {
        fn drop(&mut self) {
            unsafe { ucol_close(self.0) }
        }
    }
}
#[cfg(not(target_os = "macos"))]
mod collation {
    use super::*;
    pub struct Collator;
    impl Collator {
        pub fn new() -> Disk<Self> {
            Ok(Self)
        }
        pub fn compare(&self, a: &str, b: &str) -> Ordering {
            a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b))
        }
    }
}

pub fn content_hash(root: &Path) -> Disk<String> {
    fn visit(
        root: &Path,
        dir: &Path,
        collator: &collation::Collator,
        hash: &mut Sha256,
    ) -> Disk<()> {
        let mut entries = children(dir)?;
        entries.sort_by(|a, b| {
            collator.compare(
                &a.file_name().to_string_lossy(),
                &b.file_name().to_string_lossy(),
            )
        });
        for e in entries {
            let p = e.path();
            let kind = e.file_type()?;
            if kind.is_dir() {
                visit(root, &p, collator, hash)?;
            } else if kind.is_file() && !METADATA.contains(&e.file_name().to_str().unwrap_or("")) {
                hash.update(
                    p.strip_prefix(root)?
                        .to_str()
                        .ok_or("Invalid filename")?
                        .replace('\\', "/"),
                );
                hash.update([0]);
                io::copy(&mut fs::File::open(p)?, hash)?;
                hash.update([0]);
            }
        }
        Ok(())
    }
    let mut h = Sha256::new();
    visit(root, root, &collation::Collator::new()?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
