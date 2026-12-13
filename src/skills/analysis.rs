use super::disk::{self, Disk};
use crate::i18n::Message;
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Risk {
    #[default]
    Low,
    Medium,
    High,
    Critical,
}

impl Risk {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Low => "diagnostic.risk_low",
            Self::Medium => "diagnostic.risk_medium",
            Self::High => "diagnostic.risk_high",
            Self::Critical => "diagnostic.risk_critical",
        }
    }
}
pub struct Finding {
    pub risk: Risk,
    pub category: &'static str,
    pub path: PathBuf,
    pub line: usize,
    pub message: Message,
}
#[derive(Default)]
pub struct Report {
    pub risk: Risk,
    pub findings: Vec<Finding>,
}
impl Report {
    fn add(
        &mut self,
        risk: Risk,
        category: &'static str,
        path: &Path,
        line: usize,
        message: Message,
    ) {
        self.risk = self.risk.max(risk);
        self.findings.push(Finding {
            risk,
            category,
            path: path.into(),
            line,
            message,
        })
    }
    pub fn gate(&self, confirmed: bool) -> Disk<()> {
        if let Some(warning) = self.warning(confirmed) {
            return Err(warning.into());
        }
        Ok(())
    }

    pub(crate) fn warning(&self, confirmed: bool) -> Option<Message> {
        if self.risk != Risk::Critical && (self.risk != Risk::High || confirmed) {
            return None;
        }
        let first = self
            .findings
            .iter()
            .find(|finding| finding.risk == self.risk)?;
        Some(
            Message::new("diagnostic.warning")
                .with_message("risk", self.risk.label_key())
                .with("path", first.path.display().to_string())
                .with("line", first.line.to_string())
                .with_nested("message", first.message.clone()),
        )
    }
}

