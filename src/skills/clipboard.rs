use super::disk::Disk;
use std::{
    io::Write,
    process::{Command, Stdio},
};

pub fn copy_text(text: &str) -> Disk<()> {
    let mut clipboard = Command::new("/usr/bin/pbcopy")
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::piped())
        .spawn()?;
    let write = clipboard
        .stdin
        .take()
        .expect("pbcopy stdin is piped")
        .write_all(text.as_bytes());
    let status = clipboard.wait()?;
    write?;
    if !status.success() {
        return Err("Cannot copy invocation.".into());
    }
    Ok(())
}
