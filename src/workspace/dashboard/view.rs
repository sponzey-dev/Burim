use super::{CloseTarget, Dashboard, Prompt, Purpose, selection, tree};
use crate::workspace::{Workspace, editor};
use crossterm::cursor::{Hide, MoveTo};
use crossterm::queue;
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType};
use std::io::{self, Stdout, Write};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(PartialEq, Eq)]
pub(in crate::workspace) struct Sidebar {
    labels: Vec<String>,
    selected: usize,
}

impl Sidebar {
    pub(super) fn new(dashboard: &Dashboard, workspace: &Workspace) -> Self {
        let rows = tree(dashboard, workspace);
        let selected = rows
            .iter()
            .position(|(node, _)| Some(*node) == selection(workspace))
            .unwrap_or(0);
        Self {
            labels: rows.into_iter().map(|(_, label)| label).collect(),
            selected,
        }
    }

    pub(in crate::workspace) fn draw(
        &self,
        out: &mut Stdout,
        width: u16,
        top: u16,
        bottom: u16,
    ) -> io::Result<()> {
        let mut canvas = Canvas {
            out,
            width,
            height: bottom,
        };
        canvas.line(0, top, width, " WORKSPACES")?;
        let room = usize::from(bottom.saturating_sub(top + 1));
        let start = (self.selected + 1).saturating_sub(room);
        for y in top..bottom {
            canvas.line(width.saturating_sub(1), y, 1, "│")?;
        }
        for (row, label) in self.labels.iter().skip(start).take(room).enumerate() {
            let mark = if start + row == self.selected {
                "›"
            } else {
                " "
            };
            canvas.line(
                0,
                top + 1 + row as u16,
                width.saturating_sub(1),
                &format!("{mark} {label}"),
            )?;
        }
        Ok(())
    }
}

impl Dashboard {
    pub(super) fn draw(&self, w: &Workspace, out: &mut Stdout) -> io::Result<()> {
        let (width, height) = terminal::size()?;
        if width == 0 || height == 0 {
            return Ok(());
        }
        let mut canvas = Canvas { out, width, height };
        queue!(
            canvas.out,
            Hide,
            Clear(ClearType::All),
            SetForegroundColor(Color::Cyan),
            SetAttribute(Attribute::Bold)
        )?;
        canvas.line(
            0,
            0,
            width,
            &format!(
                " Burim   /   Workspaces    U Profile · {}",
                self.profile.label()
            ),
        )?;
        queue!(canvas.out, ResetColor, SetAttribute(Attribute::Reset))?;
        if let Some(id) = w.folder {
            canvas.line(0, 1, width, &format!(" Workspace · {}", w.folder_label(id)))?;
            let side = width / 3;
            let room = usize::from(height.saturating_sub(7));
            Sidebar::new(self, w).draw(canvas.out, side, 2, height.saturating_sub(4))?;
            let body = if let Some(sid) = w.selected {
                let session = &w.sessions[sid];
                canvas.line(
                    side,
                    2,
                    width - side,
                    &format!("Session #{} · {}", sid + 1, session.status),
                )?;
                let lines = session
                    .transcript
                    .iter()
                    .chain((!session.partial.is_empty()).then_some(&session.partial));
                let mut recent = lines
                    .rev()
                    .flat_map(|line| wrap(line, usize::from(width - side)).into_iter().rev());
                let oldest_skipped = recent.by_ref().take(self.history_offset).last();
                let mut body: Vec<_> = recent.take(room).collect();
                if body.is_empty() {
                    body.extend(oldest_skipped);
                }
                body.reverse();
                body
            } else {
                #[cfg(target_os = "macos")]
                let mut body = w.external.dashboard_rows(id, &self.opened, &w.folders);
                #[cfg(not(target_os = "macos"))]
                let mut body = Vec::new();
                body.insert(0, "Select a session or start Codex".into());
                body
            };
            for (row, line) in body.iter().take(room).enumerate() {
                canvas.line(side, 3 + row as u16, width - side, line)?;
            }
        } else {
            canvas.line(0, 2, width, " No open workspaces")?;
        }
        if let Some((target, row)) = self.confirm {
            let title = match target {
                CloseTarget::Folder(_) => "End sessions and close workspace?",
                CloseTarget::App => "End sessions and quit Burim?",
            };
            let items: Vec<_> = target
                .sessions(w)
                .map(|(id, s)| format!("#{} Codex · {}", id + 1, w.folder_label(s.folder)))
                .collect();
            canvas.panel(title, items.iter().map(String::as_str), row)?;
        } else if let Some(picker) = &self.picker {
            let titles: Vec<_> = picker
                .items
                .iter()
                .map(|(label, choice)| match (&self.plugins, choice) {
                    (_, super::Choice::Alert(id)) if !w.alerts[*id].pending => {
                        format!("Ended · {label}")
                    }
                    (Some(plugins), super::Choice::Alert(id)) => plugins.decorate(*id, label),
                    (
                        Some(plugins),
                        super::Choice::Plugin(super::plugins_ui::Action::Detail(id)),
                    ) => plugins
                        .error(id)
                        .map_or_else(|| label.clone(), |e| format!("{label} · {e}")),
                    _ => label.clone(),
                })
                .collect();
            let mut title = picker.title.clone();
            if let Some((path, super::Choice::Recent(_))) = picker.items.get(picker.selected)
                && path.width() + 2 > usize::from(width)
            {
                // The title wraps, so the full highlighted path stays readable.
                title.push_str(" · ");
                title.push_str(path);
            }
            canvas.panel(&title, titles.iter().map(String::as_str), picker.selected)?;
        } else if let Some(Prompt {
            purpose: Purpose::Answer(id),
            ..
        }) = &self.prompt
        {
            let details: Vec<_> = w.alerts[*id]
                .request
                .details
                .lines()
                .flat_map(|line| wrap(line, usize::from(width.saturating_sub(2))))
                .collect();
            let selected = self.detail_row.min(details.len().saturating_sub(1));
            canvas.panel("Request", details.iter().map(String::as_str), selected)?;
        }
        let pending = w.alerts.iter().filter(|a| a.pending).count();
        if w.folder.is_some()
            && self.confirm.is_none()
            && self.picker.is_none()
            && self.prompt.is_none()
        {
            let actions = format!(
                " N Start Codex   I Message   A Alerts ({pending} pending)   F Files   E Resume"
            );
            canvas.line(0, height.saturating_sub(3), width, &actions)?;
        }
        let status = self.prompt.as_ref().map(|p| {
            let label = format!("{} › ", p.purpose.label(w));
            let space = usize::from(width).saturating_sub(label.width());
            let value = p.value.replace(['\n', '\r', '\t'], " ");
            let left = value.width().saturating_sub(space);
            format!("{label}{}", editor::visible(&value, left, space))
        });
        let hints = if self.notice.is_empty()
            && w.selected.is_some()
            && self.confirm.is_none()
            && self.picker.is_none()
        {
            " D End session   PgUp/PgDn History"
        } else {
            &self.notice
        };
        canvas.line(
            0,
            height.saturating_sub(2),
            width,
            status.as_deref().unwrap_or(hints),
        )?;
        let alert_hint = format!(" {pending} pending · F2 Answer and return    Esc Cancel");
        canvas.line(
            0,
            height.saturating_sub(1),
            width,
            if self.confirm.is_some() {
                " Y End sessions and continue    Esc Cancel"
            } else if self.skills_visible() && pending > 0 {
                &alert_hint
            } else if self.picker.as_ref().is_some_and(|p| p.recent_path().is_some()) {
                " d Forget from list    ↑↓ Select    Enter Open    Esc Cancel"
            } else if self.picker.is_some() {
                " ↑↓ Select    Enter Open    Esc Cancel"
            } else if matches!(
                self.prompt,
                Some(Prompt {
                    purpose: Purpose::Answer(_),
                    ..
                })
            ) {
                " ↑↓ Review request    Enter Send answer    Esc Cancel"
            } else if self.prompt.is_some() {
                " Enter Confirm    Esc Cancel"
            } else if w.folder.is_some() {
                " O Open workspace  R Recent folders  X Close workspace  Q Quit Burim  ↑↓ Select  S Skills  P Plugins"
            } else {
                " O Open workspace    R Recent folders    Q Quit Burim    S Skills    P Plugins"
            },
        )?;
        canvas.out.flush()
    }
}

