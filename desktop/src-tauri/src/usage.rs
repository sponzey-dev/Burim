//! Only validated service windows cross into the title bar.
use crate::codex_resume::Owner;
use crate::{
    agent_launch::Agent,
    codex_resume::{Candidate, executable_path},
    codex_title,
    i18n::{Locale, Message},
    watch,
};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read},
    os::unix::net::UnixDatagram,
    path::Path,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
struct Report {
    windows: Vec<Window>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Window {
    limit: String,
    minutes: Option<u64>,
    used: Option<f64>,
    reset: Option<i64>,
}

impl Report {
    fn has_current_limit(&self, now: i64) -> bool {
        self.windows
            .iter()
            .any(|w| w.used.is_some() && w.minutes.is_some() && w.reset.is_none_or(|t| t > now))
    }

    fn add(&mut self, limit: &str, minutes: Option<u64>, percent: &Value, reset: &Value) {
        let used = percent.as_f64().filter(|n| (0.0..=100.0).contains(n));
        let reset = reset
            .as_i64()
            .filter(|t| *t > 0 && DateTime::from_timestamp(*t, 0).is_some());
        if used.is_none() && reset.is_none() {
            return;
        }
        self.windows.push(Window {
            limit: limit.into(),
            minutes: minutes.filter(|m| *m > 0),
            used,
            reset,
        });
    }
}

fn codex(input: &Value) -> Report {
    let mut report = Report::default();
    let mut add = |name: &str, bucket: &Value| {
        if name.len() > 64
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        {
            return;
        }
        for field in ["primary", "secondary"] {
            let v = &bucket[field];
            report.add(
                name,
                v["windowDurationMins"].as_u64(),
                &v["usedPercent"],
                &v["resetsAt"],
            );
        }
    };
    let default = &input["rateLimits"];
    let name = default["limitId"].as_str().unwrap_or("codex");
    let groups = input["rateLimitsByLimitId"].as_object();
    add(name, groups.and_then(|g| g.get(name)).unwrap_or(default));
    if let Some(groups) = groups {
        for (key, value) in groups {
            if key != name {
                add(key, value)
            }
        }
    }
    report
}

#[derive(Clone, Copy)]
enum DisplayMode {
    Remaining,
    Used,
}

impl DisplayMode {
    fn percent(self, used: f64, locale: Locale) -> String {
        let (value, key) = match self {
            Self::Remaining => (100.0 - used, "usage.left_percent"),
            Self::Used => (used, "usage.used_percent"),
        };
        // Avoid subtraction artifacts and never round partial usage to an endpoint.
        let rounded = format!("{value:.6}");
        let number = match rounded.trim_end_matches('0').trim_end_matches('.') {
            "0" if used > 0.0 && used < 100.0 => "<0.000001",
            "100" if used > 0.0 && used < 100.0 => ">99.999999",
            "-0" => "0",
            n => n,
        };
        Message::new(key)
            .with("n", number.to_owned())
            .render(locale)
    }
}

#[derive(Default)]
struct Service {
    report: Report,
    checked: Option<i64>,
    note: Option<&'static str>,
}

impl Service {
    fn accept(&mut self, result: Option<Report>, now: i64) {
        if let Some(mut report) = result {
            report.windows.retain(|w| w.reset.is_none_or(|t| t > now));
            self.report = report;
            self.checked = Some(now);
            self.note = self
                .report
                .windows
                .is_empty()
                .then_some("usage.unavailable");
        } else {
            self.note = Some(if self.checked.is_some() {
                "usage.stale"
            } else {
                "usage.unavailable"
            });
        }
    }
    fn expired(&self, now: i64) -> bool {
        self.report
            .windows
            .iter()
            .any(|w| w.reset.is_some_and(|t| t <= now))
    }
    fn display(&self, name: &str, locale: Locale, now: i64, mode: DisplayMode) -> (String, String) {
        let time = |t| {
            DateTime::from_timestamp(t, 0)
                .map(|d| d.with_timezone(&Local).format("%m/%d %H:%M").to_string())
                .unwrap_or_default()
        };
        let mut lines = vec![name.to_string()];
        let mut summary = None;
        for w in &self.report.windows {
            let period = match w.minutes {
                Some(m) if m % 1440 == 0 => Message::new("usage.days")
                    .with("n", (m / 1440).to_string())
                    .render(locale),
                Some(m) if m % 60 == 0 => Message::new("usage.hours")
                    .with("n", (m / 60).to_string())
                    .render(locale),
                Some(m) => Message::new("usage.minutes")
                    .with("n", m.to_string())
                    .render(locale),
                None => locale.text("usage.period_unknown").into(),
            };
            let label = if w.limit == "codex" || w.limit.is_empty() {
                period
            } else {
                format!("{} · {period}", w.limit)
            };
            let expired = w.reset.is_some_and(|t| t <= now);
            let pct = w
                .used
                .map(|p| mode.percent(p, locale))
                .unwrap_or_else(|| "—".into());
            if summary.is_none()
                && self.note.is_none()
                && !expired
                && w.used.is_some()
                && w.minutes.is_some()
            {
                summary = Some(format!("{name} {label} {pct}"));
            }
            let reset = if expired {
                locale.text("usage.expired").into()
            } else {
                w.reset
                    .map(|t| format!("{} {}", locale.text("usage.reset"), time(t)))
                    .unwrap_or_else(|| locale.text("usage.no_reset").into())
            };
            lines.push(format!(
                "{label}  {}   ·   {reset}",
                if expired { "—" } else { &pct }
            ));
        }
        if let Some(key) = self.note {
            lines.push(locale.text(key).into());
        }
        if let Some(t) = self.checked {
            lines.push(format!("{} {}", locale.text("usage.checked"), time(t)))
        }
        (
            summary.unwrap_or_else(|| format!("{name} —")),
            lines.join("\n"),
        )
    }
}

// macOS CLOCK_MONOTONIC includes sleep. Record activation at the event,
// not on the next observation, which may cross the one-minute boundary.
fn ticks() -> Duration {
    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
    }
    Duration::from_nanos(unsafe { clock_gettime_nsec_np(libc::CLOCK_MONOTONIC) })
}

