mod document;

use super::dashboard::Sidebar;
use crate::i18n::{Locale, Message};
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers,
};
use crossterm::style::{Attribute, Print, SetAttribute};
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use document::{Document, SaveResult};
use std::io::{self, IsTerminal, Stdout, Write};
use std::path::Path;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) use document::files;

#[derive(Clone, Copy)]
pub(super) enum Exit {
    Suspend,
    Close,
    Quit,
    CloseWorkspace,
    QuitApp,
}

pub(super) struct Editor {
    document: Document,
    pub folder: Option<usize>,
    pub session: Option<usize>,
    top: usize,
    left: usize,
    message: Option<Message>,
    close: Option<Exit>,
    conflict: Option<String>,
    compare_top: usize,
    compare_left: usize,
}

impl Editor {
    pub fn open(
        folder: impl Into<Option<usize>>,
        root: &Path,
        relative: &Path,
        session: Option<usize>,
    ) -> io::Result<Self> {
        Ok(Self {
            document: Document::open(root, relative)?,
            folder: folder.into(),
            session,
            top: 0,
            left: 0,
            message: None,
            close: None,
            conflict: None,
            compare_top: 0,
            compare_left: 0,
        })
    }

    pub fn go_to_line(&mut self, line: usize) {
        self.document.cursor = self
            .document
            .text
            .split_inclusive('\n')
            .take(line.saturating_sub(1))
            .map(str::len)
            .sum();
    }

    pub fn dirty(&self) -> bool {
        self.document.dirty()
    }

    pub fn run(&mut self, quit: bool, mut refresh: impl FnMut() -> String) -> io::Result<Exit> {
        let mut screen = Screen::enter()?;
        self.run_on(&mut screen.0, quit.then_some(Exit::Quit), || {
            (refresh(), None)
        })
    }

