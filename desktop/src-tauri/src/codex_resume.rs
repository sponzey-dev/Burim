use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::mem::{MaybeUninit, size_of};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::{CommandBuilder, MasterPty};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Text, i18n::Message, project_path, watch};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Resume {
    // Explicit null means a fresh prompt. A missing field is a malformed record.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub(super) id: Option<String>,
    cwd: PathBuf,
    executable: PathBuf,
    installation: Installation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launcher: Option<PathBuf>,
    no_daemon: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Installation {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[derive(Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Candidate {
    launcher: PathBuf,
    executable: PathBuf,
    installation: Installation,
}

impl Candidate {
    fn find_in(paths: impl IntoIterator<Item = PathBuf>, projects: &[PathBuf]) -> Option<Self> {
        paths.into_iter().find_map(|dir| {
            if !dir.is_absolute() || projects.iter().any(|root| dir.starts_with(root)) {
                return None;
            }
            let dir = dir.canonicalize().ok()?;
            let launcher = dir.join("codex");
            let executable = launcher.canonicalize().ok()?;
            if executable.file_name() != Some(OsStr::new("codex"))
                || projects
                    .iter()
                    .any(|root| launcher.starts_with(root) || executable.starts_with(root))
            {
                return None;
            }
            let installation = Installation::read(&executable)?;
            Some(Self {
                launcher,
                executable,
                installation,
            })
        })
    }

    pub(super) fn find(projects: &[PathBuf]) -> Option<Self> {
        let path = env::var_os("PATH").unwrap_or_default();
        // Apps opened from Finder may not inherit the login shell's Homebrew path.
        let home_bin = crate::skills::Repository::skills_home()
            .ok()
            .map(|home| home.join(".local/bin"));
        Self::find_in(
            env::split_paths(&path)
                .chain([
                    PathBuf::from("/opt/homebrew/bin"),
                    PathBuf::from("/usr/local/bin"),
                ])
                .chain(home_bin),
            projects,
        )
    }

    pub(super) fn executable(&self) -> &Path {
        &self.executable
    }
}

impl Installation {
    fn read(path: &Path) -> Option<Self> {
        let file = fs::metadata(path).ok()?;
        (file.is_file() && file.mode() & 0o111 != 0).then(|| Self {
            device: file.dev(),
            inode: file.ino(),
            size: file.len(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}

pub(super) fn session_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

impl Resume {
    pub(super) fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn validate_scope(&self, workspace: &Path) -> Result<(), Text> {
        let valid_cwd = project_path::project_directory(&self.cwd)
            .is_ok_and(|path| path == self.cwd && path.starts_with(workspace));
        if !valid_cwd || self.id.as_deref().is_some_and(|id| !session_id(id)) {
            return Err(Message::new("workspace_restore.codex_path_changed").into());
        }
        Ok(())
    }

    fn installation_matches(&self, workspace: &Path) -> bool {
        let homebrew = Path::new("/opt/homebrew/Caskroom/codex");
        let homebrew_launcher = Path::new("/opt/homebrew/bin/codex");
        let launcher = self.launcher.as_deref().or_else(|| {
            // Older records only saved the resolved binary.
            (self.executable.starts_with(homebrew)
                && homebrew_launcher
                    .canonicalize()
                    .is_ok_and(|bin| bin.starts_with(homebrew)))
            .then_some(homebrew_launcher)
        });
        self.executable.is_absolute()
            && self.executable.file_name() == Some(OsStr::new("codex"))
            && !self.executable.starts_with(workspace)
            && self.executable.canonicalize().as_ref().ok() == Some(&self.executable)
            && Installation::read(&self.executable).as_ref() == Some(&self.installation)
            && launcher.is_none_or(|path| {
                path.is_absolute()
                    && !path.starts_with(workspace)
                    && path.canonicalize().as_ref().ok() == Some(&self.executable)
            })
    }

    pub(super) fn needs_confirmation(&self, workspace: &Path) -> bool {
        self.id.is_some()
            && self.validate_scope(workspace).is_ok()
            && !self.installation_matches(workspace)
    }

    pub(super) fn command(&self, workspace: &Path) -> Result<CommandBuilder, Text> {
        self.validate_scope(workspace)?;
        if !self.installation_matches(workspace) {
            return Err(Message::new("workspace_restore.codex_installation_changed").into());
        }
        Ok(self.command_for(&self.executable))
    }

    pub(super) fn retry_command(
        &self,
        workspace: &Path,
        projects: &[PathBuf],
        confirmed: &Candidate,
    ) -> Result<CommandBuilder, Text> {
        self.validate_scope(workspace)?;
        if self.id.is_none() || Candidate::find(projects).as_ref() != Some(confirmed) {
            return Err(Message::new("workspace_restore.codex_candidate_changed").into());
        }
        Ok(self.command_for(&confirmed.executable))
    }

    fn command_for(&self, executable: &Path) -> CommandBuilder {
        let mut command = CommandBuilder::new(executable);
        if let Some(id) = &self.id {
            command.args(["resume", id]);
        }
        if self.no_daemon {
            command.arg("--no-daemon");
        }
        command.cwd(&self.cwd);
        command
    }
}

#[derive(Default)]
pub(super) struct Reports {
    token: String,
    owner: Option<Owner>,
    last_time: i64,
    resume: Option<Resume>,
}

#[derive(Deserialize, PartialEq, Serialize)]
pub(super) struct Owner {
    pid: i32,
    started: (u64, u64),
}

impl Owner {
    pub(super) fn in_group(pid: i32, group: i32) -> Option<Self> {
        if pid <= 1 || group <= 1 {
            return None;
        }
        let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // proc_pidinfo initializes the entire structure when it returns its full size.
        if unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        } != size
        {
            return None;
        }
        let info = unsafe { info.assume_init() };
        (info.pbi_uid == unsafe { libc::getuid() }
            && info.pbi_pgid == group as u32
            && info.e_tpgid == group as u32
            && info.pbi_status != libc::SZOMB as u32)
            .then_some(Self {
                pid,
                started: (info.pbi_start_tvsec, info.pbi_start_tvusec),
            })
    }

    pub(super) fn foreground(pid: i32, pty: &dyn MasterPty) -> Option<Self> {
        Self::in_group(pid, pty.process_group_leader()?)
    }
}

fn executable_path(pid: i32) -> Option<PathBuf> {
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // proc_pidpath writes a NUL-terminated path into the supplied buffer.
    if unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) } <= 0 {
        return None;
    }
    let end = buffer.iter().position(|&byte| byte == 0)?;
    Path::new(OsStr::from_bytes(&buffer[..end]))
        .canonicalize()
        .ok()
}

fn decode(value: &str) -> Option<String> {
    let decoded = STANDARD.decode(value).ok()?;
    let text = String::from_utf8(decoded).ok()?;
    (!text.contains(char::is_control)).then_some(text)
}

fn verified_fields<'a>(
    report: &'a str,
    token: &str,
    now: i64,
) -> Option<BTreeMap<&'a str, &'a str>> {
    if report.len() > 2048 || token.is_empty() {
        return None;
    }
    let (body, mac) = report.rsplit_once(":mac=")?;
    let digest = Sha256::new_with_prefix(body)
        .chain_update(":")
        .chain_update(token)
        .finalize();
    if mac.len() != 64 || format!("{digest:x}") != mac {
        return None;
    }
    let mut fields = BTreeMap::new();
    for pair in body.split(':') {
        let (key, value) = pair.split_once('=')?;
        if key.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase())
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b))
            || key == "mac"
            || fields.insert(key, value).is_some()
        {
            return None;
        }
    }
    let time: i64 = fields.get("time")?.parse().ok()?;
    (time > 0 && now.abs_diff(time) <= 60).then_some(fields)
}

impl Reports {
    pub(super) fn install(command: &mut CommandBuilder) -> Self {
        let mut random = [0u8; 32];
        let mut reports = Self::default();
        // A different token is generated for every PTY. It lives only in native memory and the child environment.
        command.env_remove("OSC7577_TOKEN");
        command.env_remove("PROGRAM_RESUME_TOKEN");
        if getrandom::fill(&mut random).is_ok() {
            reports.token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random);
            command.env("OSC7577_TOKEN", &reports.token);
        }
        reports
    }

    pub(super) fn record(
        &mut self,
        report: &str,
        workspace: &Path,
        pty: &dyn MasterPty,
    ) -> Option<(bool, Option<Resume>)> {
        let fields = verified_fields(report, &self.token, chrono::Utc::now().timestamp())?;
        let pid = fields.get("pid")?.parse().ok()?;
        let time = fields.get("time")?.parse().ok()?;
        let owner = Owner::foreground(pid, pty)?;
        if self.owner.as_ref() == Some(&owner) && time < self.last_time {
            return None;
        }
        let executable = executable_path(pid)?;
        if executable.file_name() != Some(OsStr::new("codex")) {
            return None;
        }
        let prior = self
            .resume
            .take()
            .filter(|_| self.owner.as_ref() == Some(&owner) && fields.contains_key("clear"));
        self.resume = parse_resume(&fields, executable, workspace, pid);
        if let Some(resume) = &mut self.resume {
            resume.launcher = Candidate::find(&[workspace.to_owned()])
                .filter(|candidate| candidate.executable == resume.executable)
                .map(|candidate| candidate.launcher);
        }
        self.owner = Some(owner);
        self.last_time = time;
        Some((self.resume.is_some(), self.resume.clone().or(prior)))
    }

    pub(super) fn reported(&self, pty: &dyn MasterPty) -> Option<&Resume> {
        let owner = self.owner.as_ref()?;
        (Owner::foreground(owner.pid, pty).as_ref() == Some(owner))
            .then_some(self.resume.as_ref())
            .flatten()
    }

    pub(super) fn current(&self, pty: &dyn MasterPty, workspace: &Path) -> Option<Resume> {
        if let Some(owner) = &self.owner
            && Owner::foreground(owner.pid, pty).as_ref() == Some(owner)
        {
            // An explicit clear or unsupported report also takes precedence.
            return self.resume.clone();
        }

        // Before the first message Codex emits no OSC 7577. Only reopen a
        // bare foreground invocation, never a shell command or a guessed ID.
        let group = pty.process_group_leader()?;
        let (pid, executable) = foreground_codex(group, pty)?;
        let owner = Owner::foreground(pid, pty)?;
        if executable.file_name() != Some(OsStr::new("codex"))
            || executable.starts_with(workspace)
            || !bare_codex(&watch::process_argv(pid)?)
        {
            return None;
        }
        let cwd = project_path::project_directory(&watch::working_directory(pid)?).ok()?;
        let installation = Installation::read(&executable)?;
        if !cwd.starts_with(workspace) || Owner::foreground(pid, pty)? != owner {
            return None;
        }
        Some(Resume {
            id: None,
            cwd,
            executable,
            installation,
            launcher: None,
            no_daemon: false,
        })
    }
}