static REFRESH: AtomicBool = AtomicBool::new(false);
static RETURNED: AtomicU64 = AtomicU64::new(0);

extern "C" fn refresh(returning: bool) {
    if returning {
        RETURNED.store(ticks().as_nanos() as u64, Ordering::Release);
    } else {
        REFRESH.store(true, Ordering::Release);
    }
}

#[tauri::command]
pub(super) fn refresh_agent_usage() {
    refresh(false)
}

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Fresh,
    Transient,
    Unavailable,
}

#[derive(Default)]
struct Schedule {
    started: Option<Duration>,
    finished: Option<(Duration, Outcome)>,
    requested: bool,
}

impl Schedule {
    fn start(
        &mut self,
        now: Duration,
        returned: Option<Duration>,
        requested: bool,
        expired: bool,
    ) -> bool {
        self.requested |= requested;
        if self
            .started
            .is_some_and(|start| now.saturating_sub(start) < Duration::from_secs(5))
        {
            return false;
        }
        if let Some((end, outcome)) = self.finished {
            let interval = if outcome == Outcome::Transient {
                30
            } else {
                300
            };
            let on_return =
                returned.is_some_and(|t| t.saturating_sub(end) >= Duration::from_secs(60));
            if !self.requested
                && now.saturating_sub(end) < Duration::from_secs(interval)
                && !(outcome == Outcome::Fresh && (on_return || expired))
            {
                return false;
            }
        }
        self.started = Some(now);
        self.requested = false;
        true
    }

    fn finish(&mut self, now: Duration, outcome: Outcome) {
        // Only the first transient failure in a run earns a short retry.
        let consecutive = self
            .finished
            .is_some_and(|(_, last)| last != Outcome::Fresh);
        self.finished = Some((
            now,
            if consecutive && outcome == Outcome::Transient {
                Outcome::Unavailable
            } else {
                outcome
            },
        ));
    }
}

#[derive(Clone, PartialEq)]
struct Target {
    home: PathBuf,
    candidate: Candidate,
}

