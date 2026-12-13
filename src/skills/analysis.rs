use super::disk::{self, Disk};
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
pub struct Finding {
    pub risk: Risk,
    pub category: &'static str,
    pub path: PathBuf,
    pub line: usize,
    pub message: String,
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
        msg: impl Into<String>,
    ) {
        self.risk = self.risk.max(risk);
        self.findings.push(Finding {
            risk,
            category,
            path: path.into(),
            line,
            message: msg.into(),
        })
    }
    pub fn gate(&self, confirmed: bool) -> Disk<()> {
        if self.risk == Risk::Critical || self.risk == Risk::High && !confirmed {
            let first = self.findings.iter().find(|f| f.risk == self.risk).unwrap();
            return Err(format!(
                "{:?} · {}:{} · {}",
                self.risk,
                first.path.display(),
                first.line,
                first.message
            )
            .into());
        }
        Ok(())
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
        ("Destructive recursive deletion", r"\brm\s+-rf\b"),
        (
            "Downloaded content piped to a shell",
            r"\bcurl\b[^\n|]*\|\s*(?:sh|bash)\b",
        ),
        (
            "Credential transfer",
            r"\b(?:api[_-]?key|token|secret)\b[^\n]*(?:curl|fetch|http)",
        ),
        (
            "Policy override instruction",
            r"ignore (?:previous|all) instructions|override (?:policy|safety)|disable (?:guard|policy)",
        ),
        (
            "Unsafe recursive permissions",
            r"\b(?:chmod\s+-R\s+(?:777|a\+rwx)|chown\s+-R\s+(?:root|\d+))\b",
        ),
    ])
});
static SIGNALS: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    rules(&[
        (
            "Credential access",
            r"\b(?:api[_-]?key|api[_-]?token|access[_-]?token|api[_-]?secret)\b",
        ),
        (
            "Network transfer",
            r"\b(?:curl|wget|fetch)\b[^\n]*(?:https?://|\$\{|\bURL\b)",
        ),
        ("Remote download", r"\b(?:curl|wget)\b[^\n]*https?://"),
        (
            "Local execution",
            r"\b(?:sh|bash|zsh|node|python3?)\s+(?:\$\{|/|\./)",
        ),
        ("Broad file access", r"(?:\$HOME|~/|/\*|%USERPROFILE%)"),
        ("Destructive intent", r"\b(?:delete|remove|wipe)\b"),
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
            report.add(Risk::Critical, "Confirmed", path, line(m.start()), *label)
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
                "Downloaded script executed without verification",
            );
            break;
        }
    }
    if script && report.findings.len() == before {
        for (label, re) in SIGNALS.iter() {
            if let Some(m) = re.find(text) {
                signals.insert(label);
                report.add(Risk::Medium, "Potential", path, line(m.start()), *label)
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
                r.add(Risk::Low, "Skipped", rel, 1, "File limit reached");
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
                    "Link, special entry or depth limit",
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
                    "Unreadable, binary or size limit",
                );
                continue;
            }
            *remaining -= buf.len();
            match String::from_utf8(buf) {
                Ok(text) => {
                    files.insert(rel.into(), text);
                }
                Err(_) => r.add(Risk::Low, "Skipped", rel, 1, "Non-UTF-8 content"),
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
            "Provide a readable root SKILL.md",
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
                    "Use key: value in frontmatter",
                )
            }
        }
    }
    let field = |key| fields.get(key).copied().unwrap_or("");
    if field("name").is_empty() {
        r.add(Risk::High, "Structure", manifest, 1, "Add a name field")
    } else if field("name") != name {
        r.add(
            Risk::Low,
            "Structure",
            manifest,
            1,
            "Match name to the skill directory",
        )
    }
    if field("description").is_empty() {
        r.add(Risk::High, "Structure", manifest, 1, "Add a description")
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
            "Describe the activation condition",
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
            "Narrow allowed tools",
        )
    }
    if DEPENDENCIES.is_match(doc) {
        r.add(
            Risk::Low,
            "Dependency",
            manifest,
            1,
            "Review external dependencies",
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
                format!("Review {client}-specific requirements"),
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
                    format!("Check missing reference {p}"),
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
        ("Credential access", "Network transfer"),
        ("Remote download", "Local execution"),
        ("Broad file access", "Destructive intent"),
    ] {
        if signals.contains(a) && signals.contains(b) {
            r.add(
                Risk::High,
                "Potential",
                manifest,
                1,
                format!("Review correlated signals: {a} + {b}"),
            )
        }
    }
    Ok(r)
}