fn foreground_codex(group: i32, pty: &dyn MasterPty) -> Option<(i32, PathBuf)> {
    let executable = executable_path(group)?;
    if executable.file_name() == Some(OsStr::new("codex")) {
        return Some((group, executable));
    }
    // A Burim launcher keeps its lease while its Codex child uses the same PTY.
    if env::current_exe().ok()?.canonicalize().ok()? != executable {
        return None;
    }
    let tty = pty.tty_name()?;
    let tty = tty.file_name()?.to_str()?;
    watch::snapshot()
        .ok()?
        .into_iter()
        .find_map(|(process, location)| {
            (process.agent == watch::Agent::Codex && location.terminal == tty)
                .then(|| Owner::foreground(process.pid, pty))
                .flatten()?;
            Some((process.pid, executable_path(process.pid)?))
        })
}

fn bare_codex(args: &[Vec<u8>]) -> bool {
    matches!(args, [name] if Path::new(OsStr::from_bytes(name)).file_name() == Some(OsStr::new("codex")))
}

fn parse_resume(
    fields: &BTreeMap<&str, &str>,
    executable: PathBuf,
    workspace: &Path,
    pid: i32,
) -> Option<Resume> {
    if fields.contains_key("clear") || fields.get("need").is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let mut args = fields.get("argv")?.split(',').map(decode);
    if Path::new(&args.next()??) != executable || args.next()?? != "resume" {
        return None;
    }
    let id = args.next()??;
    let no_daemon = match args.next() {
        None => false,
        Some(Some(flag)) if flag == "--no-daemon" && args.next().is_none() => true,
        _ => return None,
    };
    let requested = match fields.get("cwd") {
        Some(path) => PathBuf::from(decode(path)?),
        None => watch::working_directory(pid)?,
    };
    if !requested.is_absolute() || !session_id(&id) || executable.starts_with(workspace) {
        return None;
    }
    let cwd = project_path::project_directory(&requested).ok()?;
    if !cwd.starts_with(workspace) {
        return None;
    }
    let installation = Installation::read(&executable)?;
    Some(Resume {
        id: Some(id),
        cwd,
        executable,
        installation,
        launcher: None,
        no_daemon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn launcher_switch_requires_confirmation_even_if_the_old_binary_still_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        let bin = root.join("bin");
        let old = root.join("old/codex");
        let new = root.join("new/codex");
        for directory in [
            &workspace,
            &bin,
            old.parent().unwrap(),
            new.parent().unwrap(),
        ] {
            fs::create_dir(directory).unwrap();
        }
        for binary in [&old, &new] {
            fs::write(binary, "fixture").unwrap();
            fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let launcher = bin.join("codex");
        std::os::unix::fs::symlink(&old, &launcher).unwrap();
        let resume = Resume {
            id: Some("12d88171-5094-4f38-bf17-a20e1d5bf06f".into()),
            cwd: workspace.clone(),
            installation: Installation::read(&old).unwrap(),
            executable: old,
            launcher: Some(launcher.clone()),
            no_daemon: false,
        };
        assert!(resume.command(&workspace).is_ok());
        fs::remove_file(&launcher).unwrap();
        std::os::unix::fs::symlink(&new, &launcher).unwrap();
        assert!(resume.command(&workspace).is_err());
        assert!(resume.needs_confirmation(&workspace));

        // Both the lookup directory and its resolved target must stay outside projects.
        std::os::unix::fs::symlink(&new, workspace.join("codex")).unwrap();
        let first =
            Candidate::find_in([workspace.clone(), bin.clone()], &[workspace.clone()]).unwrap();
        assert_eq!(first.executable, new);
        fs::write(&new, "updated fixture").unwrap();
        let second = Candidate::find_in([bin], &[workspace.clone()]).unwrap();
        assert!(first != second);
        assert!(
            Candidate::find_in([workspace.clone(), PathBuf::from(".")], &[workspace]).is_none()
        );
    }

    #[test]
    fn only_plain_codex_can_reopen_without_a_report() {
        assert!(bare_codex(&[b"codex".to_vec()]));
        assert!(bare_codex(&[b"/opt/homebrew/bin/codex".to_vec()]));
        assert!(!bare_codex(&[b"zsh".to_vec()]));
        for arg in ["exec", "resume", "prompt", "--no-daemon"] {
            assert!(!bare_codex(&[b"codex".to_vec(), arg.as_bytes().to_vec()]));
        }
    }

    #[test]
    fn fresh_prompt_round_trips_without_a_resume_command() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        fs::create_dir(&workspace).unwrap();
        let executable = root.join("codex");
        fs::write(&executable, "fixture").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let fresh = Resume {
            id: None,
            cwd: workspace.clone(),
            installation: Installation::read(&executable).unwrap(),
            executable: executable.clone(),
            launcher: None,
            no_daemon: false,
        };
        let mut saved = serde_json::to_value(fresh).unwrap();
        let restored: Resume = serde_json::from_value(saved.clone()).unwrap();
        let command = restored.command(&workspace).unwrap();
        assert_eq!(command.get_argv(), &[executable.as_os_str()]);
        assert_eq!(command.get_cwd(), Some(&workspace.into_os_string()));
        saved.as_object_mut().unwrap().remove("id");
        assert!(serde_json::from_value::<Resume>(saved).is_err());
    }

    #[test]
    fn accepts_only_fresh_reports_authenticated_for_this_terminal() {
        let token = "terminal-token";
        let body = "pid=42:time=200:clear=1";
        let signed = |body: &str| {
            let mac = Sha256::digest(format!("{body}:{token}"));
            format!("{body}:mac={mac:x}")
        };
        let report = signed(body);
        assert!(verified_fields(&report, token, 260).is_some());
        assert!(verified_fields(&report, token, 261).is_none());
        assert!(verified_fields(&report, "other-terminal", 200).is_none());
        assert!(verified_fields(&signed("pid=42:pid=43:time=200:clear=1"), token, 200).is_none());
        assert!(verified_fields(&report.replace("pid=42", "pid=43"), token, 200).is_none());
    }

    #[test]
    fn restores_only_the_reported_local_codex_and_validated_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let workspace = root.join("project");
        let nested = workspace.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let executable = root.join("codex");
        fs::write(&executable, "original").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let args = |id| {
            [executable.to_str().unwrap(), "resume", id, "--no-daemon"]
                .map(|value| STANDARD.encode(value))
                .join(",")
        };
        let argv = args("12d88171-5094-4f38-bf17-a20e1d5bf06f");
        let cwd = STANDARD.encode(nested.to_str().unwrap());
        let mut fields = BTreeMap::from([("argv", argv.as_str()), ("cwd", cwd.as_str())]);
        let resume = parse_resume(&fields, executable.clone(), &workspace, 42).unwrap();
        let command = resume.command(&workspace).unwrap();
        assert_eq!(
            command.get_argv()[1..],
            [
                "resume",
                "12d88171-5094-4f38-bf17-a20e1d5bf06f",
                "--no-daemon"
            ]
        );
        fields.insert("clear", "1");
        assert!(parse_resume(&fields, executable.clone(), &workspace, 42).is_none());
        fields.remove("clear");
        let injection = args("12d88171-5094-4f38-bf17-a20e1d5bf06f; id");
        fields.insert("argv", &injection);
        assert!(parse_resume(&fields, executable.clone(), &workspace, 42).is_none());
        assert!(resume.command(&nested.join("other")).is_err());
        fs::write(&executable, "replaced executable").unwrap();
        assert!(resume.command(&workspace).is_err());
    }
}