impl Target {
    fn resolve(owners: &[(i32, String)], roots: &[PathBuf]) -> Option<Self> {
        let home = codex_title::codex_home().ok()?;
        let candidate = Candidate::find(roots)?;
        owners
            .iter()
            .all(|(pid, _)| {
                watch::codex_profile(*pid).as_ref() == Some(&home)
                    && executable_path(*pid).as_deref() == Some(candidate.executable())
            })
            .then_some(Self { home, candidate })
    }
}

type Sample = Result<Report, io::ErrorKind>;

#[derive(Default)]
pub(super) struct Monitor {
    claude: BTreeMap<u32, ClaudeSession>,
    active: Vec<(i32, String)>,
    target: Option<Target>,
    codex: Service,
    pending: Option<(mpsc::Sender<()>, mpsc::Receiver<Sample>)>,
    schedule: Schedule,
    last_display: Option<UsageDisplay>,
}

impl Monitor {
    fn reset_codex(&mut self) {
        self.pending = None; // Disconnect the cancellation channel, discard late replies.
        self.target = None;
        self.codex = Service::default();
        self.schedule = Schedule::default();
    }

    fn finish_codex(&mut self, result: Sample, now: i64, at: Duration) {
        use io::ErrorKind::*;
        let outcome = match &result {
            Ok(report) if report.has_current_limit(now) => Outcome::Fresh,
            Err(TimedOut | UnexpectedEof | BrokenPipe | ConnectionReset | ConnectionAborted) => {
                Outcome::Transient
            }
            _ => Outcome::Unavailable,
        };
        if outcome == Outcome::Fresh {
            self.codex.accept(result.ok(), now);
        } else {
            if self.codex.checked.is_none() {
                // Preserve partial information (e.g. reset time) without a success timestamp.
                self.codex.report = result.unwrap_or_default();
            }
            self.codex.accept(None, now);
        }
        self.schedule.finish(at, outcome);
    }

    fn observe_codex(&mut self, mut running: Vec<(i32, String)>, roots: Vec<PathBuf>, now: i64) {
        let requested = REFRESH.swap(false, Ordering::AcqRel);
        let returned = match RETURNED.swap(0, Ordering::AcqRel) {
            0 => None,
            t => Some(Duration::from_nanos(t)),
        };
        if running.is_empty() {
            self.active.clear();
            self.reset_codex();
            return;
        }
        running.sort();
        let changed = self.active != running;
        let at = ticks();
        // Consume triggers during a fetch: its result covers them all.
        let reply = if let Some((_, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(io::ErrorKind::Other)),
                Err(mpsc::TryRecvError::Empty) if !changed => return,
                Err(mpsc::TryRecvError::Empty) => None,
            }
        } else {
            None
        };
        let due = self.pending.is_none()
            && self
                .schedule
                .start(at, returned, requested, self.codex.expired(now));
        if !changed && !due && reply.is_none() {
            return;
        }
        // Check the launch identity both before querying and before publishing.
        let target = Target::resolve(&running, &roots);
        let replaced = self.target != target || !self.active.iter().any(|a| running.contains(a));
        self.active = running;
        if replaced {
            self.reset_codex();
            self.target = target;
            self.schedule.start(at, None, false, false);
        } else if let Some(result) = reply {
            self.pending = None;
            self.finish_codex(result, now, at);
            return;
        } else if !due {
            return;
        }
        let Some(Target { home, candidate }) = self.target.clone() else {
            self.finish_codex(Err(io::ErrorKind::Unsupported), now, at);
            return;
        };
        let (cancel, stop) = mpsc::channel();
        let (send, receive) = mpsc::channel();
        self.pending = Some((cancel, receive));
        if self.codex.checked.is_none() {
            self.codex.note = Some("usage.loading")
        }
        let _ = std::thread::Builder::new()
            .name("codex-usage".into())
            .spawn(move || {
                let result = if candidate.signed_by(Agent::Codex) && candidate.is_current() {
                    codex_title::limits(candidate.executable(), &home, stop)
                        .map(|data| codex(&data))
                        .map_err(|err| err.kind())
                } else {
                    Err(io::ErrorKind::Unsupported)
                };
                let _ = send.send(result);
            });
    }
}

