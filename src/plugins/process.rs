use super::registry::{Entry, Result};
use crate::i18n::Message;
use serde::Deserialize;
use serde_json::json;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthStr;

const OUTPUT_LIMIT: usize = 4096;
const DEADLINE: Duration = Duration::from_secs(2);
#[derive(Deserialize)]
struct Reply {
    prefix: String,
}

pub(super) struct Job {
    child: Child,
    output: UnixStream,
    bytes: Vec<u8>,
    deadline: Instant,
    reaped: bool,
}
impl Job {
    pub fn start(entry: &Entry, project: &Path, kind: &str) -> Result<Self> {
        let program = entry.verify()?;
        let input = serde_json::to_vec(
            &json!({"version":1,"hook":"alert-title","project":project,"kind":kind}),
        )?;
        let (mut writer, stdin) = UnixStream::pair()?;
        writer.write_all(&input)?;
        writer.shutdown(Shutdown::Write)?;
        let (output, stdout) = UnixStream::pair()?;
        output.set_nonblocking(true)?;
        let child = Command::new(program)
            .current_dir(&entry.root)
            .process_group(0)
            .stdin(Stdio::from(OwnedFd::from(stdin)))
            .stdout(Stdio::from(OwnedFd::from(stdout)))
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            child,
            output,
            bytes: vec![],
            deadline: Instant::now() + DEADLINE,
            reaped: false,
        })
    }
    pub fn poll(&mut self) -> Result<Option<String>> {
        let mut buf = [0u8; 1024];
        let eof = loop {
            match self.output.read(&mut buf) {
                Ok(0) => break true,
                Ok(n) => {
                    if self.bytes.len() + n > OUTPUT_LIMIT {
                        return Err(Message::new("plugins.output_limit").into());
                    }
                    self.bytes.extend_from_slice(&buf[..n])
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break false,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        };
        if eof && let Some(status) = self.child.try_wait()? {
            self.reaped = true;
            if !status.success() {
                return Err(Message::new("plugins.exit_status")
                    .with("status", status.to_string())
                    .into());
            }
            {
                let reply: Reply = serde_json::from_slice(&self.bytes).map_err(|error| {
                    Message::new("plugins.invalid_output").with("detail", error.to_string())
                })?;
                if reply.prefix.width() > 24 {
                    return Err(Message::new("plugins.prefix_width").into());
                }
                if reply
                    .prefix
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                    || reply.prefix.trim() != reply.prefix
                {
                    return Err(Message::new("plugins.prefix_line").into());
                }
                return Ok(Some(reply.prefix));
            }
        }
        if Instant::now() >= self.deadline {
            return Err(Message::new("plugins.timeout").into());
        }
        Ok(None)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        // Children run in their own process group. Stop any helpers retaining the output stream too.
        #[cfg(target_os = "macos")]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
