use std::collections::BTreeMap;
use std::io::{self, Write};
use std::mem::{MaybeUninit, size_of};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ProcessId {
    pub(crate) pid: i32,
    pub(crate) started: String,
    pub(crate) agent: Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Agent {
    Codex,
    Claude,
}

impl Agent {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Process {
    pub(crate) terminal: String,
    pub(crate) directory: Option<PathBuf>,
}

pub(crate) type Snapshot = BTreeMap<ProcessId, Process>;

#[derive(Default, PartialEq)]
pub(crate) enum ScanStatus {
    #[default]
    Checking,
    Ready,
    Unavailable(String),
}

#[derive(Default)]
pub(crate) struct Observation {
    pub(crate) running: Snapshot,
    pub(crate) ended: Snapshot,
    pub(crate) status: ScanStatus,
}

impl Observation {
    pub(crate) fn update(&mut self, result: Result<Snapshot, String>) -> bool {
        let current = match result {
            Ok(current) => current,
            Err(error) => {
                let status = ScanStatus::Unavailable(error);
                let changed = self.status != status;
                self.status = status;
                return changed;
            }
        };
        let changed = self.status != ScanStatus::Ready || self.running != current;
        self.status = ScanStatus::Ready;
        if changed {
            self.ended.retain(|id, _| !current.contains_key(id));
            for (id, process) in std::mem::replace(&mut self.running, current) {
                if !self.running.contains_key(&id) {
                    self.ended.insert(id, process);
                }
            }
        }
        changed
    }
}

pub(crate) fn folder_for<'a, Id>(
    process: &Process,
    folders: impl IntoIterator<Item = (Id, &'a Path)>,
) -> Option<Id> {
    let directory = process.directory.as_deref()?;
    folders
        .into_iter()
        .filter(|(_, folder)| directory.starts_with(folder))
        .max_by_key(|(_, folder)| folder.components().count())
        .map(|(id, _)| id)
}

pub(crate) fn observe(mut poll: impl FnMut() -> bool + Send + 'static) -> Sender<()> {
    let (stop, stopped) = mpsc::channel();
    thread::spawn(move || {
        while poll() {
            if stopped.recv_timeout(Duration::from_secs(1)) != Err(mpsc::RecvTimeoutError::Timeout)
            {
                break;
            }
        }
    });
    stop
}

pub fn run() -> Result<(), String> {
    let mut previous = Snapshot::new();
    let mut output = io::stdout().lock();
    writeln!(output, "Watching terminal agents. Press Ctrl+C to stop.")
        .map_err(|error| error.to_string())?;
    loop {
        let current = snapshot()?;
        write_changes(&mut output, &previous, &current).map_err(|error| error.to_string())?;
        output.flush().map_err(|error| error.to_string())?;
        previous = current;
        thread::sleep(Duration::from_secs(1));
    }
}

pub(crate) fn snapshot() -> Result<Snapshot, String> {
    // getuid takes no pointer arguments and cannot fail.
    let user_id = unsafe { libc::getuid() }.to_string();
    let scan = Command::new("/bin/ps")
        .args([
            "-wwx",
            "-U",
            &user_id,
            "-o",
            "pid=,tty=,state=,lstart=,ucomm=",
        ])
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| format!("inspect terminal processes: {error}"))?;
    if !scan.status.success() {
        return Err(format!("inspect terminal processes: {}", scan.status));
    }
    Ok(String::from_utf8_lossy(&scan.stdout)
        .lines()
        .filter_map(|line| parse_row(line, process_argv))
        .map(|(id, terminal)| {
            let directory = working_directory(id.pid);
            (
                id,
                Process {
                    terminal,
                    directory,
                },
            )
        })
        .collect())
}

fn parse_row(
    line: &str,
    argv: impl FnOnce(i32) -> Option<Vec<Vec<u8>>>,
) -> Option<(ProcessId, String)> {
    let mut fields = line.split_ascii_whitespace();
    let pid: i32 = fields.next()?.parse().ok()?;
    let terminal = fields.next()?;
    if terminal == "??" || fields.next()?.starts_with('Z') {
        return None;
    }
    let started = fields.by_ref().take(5).collect::<Vec<_>>().join(" ");
    let name = fields.next()?;
    if !matches!(name, "codex" | "claude") && !versioned_claude_name(name) {
        return None;
    }
    let args = argv(pid)?;
    let binary = Path::new(std::ffi::OsStr::from_bytes(args.first()?))
        .file_name()?
        .as_bytes();
    let agent = match (name, binary) {
        ("codex", b"codex") => Agent::Codex,
        ("claude", b"claude") => Agent::Claude,
        (_, b"claude") if versioned_claude_name(name) => Agent::Claude,
        (name, _)
            if versioned_claude_name(name)
                && args[0]
                    .windows(b"/claude/versions/".len())
                    .any(|part| part == b"/claude/versions/") =>
        {
            Agent::Claude
        }
        _ => return None,
    };
    let mode = args.get(1).map(Vec::as_slice);
    if agent == Agent::Codex
        && matches!(
            mode,
            Some(b"app-server" | b"mcp-server" | b"exec" | b"e" | b"review")
        )
    {
        return None;
    }
    Some((
        ProcessId {
            pid,
            started,
            agent,
        },
        terminal.to_owned(),
    ))
}

fn versioned_claude_name(name: &str) -> bool {
    name.split('.').count() == 3
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn process_args(pid: i32) -> Option<(usize, Vec<u8>)> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut length = 0;
    // Ask the kernel for its buffer size before passing a writable allocation.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    let mut buffer = vec![0u8; length];
    // The allocation has length bytes and sysctl updates length to bytes written.
    if unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    buffer.truncate(length);
    let argc = i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?);
    if argc < 1 {
        return None;
    }
    Some((argc as usize, buffer))
}