fn claude(input: &Value) -> Report {
    let mut report = Report::default();
    for (key, minutes) in [("five_hour", 300), ("seven_day", 10080)] {
        let w = &input["rate_limits"][key];
        report.add("", Some(minutes), &w["used_percentage"], &w["resets_at"]);
    }
    report
}

// Unknown or unreadable settings must never cause a status line override.
fn status_line(path: &Path) -> Option<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(false),
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => (),
        _ => return None,
    }
    let v: Value = serde_json::from_reader(fs::File::open(path).ok()?.take(1024 * 1024)).ok()?;
    Some(v.as_object()?.contains_key("statusLine"))
}

fn existing_line(cwd: &Path, config: &Path) -> Option<bool> {
    let managed = Path::new("/Library/Application Support/ClaudeCode");
    let mut files = vec![
        config.join("settings.json"),
        managed.join("managed-settings.json"),
    ];
    for dir in cwd.ancestors() {
        files.push(dir.join(".claude/settings.json"));
        files.push(dir.join(".claude/settings.local.json"));
    }
    let policies = managed.join("managed-settings.d");
    if policies.try_exists().ok()? {
        for entry in fs::read_dir(policies).ok()? {
            let path = entry.ok()?.path();
            if path.extension().is_some_and(|e| e == "json") {
                files.push(path)
            }
        }
    }
    for file in files {
        if status_line(&file)? {
            return Some(true);
        }
    }
    Some(false)
}

#[derive(Deserialize, Serialize)]
struct Packet {
    group: i32,
    owner: Owner,
    terminal: u32,
    profile: String,
    existing: bool,
    report: Option<Report>,
}

// Send only the two allowed counters, never status-line stdin or the account.
fn send(
    runtime: &Path,
    terminal: u32,
    group: i32,
    report: Option<Report>,
    cwd: &Path,
) -> Option<bool> {
    use sha2::{Digest, Sha256};
    let config = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))?;
    if !config.is_absolute() {
        return None;
    }
    let existing = if report.is_none() {
        existing_line(cwd, &config)?
    } else {
        false
    };
    let packet = Packet {
        group,
        owner: Owner::in_group(group, group)?,
        terminal,
        profile: format!(
            "{:x}",
            Sha256::digest(config.as_os_str().as_encoded_bytes())
        ),
        existing,
        report,
    };
    let socket = UnixDatagram::unbound().ok()?;
    socket.set_nonblocking(true).ok()?;
    socket
        .send_to(&serde_json::to_vec(&packet).ok()?, runtime.join("usage"))
        .ok()?;
    Some(!existing)
}

pub(super) fn enable(runtime: &Path, terminal: u32, group: i32, cwd: &Path) -> bool {
    send(runtime, terminal, group, None, cwd) == Some(true)
}

pub(super) fn status(runtime: &Path, terminal: u32, group: i32) -> Option<()> {
    let value: Value = serde_json::from_reader(io::stdin().lock().take(1024 * 1024)).ok()?;
    send(
        runtime,
        terminal,
        group,
        Some(claude(&value)),
        Path::new(""),
    )?;
    Some(())
}

pub(super) fn socket(dir: &Path) -> Option<UnixDatagram> {
    let socket = UnixDatagram::bind(dir.join("usage")).ok()?;
    socket.set_nonblocking(true).ok()?;
    Some(socket)
}

struct ClaudeSession {
    owner: Owner,
    group: i32,
    profile: String,
    service: Service,
}

impl Monitor {
    pub(super) fn receive(&mut self, socket: Option<&UnixDatagram>) {
        let Some(socket) = socket else { return };
        let mut bytes = [0u8; 2048];
        for _ in 0..64 {
            let Ok(n) = socket.recv(&mut bytes) else {
                break;
            };
            let Ok(p) = serde_json::from_slice::<Packet>(&bytes[..n]) else {
                continue;
            };
            if Owner::in_group(p.group, p.group).as_ref() != Some(&p.owner) {
                continue;
            }
            let mut service = Service::default();
            if p.existing {
                service.note = Some("usage.existing")
            } else if let Some(report) = p.report.filter(|r| !r.windows.is_empty()) {
                service.accept(Some(report), Local::now().timestamp());
            } else {
                service.note = Some("usage.waiting")
            }
            self.claude.insert(
                p.terminal,
                ClaudeSession {
                    owner: p.owner,
                    group: p.group,
                    profile: p.profile,
                    service,
                },
            );
        }
        self.claude
            .retain(|_, s| Owner::in_group(s.group, s.group).as_ref() == Some(&s.owner));
    }
}

