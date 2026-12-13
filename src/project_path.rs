use crate::i18n::{Message, Text};
use std::path::{Path, PathBuf};

pub(crate) fn project_directory(project: &Path) -> Result<PathBuf, Text> {
    let directory = project.canonicalize().map_err(|error| {
        Message::new("error.project_path")
            .with("path", project.display().to_string())
            .with("detail", error.to_string())
    })?;
    if !directory.is_dir() {
        return Err(Message::new("error.project_not_directory")
            .with("path", project.display().to_string())
            .into());
    }
    Ok(directory)
}
