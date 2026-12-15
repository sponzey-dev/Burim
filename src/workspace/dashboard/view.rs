use super::{CloseTarget, Dashboard, Prompt, Purpose, selection, tree};
use crate::i18n::Locale;
use crate::workspace::{Workspace, editor};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::queue;
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::terminal::{self, Clear, ClearType};
use std::io::{self, Stdout, Write};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(PartialEq, Eq)]
pub(in crate::workspace) struct Sidebar {
    locale: Locale,
    labels: Vec<String>,
    selected: usize,
}

impl Sidebar {
    pub(in crate::workspace) fn locale(&self) -> Locale {
        self.locale
    }

    pub(super) fn new(dashboard: &Dashboard, workspace: &Workspace) -> Self {
        let rows = tree(dashboard, workspace);
        let selected = rows
            .iter()
            .position(|(node, _)| Some(*node) == selection(workspace))
            .unwrap_or(0);
        Self {
            locale: dashboard.language.locale,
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
        canvas.line(0, top, width, self.locale.text("tui.sidebar"))?;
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
        let locale = self.language.locale;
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
            &locale.format(
                "tui.header",
                &[("profile", locale.profile(self.profile.label()))],
            ),
        )?;
        queue!(canvas.out, ResetColor, SetAttribute(Attribute::Reset))?;
        if let Some(id) = w.folder {
            canvas.line(
                0,
                1,
                width,
                &locale.format(
                    "tui.workspace",
                    &[("path", &w.folder_label(id).to_string())],
                ),
            )?;
            let side = width / 3;
            let room = usize::from(height.saturating_sub(7));
            Sidebar::new(self, w).draw(canvas.out, side, 2, height.saturating_sub(4))?;
            let body = if let Some(sid) = w.selected {
                let session = &w.sessions[sid];
                canvas.line(
                    side,
                    2,
                    width - side,
                    &locale.format(
                        "tui.session",
                        &[
                            ("number", &(sid + 1).to_string()),
                            ("status", &session.status.render(locale)),
                        ],
                    ),
                )?;
                let lines = session
                    .transcript
                    .iter()
                    .map(|line| line.render(locale))
                    .chain((!session.partial.is_empty()).then(|| session.partial.clone()));
                let mut recent = lines.rev().flat_map(|line| {
                    line.split('\n')
                        .rev()
                        .flat_map(|part| wrap(part, usize::from(width - side)).into_iter().rev())
                        .collect::<Vec<_>>()
                });
                let oldest_skipped = recent.by_ref().take(self.history_offset).last();
                let mut body: Vec<_> = recent.take(room).collect();
                if body.is_empty() {
                    body.extend(oldest_skipped);
                }
                body.reverse();
                body
            } else {
                #[cfg(target_os = "macos")]
                let mut body = w
                    .external
                    .dashboard_rows(id, &self.opened, &w.folders, locale);
                #[cfg(not(target_os = "macos"))]
                let mut body = Vec::new();
                body.insert(0, locale.text("tui.select_session").into());
                body
            };
            for (row, line) in body.iter().take(room).enumerate() {
                canvas.line(side, 3 + row as u16, width - side, line)?;
            }
        } else {
            canvas.line(0, 2, width, locale.text("tui.empty"))?;
        }
        if let Some((target, row)) = self.confirm {
            let title = match target {
                CloseTarget::Folder(_) => locale.text("tui.confirm_close"),
                CloseTarget::App => locale.text("tui.confirm_quit"),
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
                .map(|(text, choice)| {
                    let label = text.render(locale);
                    match (&self.plugins, choice) {
                        (_, super::Choice::Alert(id)) if !w.alerts[*id].pending => {
                            locale.format("tui.ended_label", &[("label", &label)])
                        }
                        (Some(plugins), super::Choice::Alert(id)) => plugins.decorate(*id, &label),
                        (
                            Some(plugins),
                            super::Choice::Plugin(super::plugins_ui::Action::Detail(id)),
                        ) => plugins
                            .error(id)
                            .map_or_else(|| label.clone(), |e| format!("{label} · {e}")),
                        _ => label,
                    }
                })
                .collect();
            let mut title = picker.title.render(locale);
            if let Some(path) = picker.recent_path()
                && let Some(path) = path.to_str()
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
            let request = &w.alerts[*id].request;
            let hint = if request.kind == "question" {
                "codex.multiple_answers"
            } else {
                "tui.approval_answer"
            };
            let request_details = request.render_details(locale);
            let details: Vec<_> = request_details
                .lines()
                .chain(std::iter::once(locale.text(hint)))
                .flat_map(|line| wrap(line, usize::from(width.saturating_sub(2))))
                .collect();
            let selected = self.detail_row.min(details.len().saturating_sub(1));
            canvas.panel(
                locale.text("tui.request_details"),
                details.iter().map(String::as_str),
                selected,
            )?;
        }
        let pending = w.alerts.iter().filter(|a| a.pending).count();
        if w.folder.is_some()
            && self.confirm.is_none()
            && self.picker.is_none()
            && self.prompt.is_none()
        {
            let actions = locale.format(
                if width < 100 {
                    "tui.workspace_actions_short"
                } else {
                    "tui.workspace_actions"
                },
                &[("count", &pending.to_string())],
            );
            canvas.line(0, height.saturating_sub(3), width, &actions)?;
        }
        let status = self.prompt.as_ref().map(|p| {
            let label = editor::visible(
                &format!("{} › ", p.purpose.label(w, locale)),
                0,
                usize::from(width - 1),
            );
            let space = usize::from(width) - label.width();
            let before = p.value[..p.cursor].replace(['\n', '\r', '\t'], " ");
            let after = p.value[p.cursor..].replace(['\n', '\r', '\t'], " ");
            let mut cells = before.width();
            let mut left = 0;
            for grapheme in before.graphemes(true) {
                if cells < space {
                    break;
                }
                cells -= grapheme.width();
                left += grapheme.len();
            }
            let text = format!(
                "{label}{}{}",
                &before[left..],
                editor::visible(&after, 0, space - cells)
            );
            (text, (label.width() + cells) as u16)
        });
        let notice = self.notice.render(locale);
        let hints = if self.notice.is_empty()
            && w.selected.is_some()
            && self.confirm.is_none()
            && self.picker.is_none()
        {
            locale.text("tui.session_actions")
        } else {
            &notice
        };
        canvas.line(
            0,
            height.saturating_sub(2),
            width,
            status.as_ref().map_or(hints, |(text, _)| text),
        )?;
        let alert_hint = locale.format("tui.alert_actions", &[("count", &pending.to_string())]);
        canvas.line(
            0,
            height.saturating_sub(1),
            width,
            if self.confirm.is_some() {
                locale.text("tui.close_keys")
            } else if self.skills_visible() && pending > 0 {
                &alert_hint
            } else if self
                .picker
                .as_ref()
                .is_some_and(|p| p.recent_path().is_some())
            {
                locale.text("tui.recent_keys")
            } else if self.picker.is_some() {
                locale.text("tui.picker_keys")
            } else if matches!(
                self.prompt,
                Some(Prompt {
                    purpose: Purpose::Answer(_),
                    ..
                })
            ) {
                locale.text("tui.answer_keys")
            } else if self.prompt.is_some() {
                locale.text("tui.prompt_keys")
            } else if w.folder.is_some() {
                locale.text(if width < 100 {
                    "tui.open_actions_short"
                } else {
                    "tui.open_actions"
                })
            } else {
                locale.text("tui.empty_actions")
            },
        )?;
        if let Some((_, cursor)) = status {
            queue!(canvas.out, MoveTo(cursor, height.saturating_sub(2)), Show)?;
        }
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