fn arg_bytes(buffer: &[u8]) -> Option<&[u8]> {
    let body = buffer.get(4..)?;
    let executable_end = body.iter().position(|&byte| byte == 0)?;
    let argv = body.get(executable_end + 1..)?;
    let argv = argv.get(argv.iter().position(|&byte| byte != 0)?..)?;
    Some(argv)
}

// Only the active Codex process needs a profile check. Never return or
// retain any other environment variables.
#[allow(dead_code)]
pub(crate) fn codex_profile(pid: i32) -> Option<PathBuf> {
    let (argc, buffer) = process_args(pid)?;
    let mut home = None;
    for field in arg_bytes(&buffer)?.split(|&b| b == 0).skip(argc) {
        if let Some(value) = field.strip_prefix(b"CODEX_HOME=") {
            return Path::new(std::ffi::OsStr::from_bytes(value))
                .canonicalize()
                .ok();
        }
        if let Some(value) = field.strip_prefix(b"HOME=") {
            home = Some(Path::new(std::ffi::OsStr::from_bytes(value)));
        }
    }
    home?.join(".codex").canonicalize().ok()
}

// Only return a positional resume ID for a plain Codex resume invocation.
#[allow(dead_code)]
pub(crate) fn codex_resume_args(pid: i32) -> Option<(String, bool)> {
    let (argc, buffer) = process_args(pid)?;
    if !matches!(argc, 3 | 4) {
        return None;
    }
    let mut args = arg_bytes(&buffer)?.split(|&b| b == 0).skip(1);
    if args.next()? != b"resume" {
        return None;
    }
    let id = std::str::from_utf8(args.next()?).ok()?;
    if id.len() != 36 || (argc == 4 && args.next()? != b"--no-daemon") {
        return None;
    }
    Some((id.to_owned(), argc == 4))
}

pub(crate) fn process_argv(pid: i32) -> Option<Vec<Vec<u8>>> {
    let (argc, buffer) = process_args(pid)?;
    let argv = arg_bytes(&buffer)?;
    // Only inspect argv[0] and argv[1].
    Some(
        argv.split(|&byte| byte == 0)
            .take(argc.min(2))
            .map(<[u8]>::to_vec)
            .collect(),
    )
}