#[derive(Default)]
pub(super) struct Active {
    roots: Vec<PathBuf>,
    codex: Vec<(i32, String)>,
    claude: Vec<(u32, i32)>,
}

impl Active {
    pub(super) fn scan(workspaces: &crate::Workspaces) -> Self {
        let mut active = Self::default();
        for folder in workspaces.folders.values() {
            active.roots.push(folder.path.clone());
            for (&id, shell) in &folder.shells {
                let Some(agent) = &shell.agent else { continue };
                if agent.name == Agent::Codex.label() {
                    active.codex.push((agent.pid, agent.started.clone()));
                } else if agent.name == Agent::Claude.label() {
                    active
                        .claude
                        .push((id, shell.pty.process_group_leader().unwrap_or_default()));
                }
            }
        }
        active
    }
}

// Keep both views of the same sample together so a late response cannot
// undo a menu selection or trigger another provider query.
#[derive(Serialize, PartialEq)]
struct UsageDisplay {
    remaining: (String, String),
    used: (String, String),
    label: &'static str,
    choices: [&'static str; 2],
    save_error: &'static str,
}

impl UsageDisplay {
    fn new(rows: &[(String, &Service)], locale: Locale, now: i64) -> Self {
        let render = |mode| {
            let mut summary = String::new();
            let mut detail = String::new();
            for (name, service) in rows {
                let (title, body) = service.display(name, locale, now, mode);
                if !summary.is_empty() {
                    summary.push_str("   ·   ");
                    detail.push_str("\n\n");
                }
                summary.push_str(&title);
                detail.push_str(&body);
            }
            (summary, detail)
        };
        Self {
            remaining: render(DisplayMode::Remaining),
            used: render(DisplayMode::Used),
            label: locale.text("usage.mode"),
            choices: [locale.text("usage.remaining"), locale.text("usage.used")],
            save_error: locale.text("usage.save_failed"),
        }
    }
}

impl Monitor {
    pub(super) fn update(&mut self, app: &AppHandle, active: Active) {
        let locale = app.state::<crate::language::Language>().locale();
        let now = Local::now().timestamp();
        self.observe_codex(active.codex, active.roots, now);
        let mut rows = Vec::new();
        if !self.active.is_empty() {
            rows.push(("Codex".to_owned(), &self.codex))
        }
        let unknown;
        if !active.claude.is_empty() {
            let mut groups = BTreeMap::new();
            unknown = Service {
                note: Some("usage.unavailable"),
                ..Default::default()
            };
            for (id, group) in active.claude {
                if let Some(s) = self.claude.get(&id).filter(|s| s.group == group) {
                    let current = groups.entry(s.profile.as_str()).or_insert(&s.service);
                    if current.checked < s.service.checked {
                        *current = &s.service
                    }
                } else {
                    groups.insert("", &unknown);
                }
            }
            for (idx, service) in groups.values().enumerate() {
                let title = if groups.len() == 1 {
                    "Claude".into()
                } else {
                    format!("Claude {}", idx + 1)
                };
                rows.push((title, service));
            }
        }
        let pair = UsageDisplay::new(&rows, locale, now);
        if self.last_display.as_ref() == Some(&pair) {
            return;
        }
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        let Ok(json) = serde_json::to_vec(&pair) else {
            return;
        };
        let Ok(data) = std::ffi::CString::new(json) else {
            return;
        };
        self.last_display = Some(pair);
        let _ = app.run_on_main_thread(move || {
            unsafe extern "C" {
                fn burim_usage(
                    window: *mut std::ffi::c_void,
                    data: *const std::ffi::c_char,
                    refresh: extern "C" fn(bool),
                );
            }
            if let Ok(handle) = window.ns_window() {
                // AppKit synchronously copies the strings and stores a static callback.
                unsafe { burim_usage(handle, data.as_ptr(), refresh) };
            }
        });
    }
}

#[cfg(test)]
#[test]
fn closing_last_tab_discards_queued_result_and_cancels_worker() {
    let mut monitor = Monitor::default();
    monitor.active.push((12, "old".into()));
    let (cancel, stop) = mpsc::channel();
    let (send, receive) = mpsc::channel();
    monitor.pending = Some((cancel, receive));
    send.send(Ok(codex(
        &serde_json::json!({"rateLimits":{"primary":{"usedPercent":10}}}),
    )))
    .unwrap();
    monitor.observe_codex(vec![], vec![], 100);
    assert_eq!(stop.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert!(monitor.codex.report.windows.is_empty());
    assert!(monitor.pending.is_none());
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn title_bar_defaults_to_remaining_for_the_first_valid_window() {
        let mut service = Service::default();
        service.accept(
            Some(codex(&json!({"rateLimits":{
                "primary":{"usedPercent":20,"windowDurationMins":300,"resetsAt":200},
                "secondary":{"usedPercent":88,"windowDurationMins":10080}
            }}))),
            100,
        );
        let (summary, details) = service.display("Codex", Locale::Ko, 150, DisplayMode::Remaining);
        assert_eq!(summary, "Codex 5시간 80% 남음");
        assert!(details.contains("12% 남음"));
        let view = UsageDisplay::new(&[("Codex".into(), &service)], Locale::Ko, 150);
        assert_eq!(view.remaining.0, summary);
        assert_eq!(view.remaining.1, details);
        assert_eq!(view.used.0, "Codex 5시간 20% 사용");
        assert!(view.used.1.contains("88% 사용"));
        assert!(view.used.1.contains("초기화 시각 미제공"));
        assert_eq!(
            service
                .display("Codex", Locale::Ko, 200, DisplayMode::Remaining)
                .0,
            "Codex 7일 12% 남음"
        );
    }

    #[test]
    fn both_modes_preserve_boundaries_and_missing_values() {
        for (used, left) in [(0., "100"), (100., "0"), (42.5, "57.5"), (99.9, "0.1")] {
            assert_eq!(
                DisplayMode::Remaining.percent(used, Locale::En),
                format!("{left}% left")
            );
            assert_eq!(
                DisplayMode::Used.percent(used, Locale::En),
                format!("{used}% used")
            );
        }
        for n in [json!(-1), json!(101), Value::Null] {
            let mut s = Service::default();
            s.accept(
                Some(claude(
                    &json!({"rate_limits":{"five_hour":{"used_percentage":n,"resets_at":300}}}),
                )),
                100,
            );
            for mode in [DisplayMode::Used, DisplayMode::Remaining] {
                let (summary, detail) = s.display("Claude", Locale::En, 200, mode);
                assert_eq!(summary, "Claude —");
                assert!(!detail.contains('%'));
            }
        }
    }

    #[test]
    fn quota_preserves_zero_and_distinct_windows_without_duplicating_default() {
        let primary = json!({"usedPercent":0,"windowDurationMins":300,"resetsAt":1900000000});
        let bucket =
            json!({"primary":primary,"secondary":{"usedPercent":67,"windowDurationMins":10080}});
        let data = json!({"rateLimits":bucket,"rateLimitsByLimitId":{"codex":bucket,
            "other":{"primary":{"usedPercent":101,"resetsAt":1900000001}}}});
        let r = codex(&data);
        assert_eq!(r.windows.len(), 3);
        assert_eq!(r.windows[0].used, Some(0.0));
        assert_eq!(r.windows[1].reset, None);
        assert_eq!(r.windows[2].used, None);
        assert_eq!(codex(&json!({"rateLimits":bucket})).windows.len(), 2);
        assert!(codex(&json!({})).windows.is_empty());
    }
}

#[cfg(test)]
mod provider_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn claude_windows_are_independent_and_expire_without_faking_zero() {
        let data =
            json!({"rate_limits":{"seven_day":{"used_percentage":42.5,"resets_at":1900000000}}});
        let mut service = Service::default();
        service.accept(Some(claude(&data)), 1899999900);
        assert_eq!(
            service
                .display("Claude", Locale::En, 1899999999, DisplayMode::Remaining)
                .0,
            "Claude 7d 57.5% left"
        );
        assert_eq!(
            service
                .display("Claude", Locale::En, 1900000000, DisplayMode::Remaining)
                .0,
            "Claude —"
        );
        assert_eq!(
            service
                .display("Claude", Locale::En, 1899999999, DisplayMode::Used)
                .0,
            "Claude 7d 42.5% used"
        );
        service.accept(None, 1899999999);
        let (summary, last) =
            service.display("Claude", Locale::En, 1899999999, DisplayMode::Remaining);
        assert_eq!(summary, "Claude —");
        assert!(last.contains("57.5% left") && last.contains("last known"));
        assert!(
            !service
                .display("Claude", Locale::En, 1900000000, DisplayMode::Used)
                .1
                .contains('%')
        );
        assert_eq!(service.note, Some("usage.stale"));
        assert!(
            claude(&json!({"rate_limits":{"spend_limit":{"used_percentage":88}}}))
                .windows
                .is_empty()
        );
    }
    #[test]
    fn existing_or_unreadable_settings_are_never_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(status_line(&path), Some(false));
        std::fs::write(&path, b"bad").unwrap();
        assert_eq!(status_line(&path), None);
        std::fs::write(&path, br#"{"statusLine":{"command":"do not run"}}"#).unwrap();
        assert_eq!(status_line(&path), Some(true));
    }
}

#[cfg(test)]
mod refresh_tests {
    use super::*;
    fn sec(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn checked() -> Schedule {
        let mut s = Schedule::default();
        assert!(s.start(sec(0), None, false, false));
        s.finish(sec(1), Outcome::Fresh);
        s
    }

    #[test]
    fn quiet_period_and_window_returns_use_completion_time() {
        let mut s = checked();
        // An activation at 59s may reach the monitor after the 60s boundary.
        assert!(!s.start(sec(61), Some(sec(60)), false, false));
        assert!(!s.start(sec(300), None, false, false));
        assert!(s.start(sec(301), None, false, false));
        let mut s = checked();
        assert!(s.start(sec(61), Some(sec(61)), false, false));
        s.finish(sec(65), Outcome::Fresh);
        assert!(!s.start(sec(301), None, false, false));
        assert!(s.start(sec(365), None, false, false));
    }

    #[test]
    fn explicit_requests_reset_periods_and_coalesce_with_expiry() {
        let mut s = checked();
        assert!(s.start(sec(241), None, true, false));
        s.finish(sec(241), Outcome::Fresh);
        assert!(!s.start(sec(301), None, false, false));
        assert!(s.start(sec(541), Some(sec(541)), true, true));
        s.finish(sec(542), Outcome::Fresh);
        assert!(!s.start(sec(547), None, false, false));
        assert!(s.start(sec(548), None, false, true));
        s.finish(sec(549), Outcome::Fresh);
        assert!(!s.start(sec(552), None, true, false));
        assert!(s.start(sec(553), None, false, false));
        s.finish(sec(555), Outcome::Fresh);
        assert!(s.start(sec(5000), Some(sec(5000)), false, false));
        s.finish(sec(5001), Outcome::Fresh);
        assert!(!s.start(sec(5010), None, false, false));
    }

    #[test]
    fn transient_failure_retries_only_once_even_with_expiry_and_focus() {
        let mut s = checked();
        assert!(s.start(sec(301), None, false, false));
        s.finish(sec(311), Outcome::Transient);
        for t in [311, 340] {
            assert!(!s.start(sec(t), Some(sec(t)), false, true));
        }
        assert!(s.start(sec(341), None, false, false));
        s.finish(sec(344), Outcome::Transient);
        for t in [374, 643] {
            assert!(!s.start(sec(t), Some(sec(t)), false, true));
        }
        assert!(s.start(sec(644), None, false, false));
        s.finish(sec(645), Outcome::Transient);
        assert!(!s.start(sec(675), None, false, false));
        assert!(s.start(sec(676), None, true, false));
        s.finish(sec(677), Outcome::Fresh);
        assert!(s.start(sec(700), None, true, false));
        s.finish(sec(701), Outcome::Transient);
        assert!(s.start(sec(731), None, false, false));
    }

    #[test]
    fn explicit_success_supersedes_retry_and_missing_limits_do_not_retry() {
        let mut s = checked();
        assert!(s.start(sec(5), None, true, false));
        s.finish(sec(6), Outcome::Transient);
        assert!(s.start(sec(12), None, true, false));
        s.finish(sec(13), Outcome::Fresh);
        assert!(!s.start(sec(36), None, false, false));
        assert!(s.start(sec(39), None, true, false));
        s.finish(sec(40), Outcome::Unavailable);
        assert!(!s.start(sec(70), None, false, false));
        assert!(!s.start(sec(180), Some(sec(180)), false, false));
        assert!(s.start(sec(340), None, false, false));
    }

    fn sample(used: u8) -> Report {
        codex(&serde_json::json!({"rateLimits":{"primary":{
            "usedPercent":used,"windowDurationMins":300,"resetsAt":200
        }}}))
    }

    #[test]
    fn only_transport_errors_get_a_short_retry() {
        use io::ErrorKind::*;
        for error in [
            TimedOut,
            UnexpectedEof,
            BrokenPipe,
            ConnectionReset,
            ConnectionAborted,
            Interrupted,
            Unsupported,
            InvalidData,
            PermissionDenied,
            Other,
        ] {
            let mut m = Monitor::default();
            m.finish_codex(Err(error), 100, sec(10));
            assert_eq!(m.codex.checked, None);
            assert_eq!(
                m.codex
                    .display("Codex", Locale::En, 100, DisplayMode::Used)
                    .0,
                "Codex —"
            );
            assert!(!m.schedule.start(sec(39), None, false, false));
            assert_eq!(
                m.schedule.start(sec(40), None, false, false),
                matches!(
                    error,
                    TimedOut | UnexpectedEof | BrokenPipe | ConnectionReset | ConnectionAborted
                )
            );
        }
        for report in [Report::default(), sample(101), sample(20)] {
            let mut m = Monitor::default();
            m.finish_codex(Ok(report), 200, sec(10));
            assert_eq!(m.codex.checked, None);
            assert!(!m.schedule.start(sec(40), None, false, false));
        }
    }

    #[test]
    fn failed_samples_preserve_last_check_but_never_show_expired_percentages() {
        let mut m = Monitor::default();
        m.finish_codex(Ok(sample(20)), 100, sec(1));
        m.finish_codex(Err(io::ErrorKind::TimedOut), 150, sec(51));
        m.finish_codex(Ok(Report::default()), 180, sec(81));
        assert_eq!(m.codex.checked, Some(100));
        for mode in [DisplayMode::Used, DisplayMode::Remaining] {
            let (title, detail) = m.codex.display("Codex", Locale::En, 199, mode);
            assert_eq!(title, "Codex —");
            assert!(
                detail.contains("last known") && detail.contains(&mode.percent(20., Locale::En))
            );
            assert!(
                !m.codex
                    .display("Codex", Locale::En, 200, mode)
                    .1
                    .contains('%')
            );
        }
        m.finish_codex(Ok(sample(35)), 199, sec(100));
        assert_eq!(m.codex.checked, Some(199));
        assert_eq!(m.codex.note, None);
        assert_eq!(
            m.codex
                .display("Codex", Locale::En, 199, DisplayMode::Used)
                .0,
            "Codex 5h 35% used"
        );
    }

    #[test]
    fn slow_query_absorbs_signals_and_replacement_drops_late_reply() {
        let mut m = Monitor::default();
        m.active = vec![(0, "previous".into())];
        let (cancel, stop) = mpsc::channel();
        let (send, receive) = mpsc::channel();
        m.pending = Some((cancel, receive));
        m.schedule = checked();
        for _ in 0..3 {
            refresh(false);
            refresh(true);
            m.observe_codex(m.active.clone(), vec![], 190);
            assert!(m.pending.is_some() && !m.schedule.requested);
            assert_eq!(stop.try_recv(), Err(mpsc::TryRecvError::Empty));
        }
        send.send(Ok(sample(35))).unwrap();
        m.observe_codex(vec![(0, "new".into())], vec![], 191);
        assert_eq!(stop.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert!(m.pending.is_none() && m.codex.checked.is_none());
        assert!(m.codex.report.windows.is_empty());
    }
}