    pub(super) fn run_on(
        &mut self,
        out: &mut Stdout,
        closing: Option<Exit>,
        mut refresh: impl FnMut() -> (String, Option<Sidebar>),
    ) -> io::Result<Exit> {
        self.close = closing;
        self.conflict = None;
        if let Some(exit) = closing
            && !self.dirty()
        {
            return Ok(exit);
        }
        let mut alerts = refresh();
        self.draw(out, &alerts.0, alerts.1.as_ref())?;
        loop {
            let mut redraw = false;
            if event::poll(Duration::from_millis(60))? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        if let Some(exit) = self.key(key) {
                            return Ok(exit);
                        }
                        redraw = true;
                    }
                    Event::Paste(text) if self.close.is_none() && self.conflict.is_none() => {
                        self.document.insert(&text);
                        redraw = true;
                    }
                    Event::Resize(..) => redraw = true,
                    _ => {}
                }
            }
            let updated = refresh();
            if redraw || alerts != updated {
                alerts = updated;
                self.draw(out, &alerts.0, alerts.1.as_ref())?;
            }
        }
    }

    fn key(&mut self, key: KeyEvent) -> Option<Exit> {
        if self.conflict.is_some() {
            match key.code {
                KeyCode::Esc => {
                    self.conflict = None;
                    self.close = None;
                    self.message = Some(Message::new("tui.editor_kept"));
                }
                KeyCode::Up => self.compare_top = self.compare_top.saturating_sub(1),
                KeyCode::Down => {
                    self.compare_top = (self.compare_top + 1).min(
                        self.document
                            .text
                            .split('\n')
                            .count()
                            .max(
                                self.conflict
                                    .as_deref()
                                    .unwrap_or_default()
                                    .split('\n')
                                    .count(),
                            )
                            .saturating_sub(1),
                    )
                }
                KeyCode::Left => self.compare_left = self.compare_left.saturating_sub(8),
                KeyCode::Right => self.compare_left = self.compare_left.saturating_add(8),
                KeyCode::Char('s') => return self.save(true, false),
                KeyCode::Char('r') => return self.save(true, true),
                _ => {}
            }
            return None;
        }

        if let Some(exit) = self.close {
            match key.code {
                KeyCode::Esc => {
                    self.close = None;
                    self.message = Some(Message::new("tui.editor_cancelled"));
                }
                KeyCode::Char('d') => return Some(exit),
                KeyCode::Char('s') => return self.save(false, false),
                _ => {}
            }
            return None;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('s') => return self.save(false, false),
                KeyCode::Char('g') => return Some(Exit::Suspend),
                KeyCode::Char('q' | 'c') => {
                    if !self.dirty() {
                        return Some(Exit::Close);
                    }
                    self.close = Some(Exit::Close);
                }
                _ => {}
            }
            return None;
        }

        match key.code {
            KeyCode::Left => self.document.left(),
            KeyCode::Right => self.document.right(),
            KeyCode::Up => self.document.vertical(false),
            KeyCode::Down => self.document.vertical(true),
            KeyCode::Home => self.document.cursor = self.document.line_start(),
            KeyCode::End => self.document.cursor = self.document.line_end(),
            KeyCode::Backspace => self.document.backspace(),
            KeyCode::Delete => self.document.delete(),
            KeyCode::Enter => self.document.insert("\n"),
            KeyCode::Tab => self.document.insert("\t"),
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::ALT) => {
                self.document.insert(ch.encode_utf8(&mut [0; 4]));
            }
            _ => {}
        }
        None
    }

    fn save(&mut self, reviewed: bool, use_disk: bool) -> Option<Exit> {
        let version = reviewed.then(|| self.conflict.as_deref().expect("reviewed version"));
        let result = if use_disk {
            self.document.use_disk(version.expect("disk version"))
        } else {
            self.document.save(version)
        };
        match result {
            Ok(SaveResult::Saved) => {
                self.conflict = None;
                self.message = Some(Message::new(if use_disk {
                    "tui.editor_loaded"
                } else {
                    "tui.editor_saved"
                }));
                self.close.take()
            }
            Ok(SaveResult::Conflict(current)) => {
                self.conflict = Some(current);
                self.compare_top = 0;
                self.compare_left = 0;
                self.message = Some(Message::new("tui.editor_changed"));
                None
            }
            Err(error) => {
                if self.conflict.take().is_some() {
                    self.close = None;
                }
                self.message = Some(
                    Message::new("tui.editor_failed")
                        .with("path", self.document.relative.display().to_string())
                        .with("detail", error.to_string()),
                );
                None
            }
        }
    }

    fn draw(
        &mut self,
        out: &mut Stdout,
        alerts: &str,
        sidebar: Option<&Sidebar>,
    ) -> io::Result<()> {
        let (columns, rows) = terminal::size()?;
        let locale = sidebar.map_or(Locale::En, Sidebar::locale);
        let message = self
            .message
            .as_ref()
            .map_or_else(String::new, |message| message.render(locale));
        let x = if sidebar.is_some() && columns >= 60 {
            columns / 3
        } else {
            0
        };
        let width = usize::from((columns - x).max(1));
        let height = usize::from(rows.saturating_sub(4).max(1));
        queue!(out, Hide, Clear(ClearType::All))?;
        if x > 0
            && let Some(sidebar) = sidebar
        {
            sidebar.draw(out, x, 0, rows.saturating_sub(2))?;
        }
        let dirty = locale.text(if self.dirty() {
            "tui.editor_modified"
        } else {
            "tui.editor_saved_state"
        });
        queue!(out, SetAttribute(Attribute::Reverse))?;
        row(
            out,
            x,
            0,
            width,
            &format!(" {}  [{dirty}]", self.document.relative.display()),
        )?;
        queue!(out, SetAttribute(Attribute::Reset))?;
        row(
            out,
            x,
            1,
            width,
            &format!(" {}", self.document.folder.display()),
        )?;

        let footer = rows.saturating_sub(2);
        let controls;
        if let Some(disk) = &self.conflict {
            let left = width.saturating_sub(3) / 2;
            let right = width.saturating_sub(left + 3);
            let buffer = visible(locale.text("tui.editor_buffer"), 0, left);
            let padding = " ".repeat(left.saturating_sub(buffer.width()));
            row(
                out,
                x,
                2,
                width,
                &format!("{buffer}{padding} │ {}", locale.text("tui.editor_disk")),
            )?;
            let mut edited = self.document.text.split('\n').skip(self.compare_top);
            let mut changed = disk.split('\n').skip(self.compare_top);
            for index in 0..height.saturating_sub(1) {
                let first = visible(edited.next().unwrap_or_default(), self.compare_left, left);
                let second = visible(changed.next().unwrap_or_default(), self.compare_left, right);
                let padding = " ".repeat(left.saturating_sub(first.width()));
                row(
                    out,
                    x,
                    index as u16 + 3,
                    width,
                    &format!("{first}{padding} │ {second}"),
                )?;
            }
            controls = locale.text("tui.editor_conflict_keys");
        } else if let Some(exit) = self.close {
            let action = match exit {
                Exit::Quit => "tui.editor_before_quit_workspace",
                Exit::QuitApp => "tui.editor_before_quit_app",
                Exit::CloseWorkspace => "tui.editor_before_close_workspace",
                _ => "tui.editor_before_close_file",
            };
            row(out, x, 2, width, locale.text(action))?;
            controls = locale.text("tui.editor_close_keys");
        } else {
            let text = &self.document.text;
            let start = self.document.line_start();
            let line = text[..start].bytes().filter(|byte| *byte == b'\n').count();
            let column = cell_width(&text[start..self.document.cursor]);
            self.top = self.top.min(line).max((line + 1).saturating_sub(height));
            self.left = self
                .left
                .min(column)
                .max((column + 1).saturating_sub(width));
            for (index, text) in text.split('\n').skip(self.top).take(height).enumerate() {
                let shown = visible(text, self.left, width);
                queue!(out, MoveTo(x, index as u16 + 2), Print(shown))?;
            }
            controls = locale.text("tui.editor_keys");
            if rows >= 5 {
                row(
                    out,
                    x,
                    footer,
                    width,
                    &locale.format(
                        "tui.editor_position",
                        &[
                            ("line", &(line + 1).to_string()),
                            ("column", &(column + 1).to_string()),
                            ("alerts", alerts),
                            ("message", &message),
                        ],
                    ),
                )?;
                row(out, x, footer + 1, width, controls)?;
                queue!(
                    out,
                    MoveTo(
                        x + (column - self.left) as u16,
                        (line - self.top) as u16 + 2
                    ),
                    Show
                )?;
                return out.flush();
            }
        }
        row(out, x, footer, width, &format!("{message}  {alerts}"))?;
        row(out, x, footer + 1, width, controls)?;
        out.flush()
    }
}

