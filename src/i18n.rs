use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(test)]
#[path = "i18n/tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    System,
    Ko,
    En,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Locale {
    Ko,
    #[default]
    En,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Message {
    pub key: &'static str,
    pub args: BTreeMap<&'static str, Argument>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum Argument {
    Text(String),
    Nested(Box<Message>),
    MessageKey { key: &'static str },
}

impl Message {
    pub(crate) fn new(key: &'static str) -> Self {
        Self {
            key,
            args: BTreeMap::new(),
        }
    }

    pub(crate) fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.insert(name, Argument::Text(value.into()));
        self
    }

    pub(crate) fn with_message(mut self, name: &'static str, key: &'static str) -> Self {
        self.args.insert(name, Argument::MessageKey { key });
        self
    }

    pub(crate) fn with_nested(mut self, name: &'static str, message: Message) -> Self {
        self.args.insert(name, Argument::Nested(Box::new(message)));
        self
    }

    pub(crate) fn with_text(self, name: &'static str, text: Text) -> Self {
        match text {
            Text::Plain(text) => self.with(name, text),
            Text::Localized(message) => self.with_nested(name, message),
        }
    }

    pub(crate) fn render(&self, locale: Locale) -> String {
        if self.args.is_empty() {
            return locale.text(self.key).to_owned();
        }
        let values = self
            .args
            .iter()
            .map(|(&name, value)| {
                let value = match value {
                    Argument::Text(text) => text.clone(),
                    Argument::Nested(message) => message.render(locale),
                    Argument::MessageKey { key } => locale.text(key).to_owned(),
                };
                (name, value)
            })
            .collect::<Vec<_>>();
        let args: Vec<_> = values
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        locale.format(self.key, &args)
    }
}

impl std::fmt::Display for Message {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.render(Locale::En))
    }
}

impl std::error::Error for Message {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum Text {
    Plain(String),
    Localized(Message),
}

impl Text {
    pub(crate) fn from_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::from(error.into())
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Plain(text) if text.is_empty())
    }

    pub(crate) fn render(&self, locale: Locale) -> String {
        match self {
            Self::Plain(text) => text.clone(),
            Self::Localized(message) => message.render(locale),
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<String> for Text {
    fn from(value: String) -> Self {
        Self::Plain(value)
    }
}

impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self::Plain(value.into())
    }
}

impl From<Message> for Text {
    fn from(value: Message) -> Self {
        Self::Localized(value)
    }
}

impl From<Box<dyn std::error::Error + Send + Sync>> for Text {
    fn from(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        let error = match error.downcast::<Self>() {
            Ok(text) => return *text,
            Err(error) => error,
        };
        match error.downcast::<Message>() {
            Ok(message) => Self::Localized(*message),
            Err(error) => Self::Plain(error.to_string()),
        }
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(text) => formatter.write_str(text),
            Self::Localized(message) => message.fmt(formatter),
        }
    }
}

impl std::error::Error for Text {}

impl Mode {
    fn resolve(self, preferred: Option<&str>) -> Locale {
        match self {
            Self::Ko => Locale::Ko,
            Self::En => Locale::En,
            Self::System => {
                let base = preferred.and_then(|tag| tag.split(['-', '_']).next());
                if base.is_some_and(|language| language.eq_ignore_ascii_case("ko")) {
                    Locale::Ko
                } else {
                    Locale::En
                }
            }
        }
    }

    pub(crate) fn locale(self) -> Locale {
        match self {
            Self::System => self.resolve(preferred_language().as_deref()),
            _ => self.resolve(None),
        }
    }
}

pub(crate) fn settings_path(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Burim/language.json")
}

pub(crate) fn read_mode(path: &Path) -> io::Result<Mode> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Mode::System),
        Err(error) => Err(error),
    }
}

pub(crate) fn save_mode(path: &Path, mode: Mode) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(temp.as_file_mut(), &mode)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

type Catalog = BTreeMap<String, String>;

impl Locale {
    pub(crate) fn profile(self, profile: &str) -> &'static str {
        self.text(if profile.eq_ignore_ascii_case("work") {
            "ui.work"
        } else {
            "ui.personal"
        })
    }

    pub(crate) fn catalog(self) -> &'static Catalog {
        static EN: OnceLock<Catalog> = OnceLock::new();
        static KO: OnceLock<Catalog> = OnceLock::new();
        let (cache, source) = match self {
            Self::En => (&EN, include_str!("i18n/en.json")),
            Self::Ko => (&KO, include_str!("i18n/ko.json")),
        };
        cache
            .get_or_init(|| serde_json::from_str(source).expect("invalid bundled language catalog"))
    }

    pub(crate) fn text(self, key: &str) -> &'static str {
        self.catalog()
            .get(key)
            .or_else(|| Self::En.catalog().get(key))
            .or_else(|| self.catalog().get("message.unavailable"))
            .map_or("Message unavailable.", String::as_str)
    }

    pub(crate) fn format(self, key: &str, args: &[(&str, &str)]) -> String {
        let mut result = String::new();
        let mut rest = self.text(key);
        while let Some((prefix, after_open)) = rest.split_once('{') {
            result.push_str(prefix);
            let Some((name, after_close)) = after_open.split_once('}') else {
                result.push('{');
                result.push_str(after_open);
                return result;
            };
            if let Some((_, value)) = args.iter().find(|(argument, _)| *argument == name) {
                result.push_str(value);
            } else {
                result.push('{');
                result.push_str(name);
                result.push('}');
            }
            rest = after_close;
        }
        result.push_str(rest);
        result
    }
}

#[cfg(not(target_os = "macos"))]
fn preferred_language() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn preferred_language() -> Option<String> {
    use std::ffi::{CStr, c_char, c_void};

    type CFRef = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyPreferredLanguages() -> CFRef;
        fn CFArrayGetCount(array: CFRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFRef, index: isize) -> CFRef;
        fn CFStringGetCString(
            string: CFRef,
            output: *mut c_char,
            capacity: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(value: CFRef);
    }

    // The copied array owns its CFString elements until CFRelease.
    unsafe {
        let list = CFLocaleCopyPreferredLanguages();
        if list.is_null() {
            return None;
        }
        let first = if CFArrayGetCount(list) > 0 {
            let mut buffer = [0 as c_char; 128];
            let value = CFArrayGetValueAtIndex(list, 0);
            const UTF8: u32 = 0x0800_0100;
            (CFStringGetCString(value, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) != 0).then(
                || {
                    CStr::from_ptr(buffer.as_ptr())
                        .to_string_lossy()
                        .into_owned()
                },
            )
        } else {
            None
        };
        CFRelease(list);
        first
    }
}

pub(crate) fn skill_state_key(state: &str) -> &'static str {
    match state {
        "Not installed" => "skills.state_not_installed",
        "In sync" => "skills.state_in_sync",
        "Source changed" => "skills.state_source_changed",
        "Copy changed" => "skills.state_copy_changed",
        "Both changed" => "skills.state_both_changed",
        "Broken link" => "skills.state_broken_link",
        "Missing source" => "skills.state_missing_source",
        "Name sync pending" => "skills.state_name_sync_pending",
        "Unmanaged" => "skills.state_unmanaged",
        "Linked" => "skills.state_linked",
        "Link target unverified" => "skills.state_link_unverified",
        "Contents differ" => "skills.state_different",
        "Unknown baseline" => "skills.state_unknown_baseline",
        "Unreadable installed manifest" => "skills.state_unreadable_manifest",
        _ => "diagnostic.unknown_state",
    }
}
