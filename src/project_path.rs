use std::path::{Path, PathBuf};

pub(crate) fn project_directory(project: &Path) -> Result<PathBuf, String> {
    let directory = project
        .canonicalize()
        .map_err(|error| format!("open project directory {}: {error}", project.display()))?;
    if !directory.is_dir() {
        return Err(format!("{} is not a project directory", project.display()));
    }
    Ok(directory)
}
