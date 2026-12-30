use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Document {
    pub folder: PathBuf,
    pub relative: PathBuf,
    pub(super) path: PathBuf,
    original: String,
    pub text: String,
    pub cursor: usize,
    newline: &'static str,
}

pub(super) enum SaveResult {
    Saved,
    Conflict(String),
}

pub(crate) fn files(folder: &Path, relative: &Path) -> io::Result<Vec<PathBuf>> {
    let directory = resolve(folder, relative)?;
    let mut result = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_file() {
            let name = relative.join(entry.file_name());
            result.push(name);
        }
    }
    result.sort_unstable();
    Ok(result)
}

pub(crate) fn resolve(folder: &Path, relative: &Path) -> io::Result<PathBuf> {
    let path = folder.join(relative).canonicalize()?;
    if relative.is_absolute() || !path.starts_with(folder) {
        return Err(io::Error::other(
            "Choose a path inside the selected folder.",
        ));
    }
    Ok(path)
}

pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::other("Choose an existing regular file."));
    }
    let text = fs::read_to_string(path)?;
    validate_text(&text)?;
    Ok(text)
}

pub(crate) fn validate_text(text: &str) -> io::Result<()> {
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
        || text
            .as_bytes()
            .iter()
            .enumerate()
            .any(|(index, byte)| *byte == b'\r' && text.as_bytes().get(index + 1) != Some(&b'\n'))
    {
        return Err(io::Error::other(
            "The file contains unsupported control characters.",
        ));
    }
    Ok(())
}

impl Document {
    pub fn open(folder: &Path, relative: &Path) -> io::Result<Self> {
        let path = resolve(folder, relative)?;
        let text = read_text(&path)?;
        let newline = if text
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        Ok(Self {
            folder: folder.to_owned(),
            relative: relative.to_owned(),
            path,
            original: text.clone(),
            text,
            cursor: 0,
            newline,
        })
    }

    pub fn dirty(&self) -> bool {
        self.text != self.original
    }

    pub(super) fn current(&self) -> io::Result<String> {
        if resolve(&self.folder, &self.relative)? != self.path {
            return Err(io::Error::other(
                "The file path now points to a different target.",
            ));
        }
        read_text(&self.path)
    }

    pub fn save(&mut self, reviewed: Option<&str>) -> io::Result<SaveResult> {
        self.save_checked(reviewed, || true)
    }

    pub fn save_checked(
        &mut self,
        reviewed: Option<&str>,
        same_file: impl Fn() -> bool,
    ) -> io::Result<SaveResult> {
        validate_text(&self.text)?;
        let expected = reviewed.unwrap_or(&self.original);
        let current = self.current()?;
        if current != expected || !same_file() {
            return Ok(SaveResult::Conflict(current));
        }
        if current != self.text {
            let permissions = self.path.metadata()?.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "The file is read-only.",
                ));
            }
            fs::OpenOptions::new().write(true).open(&self.path)?;
            let mut staged =
                tempfile::NamedTempFile::new_in(self.path.parent().expect("file parent"))?;
            staged.write_all(self.text.as_bytes())?;
            staged.as_file().set_permissions(permissions)?;
            staged.as_file().sync_all()?;
            let current = self.current()?;
            if current != expected || !same_file() {
                return Ok(SaveResult::Conflict(current));
            }
            staged.persist(&self.path).map_err(|error| error.error)?;
        }
        self.original.clone_from(&self.text);
        Ok(SaveResult::Saved)
    }

    pub fn use_disk(&mut self, reviewed: &str) -> io::Result<SaveResult> {
        let latest = self.current()?;
        if latest != reviewed {
            return Ok(SaveResult::Conflict(latest));
        }
        self.original.clone_from(&latest);
        self.newline = if latest
            .split_once('\n')
            .is_some_and(|(line, _)| line.ends_with('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        self.text = latest;
        self.cursor = 0;
        Ok(SaveResult::Saved)
    }

    #[allow(dead_code)]
    pub fn replace_text(&mut self, text: &str) {
        if self.original.replace("\r\n", "\n") == text {
            self.text.clone_from(&self.original);
        } else {
            self.text = text.replace('\n', self.newline);
        }
    }

    pub fn insert(&mut self, input: &str) {
        let mut inserted = String::new();
        for ch in input.replace("\r\n", "\n").chars() {
            match ch {
                '\n' => inserted.push_str(self.newline),
                '\t' => inserted.push(ch),
                _ if !ch.is_control() => inserted.push(ch),
                _ => {}
            }
        }
        self.text.insert_str(self.cursor, &inserted);
        self.cursor += inserted.len();
        // Inserting between graphemes can join adjacent characters.
        self.cursor = self
            .text
            .grapheme_indices(true)
            .map(|(index, _)| index)
            .find(|index| *index >= self.cursor)
            .unwrap_or(self.text.len());
    }

    fn previous(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        self.text[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |part| self.cursor + part.len())
    }

    pub fn left(&mut self) {
        self.cursor = self.previous();
    }

    pub fn right(&mut self) {
        self.cursor = self.next();
    }

    pub fn delete(&mut self) {
        self.text.replace_range(self.cursor..self.next(), "");
    }

    pub fn backspace(&mut self) {
        let previous = self.previous();
        self.text.replace_range(previous..self.cursor, "");
        self.cursor = previous;
    }

    pub fn line_start(&self) -> usize {
        self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |offset| offset + 1)
    }

    pub fn line_end(&self) -> usize {
        let remainder = &self.text[self.cursor..];
        self.cursor
            + remainder.find('\n').map_or(remainder.len(), |offset| {
                remainder[..offset]
                    .strip_suffix('\r')
                    .map_or(offset, str::len)
            })
    }

    pub fn vertical(&mut self, down: bool) {
        let start = self.line_start();
        let column = self.text[start..self.cursor].graphemes(true).count();
        let target = if down {
            let Some(newline) = self.text[self.cursor..].find('\n') else {
                return;
            };
            self.cursor + newline + 1
        } else {
            if start == 0 {
                return;
            }
            self.text[..start - 1]
                .rfind('\n')
                .map_or(0, |offset| offset + 1)
        };
        let line = self.text[target..]
            .split('\n')
            .next()
            .unwrap_or_default()
            .trim_end_matches('\r');
        self.cursor = target
            + line
                .grapheme_indices(true)
                .nth(column)
                .map_or(line.len(), |(index, _)| index);
    }
}
