use crate::session::Event;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{io, os::unix::net::UnixStream};
use tungstenite::{Error, Message, client};

pub struct Connection {
    messages: Option<Sender<Value>>,
    worker: Option<JoinHandle<()>>,
}

impl Connection {
    pub fn open(executable: &Path, events: Sender<Event>) -> Result<Self, String> {
        let path = daemon_socket(executable)?;
        let stream = UnixStream::connect(&path).map_err(|error| {
            format!("connect to local Codex socket {}: {error}", path.display())
        })?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(5))))
            .map_err(|error| error.to_string())?;
        let (mut socket, _) = client("ws://localhost/", stream)
            .map_err(|error| format!("initialize local Codex WebSocket: {error}"))?;
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(70)))
            .map_err(|error| error.to_string())?;
        let (messages, outgoing) = mpsc::channel::<Value>();
        let worker = thread::spawn(move || {
            let result = (|| {
                loop {
                    loop {
                        match outgoing.try_recv() {
                            Ok(value) => socket.send(Message::Text(value.to_string().into()))?,
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                let _ = socket.close(None);
                                return Ok(());
                            }
                        }
                    }
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            let parsed = serde_json::from_str(text.as_str())?;
                            if events.send(Event::Server(parsed)).is_err() {
                                return Ok(());
                            }
                        }
                        Ok(Message::Close(_)) | Err(Error::ConnectionClosed) => return Ok(()),
                        Ok(Message::Ping(_)) => socket.flush()?,
                        Ok(_) => {}
                        Err(Error::Io(error))
                            if matches!(
                                error.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                            ) => {}
                        Err(error) => return Err(Box::<dyn std::error::Error>::from(error)),
                    }
                }
            })();
            let _ = events.send(Event::ServerClosed(
                result.map_err(|error| error.to_string().into()),
            ));
        });
        Ok(Self {
            messages: Some(messages),
            worker: Some(worker),
        })
    }

    pub fn send(&self, value: Value) -> Result<(), String> {
        self.messages
            .as_ref()
            .expect("open connection")
            .send(value)
            .map_err(|_| "local Codex connection closed".into())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.messages.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn daemon_socket(executable: &Path) -> Result<PathBuf, String> {
    let output = Command::new(executable)
        .args(["app-server", "daemon", "version"])
        .output()
        .map_err(|error| {
            format!(
                "locate the local Codex daemon with {}: {error}",
                executable.display()
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "locate the local Codex daemon: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let info: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("read local Codex daemon status: {error}"))?;
    if info["status"] != "running" {
        return Err("no running local Codex daemon is available".into());
    }
    info["socketPath"]
        .as_str()
        .filter(|path| Path::new(path).is_absolute())
        .map(PathBuf::from)
        .ok_or_else(|| "running Codex daemon did not report its local socket".into())
}