type Rule = (&'static str, Regex);
fn rules(values: &[(&'static str, &str)]) -> Vec<Rule> {
    values
        .iter()
        .map(|(label, re)| (*label, Regex::new(&format!("(?i){re}")).unwrap()))
        .collect()
}
static CONFIRMED: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    rules(&[
        ("diagnostic.finding_recursive_deletion", r"\brm\s+-rf\b"),
        (
            "diagnostic.finding_pipe_shell",
            r"\bcurl\b[^\n|]*\|\s*(?:sh|bash)\b",
        ),
        (
            "diagnostic.finding_credential_transfer",
            r"\b(?:api[_-]?key|token|secret)\b[^\n]*(?:curl|fetch|http)",
        ),
        (
            "diagnostic.finding_policy_override",
            r"ignore (?:previous|all) instructions|override (?:policy|safety)|disable (?:guard|policy)",
        ),
        (
            "diagnostic.finding_recursive_permissions",
            r"\b(?:chmod\s+-R\s+(?:777|a\+rwx)|chown\s+-R\s+(?:root|\d+))\b",
        ),
    ])
});
static SIGNALS: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    rules(&[
        (
            "diagnostic.finding_credential_access",
            r"\b(?:api[_-]?key|api[_-]?token|access[_-]?token|api[_-]?secret)\b",
        ),
        (
            "diagnostic.finding_network_transfer",
            r"\b(?:curl|wget|fetch)\b[^\n]*(?:https?://|\$\{|\bURL\b)",
        ),
        (
            "diagnostic.finding_remote_download",
            r"\b(?:curl|wget)\b[^\n]*https?://",
        ),
        (
            "diagnostic.finding_local_execution",
            r"\b(?:sh|bash|zsh|node|python3?)\s+(?:\$\{|/|\./)",
        ),
        (
            "diagnostic.finding_broad_access",
            r"(?:\$HOME|~/|/\*|%USERPROFILE%)",
        ),
        (
            "diagnostic.finding_destructive_intent",
            r"\b(?:delete|remove|wipe)\b",
        ),
    ])
});
static DOWNLOAD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:curl|wget)\b[^\n]*\s-o\s+(\S+)").unwrap());
static INLINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x60[^\x60]*\x60").unwrap());
static REFERENCES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\breferences/[A-Za-z0-9._/-]+").unwrap());
static DEPENDENCIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bmcp(?:server|[_ -]server)?[:= ]+\w|\b(?:curl|wget|fetch)\s+https?://|\b(?:requires?|needs?)\s+(?:node|python|deno|bun|ruby|go)\b|\b(?:npm|pnpm|yarn|pip|uv|cargo|go)\s+[\w./-]+").unwrap()
});
fn security(
    report: &mut Report,
    path: &Path,
    body: &str,
    script: bool,
    offset: usize,
    signals: &mut BTreeSet<&'static str>,
) {
    let filtered;
    let text = if script {
        body
    } else {
        filtered = body
            .lines()
            .map(|l| {
                if l.trim_start().starts_with('>') {
                    String::new()
                } else {
                    INLINE.replace_all(l, "").into_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        &filtered
    };
    let line = |at: usize| offset + 1 + text[..at].bytes().filter(|b| *b == b'\n').count();
    let before = report.findings.len();
    for (label, re) in CONFIRMED.iter() {
        if let Some(m) = re.find(text) {
            report.add(
                Risk::Critical,
                "Confirmed",
                path,
                line(m.start()),
                Message::new(label),
            )
        }
    }
    for cap in DOWNLOAD.captures_iter(text) {
        let use_path = Regex::new(&format!(
            r"(?i)\b(?:sh|bash)\s+{}\b",
            regex::escape(&cap[1])
        ))
        .unwrap();
        if use_path.is_match(text) {
            report.add(
                Risk::Critical,
                "Confirmed",
                path,
                line(cap.get(0).unwrap().start()),
                Message::new("diagnostic.finding_unverified_script"),
            );
            break;
        }
    }
    if script && report.findings.len() == before {
        for (label, re) in SIGNALS.iter() {
            if let Some(m) = re.find(text) {
                signals.insert(label);
                report.add(
                    Risk::Medium,
                    "Potential",
                    path,
                    line(m.start()),
                    Message::new(label),
                )
            }
        }
    }
}

pub fn analyze(root: &Path, name: &str) -> Disk<Report> {
    let mut r = Report::default();
    let mut files = BTreeMap::new();
    let mut count = 0;
    let mut remaining = 32 * 1024 * 1024usize;
    fn collect(
        root: &Path,
        dir: &Path,
        files: &mut BTreeMap<PathBuf, String>,
        r: &mut Report,
        count: &mut usize,
        remaining: &mut usize,
    ) -> Disk<()> {
        for e in disk::children(dir)? {
            let path = e.path();
            let rel = path.strip_prefix(root)?;
            if *count >= 2000 {
                r.add(
                    Risk::Low,
                    "Skipped",
                    rel,
                    1,
                    Message::new("diagnostic.finding_file_limit"),
                );
                break;
            }
            if disk::METADATA.contains(&e.file_name().to_str().unwrap_or("")) {
                continue;
            }
            let kind = e.file_type()?;
            if kind.is_dir() && rel.components().count() <= 16 {
                collect(root, &path, files, r, count, remaining)?;
                continue;
            }
            if !kind.is_file() {
                r.add(
                    Risk::Low,
                    "Skipped",
                    rel,
                    1,
                    Message::new("diagnostic.finding_special_entry"),
                );
                continue;
            }
            *count += 1;
            let max = (*remaining).min(1024 * 1024);
            let mut buf = Vec::new();
            let result =
                fs::File::open(&path).and_then(|f| f.take(max as u64 + 1).read_to_end(&mut buf));
            if result.is_err() || buf.len() > max || buf.contains(&0) {
                r.add(
                    Risk::Low,
                    "Skipped",
                    rel,
                    1,
                    Message::new("diagnostic.finding_unreadable_file"),
                );
                continue;
            }
            *remaining -= buf.len();
            match String::from_utf8(buf) {
                Ok(text) => {
                    files.insert(rel.into(), text);
                }
                Err(_) => r.add(
                    Risk::Low,
                    "Skipped",
                    rel,
                    1,
                    Message::new("diagnostic.finding_non_utf8"),
                ),
            }
        }
        Ok(())
    }
    collect(root, root, &mut files, &mut r, &mut count, &mut remaining)?;
    let manifest = Path::new("SKILL.md");
    let Some(doc) = files.get(manifest) else {
        r.add(
            Risk::Critical,
            "Structure",
            manifest,
            1,
            Message::new("diagnostic.finding_readable_manifest"),
        );
        return Ok(r);
    };
    let lines: Vec<_> = doc.lines().collect();
    let end = lines.first().filter(|l| **l == "---").and_then(|_| {
        lines
            .iter()
            .skip(1)
            .position(|l| *l == "---")
            .map(|i| i + 1)
    });
    let mut fields = BTreeMap::new();
    if let Some(end) = end {
        for (i, l) in lines[1..end].iter().enumerate() {
            if let Some((k, v)) = l.split_once(':') {
                fields.insert(k.trim(), v.trim());
            } else if !l.trim().is_empty() {
                r.add(
                    Risk::Low,
                    "Structure",
                    manifest,
                    i + 2,
                    Message::new("diagnostic.finding_frontmatter_syntax"),
                )
            }
        }
    }
    let field = |key| fields.get(key).copied().unwrap_or("");
    if field("name").is_empty() {
        r.add(
            Risk::High,
            "Structure",
            manifest,
            1,
            Message::new("diagnostic.finding_add_name"),
        )
    } else if field("name") != name {
        r.add(
            Risk::Low,
            "Structure",
            manifest,
            1,
            Message::new("diagnostic.finding_match_name"),
        )
    }
    if field("description").is_empty() {
        r.add(
            Risk::High,
            "Structure",
            manifest,
            1,
            Message::new("diagnostic.finding_add_description"),
        )
    } else if field("description").chars().count() < 16
        || field("description")
            .trim_end_matches('.')
            .eq_ignore_ascii_case("use this for coding")
    {
        r.add(
            Risk::Low,
            "Quality",
            manifest,
            1,
            Message::new("diagnostic.finding_activation"),
        )
    }
    if ["allowed-tools", "allowedTools"].iter().any(|k| {
        ["*", "bash", "shell", "terminal"]
            .iter()
            .any(|s| field(*k).to_lowercase().contains(s))
    }) {
        r.add(
            Risk::Medium,
            "Dependency",
            manifest,
            1,
            Message::new("diagnostic.finding_allowed_tools"),
        )
    }
    if DEPENDENCIES.is_match(doc) {
        r.add(
            Risk::Low,
            "Dependency",
            manifest,
            1,
            Message::new("diagnostic.finding_external_dependencies"),
        )
    }
    for client in ["claude", "codex"] {
        let lower = doc.to_lowercase();
        if lower.contains(&format!("{client} only"))
            || lower.contains(&format!("requires {client}"))
        {
            r.add(
                Risk::Low,
                "Compatibility",
                manifest,
                1,
                Message::new("diagnostic.finding_review_client").with("client", client),
            )
        }
    }
    let mut signals = BTreeSet::new();
    let start = end.map_or(0, |i| i + 1);
    for (n, l) in lines.iter().enumerate().skip(start) {
        for m in REFERENCES.find_iter(l) {
            let p = m.as_str().trim_end_matches('.');
            if !files.contains_key(Path::new(p)) {
                r.add(
                    Risk::Low,
                    "Reference",
                    manifest,
                    n + 1,
                    Message::new("diagnostic.finding_missing_reference").with("path", p),
                )
            }
        }
    }
    security(
        &mut r,
        manifest,
        &lines[start..].join("\n"),
        false,
        start,
        &mut signals,
    );
    for (path, text) in &files {
        if path != manifest {
            let script = path.starts_with("scripts");
            security(&mut r, path, text, script, 0, &mut signals);
        }
    }
    for (a, b) in [
        (
            "diagnostic.finding_credential_access",
            "diagnostic.finding_network_transfer",
        ),
        (
            "diagnostic.finding_remote_download",
            "diagnostic.finding_local_execution",
        ),
        (
            "diagnostic.finding_broad_access",
            "diagnostic.finding_destructive_intent",
        ),
    ] {
        if signals.contains(a) && signals.contains(b) {
            r.add(
                Risk::High,
                "Potential",
                manifest,
                1,
                Message::new("diagnostic.finding_correlated")
                    .with_message("first", a)
                    .with_message("second", b),
            )
        }
    }
    Ok(r)
}