pub(crate) fn working_directory(pid: i32) -> Option<PathBuf> {
    let mut info = MaybeUninit::<libc::proc_vnodepathinfo>::uninit();
    let len = size_of::<libc::proc_vnodepathinfo>();
    // proc_pidinfo initializes the structure when it returns its full size.
    let actual = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            len as i32,
        )
    };
    if actual != len as i32 {
        return None;
    }
    // The kernel returned a complete structure.
    let info = unsafe { info.assume_init() };
    let path: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .iter()
        .flatten()
        .copied()
        .take_while(|&byte| byte != 0)
        .map(|byte| byte as u8)
        .collect();
    (!path.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&path)))
}

fn write_changes(
    output: &mut impl Write,
    previous: &Snapshot,
    current: &Snapshot,
) -> io::Result<()> {
    for (id, process) in previous {
        if !current.contains_key(id) {
            write_process(output, "ended", id, process)?;
        }
    }
    for (id, process) in current {
        if previous.get(id) != Some(process) {
            write_process(output, "running", id, process)?;
        }
    }
    Ok(())
}

fn write_process(
    output: &mut impl Write,
    state: &str,
    id: &ProcessId,
    process: &Process,
) -> io::Result<()> {
    let directory = process.directory.as_deref().map(|directory| {
        directory
            .to_string_lossy()
            .chars()
            .flat_map(|ch| {
                if ch.is_control() {
                    ch.escape_default().to_string().chars().collect::<Vec<_>>()
                } else {
                    vec![ch]
                }
            })
            .collect::<String>()
    });
    writeln!(
        output,
        "{state}\t{}\tpid={}\ttty={}\tcwd={}",
        id.agent.label(),
        id.pid,
        process.terminal,
        directory.as_deref().unwrap_or("?")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_terminal_clis_without_mistaking_daemon_or_zombie_for_them() {
        let args = |_: i32| Some(vec![b"codex".to_vec()]);
        let codex = "42 ttys001 S+ Tue Dec 1 12:00:01 2026 codex";
        assert_eq!(parse_row(codex, args).unwrap().0.agent, Agent::Codex);
        assert!(
            parse_row(codex, |_| Some(vec![
                b"codex".to_vec(),
                b"app-server".to_vec()
            ]))
            .is_none()
        );
        assert!(parse_row(&codex.replace("ttys001", "??"), args).is_none());
        assert!(parse_row(&codex.replace("S+", "Z+"), args).is_none());
        let claude = "43 ttys002 S+ Tue Dec 1 12:00:01 2026 2.1.99";
        assert_eq!(
            parse_row(claude, |_| Some(vec![b"claude".to_vec()]))
                .unwrap()
                .0
                .agent,
            Agent::Claude
        );
    }

    #[test]
    fn identical_folders_and_reused_pids_get_independent_events() {
        let process = || Process {
            terminal: "ttys001".to_owned(),
            directory: Some("/same".into()),
        };
        let codex = ProcessId {
            pid: 42,
            started: "first".into(),
            agent: Agent::Codex,
        };
        let claude = ProcessId {
            pid: 43,
            started: "first".into(),
            agent: Agent::Claude,
        };
        let reused = ProcessId {
            started: "later".into(),
            ..codex.clone()
        };
        let old = Snapshot::from([(codex, process()), (claude.clone(), process())]);
        let new = Snapshot::from([(claude, process()), (reused, process())]);
        let mut events = Vec::new();
        write_changes(&mut events, &old, &new).unwrap();
        assert_eq!(
            String::from_utf8(events).unwrap(),
            "ended\tCodex\tpid=42\ttty=ttys001\tcwd=/same\nrunning\tCodex\tpid=42\ttty=ttys001\tcwd=/same\n"
        );
    }
}
