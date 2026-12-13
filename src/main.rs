mod i18n;
mod local;
mod plugins;
mod project_path;
mod session;
mod skills;
#[cfg(target_os = "macos")]
mod watch;
mod workspace;

use project_path::project_directory;
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "Usage: burim\n       burim start <project directory> [--codex <executable>]\n       burim watch\n       burim workspace [<folder> ...] [--codex <executable>]";

fn main() -> ExitCode {
    match run(env::args_os().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("burim: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<OsString>) -> Result<(), String> {
    if args.is_empty() && workspace::interactive() {
        return workspace::run(&[]);
    }
    if args.is_empty() || args == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "workspace") {
        return workspace::run(&args[1..]);
    }
    if args == ["watch"] {
        #[cfg(target_os = "macos")]
        return watch::run();
        #[cfg(not(target_os = "macos"))]
        return Err("watch is available on macOS".into());
    }
    let (command, project, executable) = match args.as_slice() {
        [command, project] => (command, project, Path::new("codex")),
        [command, project, flag, executable] if flag == "--codex" => {
            (command, project, Path::new(executable))
        }
        _ => return Err(USAGE.into()),
    };
    let mode = match command.to_str() {
        Some("start") => session::Mode::Start,
        Some("attach") => session::Mode::Attach,
        _ => return Err(USAGE.into()),
    };
    let directory = project_directory(Path::new(project)).map_err(|error| error.to_string())?;
    let executable = executable_path(executable)?;
    session::run(&executable, &directory, mode)
}

fn executable_path(executable: &Path) -> Result<PathBuf, String> {
    if executable.is_relative() && executable.components().count() > 1 {
        Ok(env::current_dir()
            .map_err(|error| error.to_string())?
            .join(executable))
    } else {
        Ok(executable.to_owned())
    }
}