// Split only at grapheme boundaries so paging cannot cut a Korean syllable or emoji.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0;
    for part in text.graphemes(true) {
        let cells = part.width();
        if used > 0 && used + cells > width {
            rows.push(String::new());
            used = 0;
        }
        rows.last_mut().unwrap().push_str(part);
        used += cells;
    }
    rows
}

struct Canvas<'a> {
    out: &'a mut Stdout,
    width: u16,
    height: u16,
}

impl Canvas<'_> {
    fn panel<'b>(
        &mut self,
        title: &str,
        entries: impl Iterator<Item = &'b str>,
        selected: usize,
    ) -> io::Result<()> {
        let title_rows = wrap(&format!(" {title}"), usize::from(self.width));
        let room = usize::from(self.height.saturating_sub(7));
        let title_height = title_rows.len().min(room.max(1));
        let capacity = room.saturating_sub(title_height - 1);
        let start = (selected + 1).saturating_sub(capacity);
        if self.height > 2 {
            queue!(self.out, MoveTo(0, 2), Clear(ClearType::FromCursorDown))?;
        }
        for (i, line) in title_rows.iter().take(title_height).enumerate() {
            self.line(0, 2 + i as u16, self.width, line)?;
        }
        for (row, entry) in entries.skip(start).take(capacity).enumerate() {
            let y = 2 + title_height as u16 + row as u16;
            queue!(self.out, MoveTo(0, y), Clear(ClearType::CurrentLine))?;
            let mark = if start + row == selected { "›" } else { " " };
            self.line(0, y, self.width, &format!("{mark} {entry}"))?;
        }
        Ok(())
    }

    fn line(&mut self, x: u16, y: u16, limit: u16, text: &str) -> io::Result<()> {
        if x >= self.width || y >= self.height {
            return Ok(());
        }
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        let shown = editor::visible(&clean, 0, usize::from(limit.min(self.width - x)));
        queue!(self.out, MoveTo(x, y), Print(shown))
    }
}