fn cell_width(text: &str) -> usize {
    text.graphemes(true)
        .fold(0, |column, part| column + grapheme_width(part, column))
}

fn grapheme_width(part: &str, column: usize) -> usize {
    if part == "\t" {
        4 - column % 4
    } else {
        part.width()
    }
}

pub(super) fn visible(text: &str, left: usize, width: usize) -> String {
    let mut output = String::new();
    let mut column = 0;
    for part in text.trim_end_matches('\r').graphemes(true) {
        let cells = grapheme_width(part, column);
        let end = column + cells;
        if end > left + width {
            break;
        }
        if end > left || (cells == 0 && column >= left) {
            if part == "\t" || column < left {
                output.push_str(&" ".repeat(end - left.max(column)));
            } else {
                output.push_str(part);
            }
        }
        column = end;
    }
    output
}

fn row(out: &mut Stdout, x: u16, y: u16, width: usize, text: &str) -> io::Result<()> {
    let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
    queue!(out, MoveTo(x, y), Print(visible(&clean, 0, width)))
}

pub(super) struct Screen(pub(super) Stdout);

impl Screen {
    pub(super) fn enter() -> io::Result<Self> {
        let screen = Self(io::stdout());
        if !io::stdin().is_terminal() || !screen.0.is_terminal() {
            return Err(io::Error::other(
                "The full-screen editor requires an interactive terminal.",
            ));
        }
        terminal::enable_raw_mode()?;
        let mut screen = screen;
        execute!(screen.0, EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if terminal::is_raw_mode_enabled().unwrap_or(false) {
            let _ = terminal::disable_raw_mode();
            let _ = execute!(
                self.0,
                SetAttribute(Attribute::Reset),
                Show,
                DisableBracketedPaste,
                LeaveAlternateScreen
            );
        }
    }
}
